#![allow(clippy::unwrap_used, clippy::expect_used)]
//! DB-backed regression for the #7646 additive normalization
//! (`U1797812252__recommendation_candidate_tables`): the typed tables reproduce
//! exactly what `recommendation_contexts.candidate_factors` held, a replay
//! copies nothing twice, malformed JSON aborts the migration before anything is
//! copied, and the real FKs cascade.
//!
//! Each test creates and drops its own scratch database on the local
//! disposable server named by `MIGRATE_TEST_DATABASE_URL`.

use comicpile_migrate::connect;
use std::error::Error as _;
use std::sync::atomic::{AtomicU32, Ordering};
use tokio_postgres::Client;

#[path = "support/local_server.rs"]
mod local_server;

#[path = "recommendation_candidate_tables/drop_step.rs"]
mod drop_step;
#[path = "recommendation_candidate_tables/odd_shapes.rs"]
mod odd_shapes;
#[path = "recommendation_candidate_tables/prod_shapes.rs"]
mod prod_shapes;

static NEXT: AtomicU32 = AtomicU32::new(0);

fn admin_url() -> String {
    let url = std::env::var("MIGRATE_TEST_DATABASE_URL")
        .expect("MIGRATE_TEST_DATABASE_URL is required for migration runner tests");
    local_server::assert_local_server(&url);
    url
}

fn with_database(url: &str, database: &str) -> String {
    let (head, tail) = url.rsplit_once('/').expect("URL has a database path");
    format!(
        "{head}/{database}{}",
        tail.find('?').map_or("", |index| &tail[index..])
    )
}

struct Scratch {
    name: String,
    url: String,
}

impl Scratch {
    async fn create() -> Scratch {
        let name = format!(
            "migrate_test_recommendation_{}_{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::SeqCst)
        );
        let admin = connect(&admin_url()).await.unwrap();
        admin
            .batch_execute(&format!("CREATE DATABASE {name}"))
            .await
            .unwrap();
        let url = with_database(&admin_url(), &name);
        Scratch { name, url }
    }

    async fn client(&self) -> Client {
        connect(&self.url).await.unwrap()
    }

    async fn drop_database(&self) {
        let admin = connect(&admin_url()).await.unwrap();
        admin
            .batch_execute(&format!("DROP DATABASE {}", self.name))
            .await
            .unwrap();
    }
}

/// The #7660 drop of `candidate_factors`. These tests seed that column, so they
/// run only the migrations before the drop.
const DROP_JSON: i32 = 1798248160;

/// The repository's real migrations before the #7660 drop, sorted the way the
/// runner applies them, as `(version, filename stem, SQL)`.
fn real_migrations() -> Vec<(i32, String, String)> {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("migrations");
    let mut migrations: Vec<(i32, String, String)> = std::fs::read_dir(&dir)
        .unwrap_or_else(|error| panic!("read migrations directory {}: {error}", dir.display()))
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| path.extension().is_some_and(|extension| extension == "sql"))
        .map(|path| {
            let stem = path.file_stem().unwrap().to_str().unwrap().to_string();
            let (prefix, _) = stem
                .split_once("__")
                .unwrap_or_else(|| panic!("invalid migration filename: {}", path.display()));
            let version: i32 = prefix
                .get(1..)
                .unwrap_or_else(|| panic!("invalid migration prefix: {}", path.display()))
                .parse()
                .unwrap_or_else(|_| panic!("invalid migration version: {}", path.display()));
            (version, stem, std::fs::read_to_string(&path).unwrap())
        })
        .filter(|(version, _, _)| *version < DROP_JSON)
        .collect();
    migrations.sort_by_key(|(version, _, _)| *version);
    migrations
}

/// Version of the #7646 migration under test.
fn target_version(migrations: &[(i32, String, String)]) -> i32 {
    migrations
        .iter()
        .find(|(_, name, _)| name.ends_with("__recommendation_candidate_tables"))
        .map(|(version, _, _)| *version)
        .expect("the #7646 recommendation candidate migration exists")
}

/// Refinery migrations up to and including `through`. These tests read the
/// JSON column after #7646, so they must stop before the #7660 drop.
fn refinery_migrations(
    migrations: &[(i32, String, String)],
    through: i32,
) -> Vec<refinery::Migration> {
    migrations
        .iter()
        .filter(|(version, _, _)| *version <= through)
        .map(|(_, name, sql)| refinery::Migration::unapplied(name, sql).unwrap())
        .collect()
}

async fn run_migrations(client: &mut Client, migrations: &[refinery::Migration]) {
    let mut runner = refinery::Runner::new(migrations);
    runner.set_migration_table_name("public.refinery_schema_history");
    runner.run_async(client).await.unwrap();
}

/// Five contexts: NULL, empty array, the JSON value null (28 production rows
/// hold it), two candidates (one with no factors and null effort, one with full
/// effort and a repeated factor code), and one candidate with an integer JSON
/// effort_minutes.
async fn seed_valid_contexts(client: &Client) {
    client
        .batch_execute(
            r#"
            INSERT INTO public.users (id, username)
            VALUES (764600, 'normalize-owner');
            INSERT INTO public.threads
              (id, user_id, title, format, issues_remaining, queue_position, status)
            VALUES
              (764601, 764600, 'Candidate A', 'Comic', 1, 1, 'active'),
              (764602, 764600, 'Candidate B', 'Comic', 1, 2, 'active'),
              (764603, 764600, 'Candidate C', 'Comic', 1, 3, 'active');
            INSERT INTO public.events (id, type, "timestamp", user_id)
            VALUES
              (764610, 'roll', NOW(), 764600),
              (764611, 'roll', NOW(), 764600),
              (764612, 'roll', NOW(), 764600),
              (764613, 'roll', NOW(), 764600),
              (764614, 'roll', NOW(), 764600);
            INSERT INTO public.recommendation_contexts
              (id, event_id, created_at, intent, intent_source, candidate_factors)
            VALUES
              (764620, 764610, NOW(), 'balanced', 'default', NULL),
              (764621, 764611, NOW(), 'balanced', 'default', '[]'::json),
              (764624, 764614, NOW(), 'balanced', 'default', 'null'::json),
              (764622, 764612, NOW(), 'momentum', 'default',
               '[{"candidate_id": 764601, "weight": 1.0, "factors": [],
                  "effort_minutes": null, "effort_band": "unknown",
                  "effort_source": "unknown", "effort_confidence": 0.0,
                  "effort_sample_count": 0},
                 {"candidate_id": 764602, "weight": 2.5,
                  "factors": ["recent_high_rating", "same_thread_momentum",
                              "recent_high_rating"],
                  "effort_minutes": 14.25, "effort_band": "balanced",
                  "effort_source": "observed_thread", "effort_confidence": 0.75,
                  "effort_sample_count": 7}]'::json),
              (764623, 764613, NOW(), 'balanced', 'default',
               '[{"candidate_id": 764603, "weight": 0.0,
                  "factors": ["bandwidth_light_favors_low_effort"],
                  "effort_minutes": 5, "effort_band": "light",
                  "effort_source": "observed_issue", "effort_confidence": 0.5,
                  "effort_sample_count": 2}]'::json);
            "#,
        )
        .await
        .unwrap();
}

/// Seed one unnormalizable context: the migration must refuse it.
async fn seed_malformed_context(client: &Client, candidate_factors: &str) {
    client
        .batch_execute(
            r#"
            INSERT INTO public.users (id, username)
            VALUES (764600, 'normalize-owner');
            INSERT INTO public.events (id, type, "timestamp", user_id)
            VALUES (764610, 'roll', NOW(), 764600);
            INSERT INTO public.recommendation_contexts
              (id, event_id, created_at, intent, intent_source)
            VALUES (764620, 764610, NOW(), 'balanced', 'default');
            "#,
        )
        .await
        .unwrap();
    client
        .execute(
            "UPDATE public.recommendation_contexts
             SET candidate_factors = $1::text::json WHERE id = 764620",
            &[&candidate_factors],
        )
        .await
        .unwrap();
}

async fn count(client: &Client, table: &str) -> i64 {
    client
        .query_one(&format!("SELECT count(*) FROM public.{table}"), &[])
        .await
        .unwrap()
        .get(0)
}

#[tokio::test]
async fn candidate_factors_backfill_round_trips_and_replays_without_duplicates() {
    let migrations = real_migrations();
    let version = target_version(&migrations);
    let prior = refinery_migrations(&migrations, version - 1);
    let normalized = refinery_migrations(&migrations, version);

    let db = Scratch::create().await;
    let mut client = db.client().await;
    run_migrations(&mut client, &prior).await;
    // V1 leaves search_path empty at session level. The events owner trigger
    // uses unqualified names, so seed fixtures with the default path restored,
    // exactly as the sibling migrate tests do.
    client.batch_execute("RESET ALL").await.unwrap();
    seed_valid_contexts(&client).await;
    run_migrations(&mut client, &normalized).await;

    // NULL, JSON null and [] all mean "no candidates"; they copy zero rows.
    assert_eq!(
        count(&client, "recommendation_candidates").await,
        3,
        "two candidates for context 764622 plus one for 764623"
    );
    assert_eq!(
        count(&client, "recommendation_candidate_factors").await,
        4,
        "three factor codes for 764622 (the repeated code stays positional) plus one for 764623"
    );

    // One text row per candidate: NULL renders empty, so the odd effort
    // variants (null, integer JSON minutes) stay visible.
    let candidates: Vec<String> = client
        .query(
            "SELECT format('%s|%s|%s|%s|%s|%s|%s|%s|%s',
                          context_id, position, candidate_id, weight,
                          effort_minutes, effort_band, effort_source,
                          effort_confidence, effort_sample_count)
             FROM public.recommendation_candidates
             ORDER BY context_id, position",
            &[],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| row.get(0))
        .collect();
    assert_eq!(
        candidates,
        vec![
            "764622|0|764601|1||unknown|unknown|0|0",
            "764622|1|764602|2.5|14.25|balanced|observed_thread|0.75|7",
            "764623|0|764603|0|5|light|observed_issue|0.5|2",
        ]
    );

    let factors: Vec<(i32, i32, i32, String)> = client
        .query(
            "SELECT context_id, position, factor_position, factor
             FROM public.recommendation_candidate_factors
             ORDER BY context_id, position, factor_position",
            &[],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| (row.get(0), row.get(1), row.get(2), row.get(3)))
        .collect();
    assert_eq!(
        factors,
        vec![
            (764622, 1, 0, "recent_high_rating".to_string()),
            (764622, 1, 1, "same_thread_momentum".to_string()),
            (764622, 1, 2, "recent_high_rating".to_string()),
            (
                764623,
                0,
                0,
                "bandwidth_light_favors_low_effort".to_string()
            ),
        ]
    );

    // Round-trip: rebuild each stored array from the typed rows and compare it
    // with the JSON the column still holds. NULL and [] are both empty.
    let mismatches: i64 = client
        .query_one(
            r#"
            WITH rebuilt AS (
                SELECT rc.id AS context_id,
                       (
                           SELECT jsonb_agg(candidate.element ORDER BY candidate.position)
                           FROM (
                               SELECT c.position,
                                      jsonb_build_object(
                                          'candidate_id', c.candidate_id,
                                          'weight', c.weight,
                                          'factors', coalesce(
                                              (SELECT jsonb_agg(f.factor ORDER BY f.factor_position)
                                               FROM public.recommendation_candidate_factors AS f
                                               WHERE f.context_id = c.context_id
                                                 AND f.position = c.position),
                                              '[]'::jsonb),
                                          'effort_minutes', c.effort_minutes,
                                          'effort_band', c.effort_band,
                                          'effort_source', c.effort_source,
                                          'effort_confidence', c.effort_confidence,
                                          'effort_sample_count', c.effort_sample_count
                                      ) AS element
                               FROM public.recommendation_candidates AS c
                               WHERE c.context_id = rc.id
                           ) AS candidate
                       ) AS payload
                FROM public.recommendation_contexts AS rc
            )
            SELECT count(*)
            FROM rebuilt AS r
            JOIN public.recommendation_contexts AS rc ON rc.id = r.context_id
            WHERE coalesce(r.payload, '[]'::jsonb)
                  IS DISTINCT FROM coalesce(
                      nullif(rc.candidate_factors::jsonb, 'null'::jsonb), '[]'::jsonb)
            "#,
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(mismatches, 0, "typed rows must reproduce the JSON exactly");

    // R4 plan shape: with sequential scans disabled, both new access paths are
    // served by their primary key index instead of a table scan.
    client
        .batch_execute("SET enable_seqscan = off")
        .await
        .unwrap();
    for (label, sql, index) in [
        (
            "candidates",
            "SELECT candidate_id FROM public.recommendation_candidates \
             WHERE context_id = 764622 ORDER BY position",
            "recommendation_candidates_pkey",
        ),
        (
            "factors",
            "SELECT factor FROM public.recommendation_candidate_factors \
             WHERE context_id = 764622 AND position = 1 ORDER BY factor_position",
            "recommendation_candidate_factors_pkey",
        ),
    ] {
        let plan: String = client
            .query(&format!("EXPLAIN {sql}"), &[])
            .await
            .unwrap()
            .iter()
            .map(|row| row.get::<_, String>(0))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            plan.contains(index) && !plan.contains("Seq Scan"),
            "{label}: expected an index path, got {plan}"
        );
    }
    client.batch_execute("RESET enable_seqscan").await.unwrap();

    // Idempotent re-run: forget the version so the same SQL executes again.
    // CREATE ... IF NOT EXISTS and ON CONFLICT DO NOTHING make it a no-op copy.
    client
        .execute(
            "DELETE FROM public.refinery_schema_history WHERE version = $1",
            &[&version],
        )
        .await
        .unwrap();
    run_migrations(&mut client, &normalized).await;
    assert_eq!(count(&client, "recommendation_candidates").await, 3);
    assert_eq!(count(&client, "recommendation_candidate_factors").await, 4);

    // The FKs are real: deleting a thread removes its candidate and factors;
    // deleting a context removes what remains.
    client
        .execute("DELETE FROM public.threads WHERE id = 764602", &[])
        .await
        .unwrap();
    assert_eq!(count(&client, "recommendation_candidates").await, 2);
    assert_eq!(count(&client, "recommendation_candidate_factors").await, 1);
    client
        .execute(
            "DELETE FROM public.recommendation_contexts WHERE id = 764623",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(count(&client, "recommendation_candidates").await, 1);
    assert_eq!(count(&client, "recommendation_candidate_factors").await, 0);

    drop(client);
    db.drop_database().await;
}

/// The server's own refusal message behind a refinery failure.
///
/// Refinery wraps a failed migration as `Kind::Connection(msg, source)`, and
/// `tokio-postgres`'s Display for that source is the literal `db error`: the
/// message the DO block raised only exists on `as_db_error()` behind the
/// source. This walks the chain exactly like the runner's #6570 unwrapping in
/// `native/migrate/src/error.rs`.
fn refusal_message(error: &refinery::Error) -> String {
    let mut source = error.source();
    while let Some(current) = source {
        if let Some(db) = current.downcast_ref::<tokio_postgres::Error>() {
            return db
                .as_db_error()
                .map_or_else(|| db.to_string(), |db| db.message().to_string());
        }
        source = current.source();
    }
    panic!("refinery error has no database cause: {error}");
}

/// One unnormalizable payload per scratch database: the migration raises with
/// its own message and the transaction rolls back, so no partial copy exists.
async fn assert_malformed_raises(label: &str, candidate_factors: &str, expected: &str) {
    let migrations = real_migrations();
    let version = target_version(&migrations);
    let prior = refinery_migrations(&migrations, version - 1);
    let normalized = refinery_migrations(&migrations, version);

    let db = Scratch::create().await;
    let mut client = db.client().await;
    run_migrations(&mut client, &prior).await;
    // V1 leaves search_path empty at session level. The events owner trigger
    // uses unqualified names, so seed fixtures with the default path restored,
    // exactly as the sibling migrate tests do.
    client.batch_execute("RESET ALL").await.unwrap();
    seed_malformed_context(&client, candidate_factors).await;

    let mut runner = refinery::Runner::new(&normalized);
    runner.set_migration_table_name("public.refinery_schema_history");
    let error = runner.run_async(&mut client).await.unwrap_err();
    let message = refusal_message(&error);
    assert_eq!(message, expected, "{label}: unexpected #7646 refusal");

    let exists: bool = client
        .query_one(
            "SELECT to_regclass('public.recommendation_candidates') IS NOT NULL",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert!(
        !exists,
        "{label}: the failed migration must not leave a partially copied table"
    );

    drop(client);
    db.drop_database().await;
}

#[tokio::test]
async fn non_array_candidate_factors_abort_the_migration() {
    assert_malformed_raises(
        "non-array",
        r#"{"not": "an array"}"#,
        "recommendation_candidates normalization refused: 1 recommendation_contexts rows hold a non-array candidate_factors; nothing was copied",
    )
    .await;
}

#[tokio::test]
async fn candidate_factor_element_outside_the_pinned_shape_aborts_the_migration() {
    assert_malformed_raises(
        "bad element",
        r#"[{"candidate_id": 764601, "weight": "heavy", "factors": [],
             "effort_minutes": null, "effort_band": "unknown",
             "effort_source": "unknown", "effort_confidence": 0.0,
             "effort_sample_count": 0}]"#,
        "recommendation_candidates normalization refused: 1 candidate_factors elements do not match the pinned CandidateFactor shape; nothing was copied",
    )
    .await;
}
