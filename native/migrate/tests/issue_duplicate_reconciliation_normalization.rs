#![allow(clippy::unwrap_used, clippy::expect_used)]
//! DB-backed regression for the #7654 additive normalization
//! (`U1797819128__duplicate_reconciliation_typed_tables`): the typed tables
//! reproduce the before-state and move ledger the old JSON held, a replay
//! copies nothing twice, and a malformed payload aborts the backfill before
//! anything is copied.
//!
//! The feature that wrote the JSON was removed in #7009, so this fixture
//! pins the last writer's shape (see the migration header) instead of a live
//! route. Each test creates and drops its own database on the local disposable
//! server named by `MIGRATE_TEST_DATABASE_URL`.

use comicpile_migrate::connect;
use std::sync::atomic::{AtomicU32, Ordering};
use tokio_postgres::Client;

static NEXT: AtomicU32 = AtomicU32::new(0);

fn admin_url() -> String {
    let url = std::env::var("MIGRATE_TEST_DATABASE_URL")
        .or_else(|_| std::env::var("RUST_ROLL_TEST_DATABASE_URL"))
        .expect("MIGRATE_TEST_DATABASE_URL or RUST_ROLL_TEST_DATABASE_URL is required for migration runner tests");
    assert_local_server(&url);
    url
}

/// Refuse anything but the local disposable server (same rule as the other
/// migration tests): this test creates and drops databases.
fn assert_local_server(url: &str) {
    let rest = url
        .strip_prefix("postgresql://")
        .or_else(|| url.strip_prefix("postgres://"))
        .unwrap_or_else(|| panic!("MIGRATE_TEST_DATABASE_URL must be a postgres:// URL"));
    let (main, query) = rest.split_once('?').unwrap_or((rest, ""));
    let authority = main.split('/').next().unwrap_or("");
    let hostport = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    let mut hosts: Vec<String> = hostport
        .split(',')
        .map(|h| match h.strip_prefix('[') {
            Some(v6) => v6.split(']').next().unwrap_or("").to_string(),
            None => h.rsplit_once(':').map_or(h, |(h, _)| h).to_string(),
        })
        .collect();
    for pair in query.split('&') {
        assert!(
            !pair.split('=').next().unwrap_or("").contains('%'),
            "REFUSING to run destructive migration tests: percent-encoded URL query keys are not allowed"
        );
        if let Some((key, value)) = pair.split_once('=') {
            if key == "host" || key == "hostaddr" {
                hosts = value.split(',').map(str::to_string).collect();
            }
        }
    }
    let local = |h: &String| {
        matches!(h.as_str(), "localhost" | "127.0.0.1" | "::1")
            || h.starts_with('/')
            || h.starts_with("%2F")
    };
    assert!(
        !hosts.is_empty() && hosts.iter().all(local),
        "REFUSING to run destructive migration tests: MIGRATE_TEST_DATABASE_URL must point at a \
         local disposable Postgres (localhost/127.0.0.1/::1/unix socket)"
    );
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
            "migrate_test_dup_recon_{}_{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::SeqCst)
        );
        let admin = connect(&admin_url()).await.unwrap();
        admin
            .batch_execute(&format!("CREATE DATABASE {name}"))
            .await
            .unwrap();
        Scratch {
            url: with_database(&admin_url(), &name),
            name,
        }
    }

    async fn client(&self) -> Client {
        connect(&self.url).await.unwrap()
    }

    async fn drop_database(self) {
        let admin = connect(&admin_url()).await.unwrap();
        admin
            .batch_execute(&format!("DROP DATABASE {} WITH (FORCE)", self.name))
            .await
            .unwrap();
    }
}

/// The repository's real migrations, sorted the way the runner applies them,
/// as `(version, filename stem, SQL)`.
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
        .collect();
    migrations.sort_by_key(|(version, _, _)| *version);
    migrations
}

/// Version of the #7654 migration under test.
fn target_version(migrations: &[(i32, String, String)]) -> i32 {
    migrations
        .iter()
        .find(|(_, name, _)| name.ends_with("__duplicate_reconciliation_typed_tables"))
        .map(|(version, _, _)| *version)
        .expect("the #7654 duplicate reconciliation migration exists")
}

/// Refinery migrations, optionally excluding one version.
fn refinery_migrations(
    migrations: &[(i32, String, String)],
    exclude: Option<i32>,
) -> Vec<refinery::Migration> {
    migrations
        .iter()
        .filter(|(version, _, _)| Some(*version) != exclude)
        .map(|(_, name, sql)| refinery::Migration::unapplied(name, sql).unwrap())
        .collect()
}

async fn run_migrations(client: &mut Client, migrations: &[refinery::Migration]) {
    let mut runner = refinery::Runner::new(migrations);
    runner.set_migration_table_name("public.refinery_schema_history");
    runner.run_async(client).await.unwrap();
}

async fn count(client: &Client, table: &str) -> i64 {
    client
        .query_one(&format!("SELECT count(*) FROM public.{table}"), &[])
        .await
        .unwrap()
        .get(0)
}

/// The backfill section of the migration exactly as it ships, so a regression
/// can replay it (and prove it is re-runnable) after seeding fixtures.
fn backfill_sql() -> &'static str {
    include_str!("../migrations/U1797819128__duplicate_reconciliation_typed_tables.sql")
        .split("-- duplicate-reconciliation: backfill")
        .nth(1)
        .expect("migration carries a duplicate-reconciliation backfill section")
}

/// Owner, one thread with three Issues, two events, one confirmed ComicVine
/// mapping and one Reading List entry: everything the new FKs need.
async fn seed_parents(client: &Client) {
    client
        .batch_execute(
            r#"
            INSERT INTO public.users (id, username) VALUES (765400, 'reconciliation-owner');
            INSERT INTO public.threads
              (id, user_id, title, issues_remaining, queue_position, status,
               manual_creator_credits, is_test, is_blocked, queue_position_is_manual,
               created_at)
            VALUES (765401, 765400, 'Normalized', 3, 1, 'active',
                    '[]'::json, false, false, false, NOW());
            INSERT INTO public.issues (id, thread_id, issue_number, status, created_at, position)
            VALUES (765410, 765401, '1', 'read', NOW(), 0),
                   (765411, 765401, '2', 'unread', NOW(), 1),
                   (765412, 765401, '3', 'read', NOW(), 2);
            INSERT INTO public.events (id, type, "timestamp", user_id, issue_id)
            VALUES (765420, 'issue_read', '2026-12-21 01:00:00+00', 765400, 765411),
                   (765421, 'rate', '2026-12-21 01:05:00+00', 765400, 765411);
            INSERT INTO public.external_identities
              (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
            VALUES (765430, 'comicvine', 'issue', '7654-cv-a', '{}'::json, NOW(), NOW());
            INSERT INTO public.issue_external_identity_mappings
              (id, issue_id, external_identity_id, status, created_at, updated_at, evidence_json)
            VALUES (765431, 765411, 765430, 'confirmed', NOW(), NOW(), '{}'::json);
            INSERT INTO public.custom_cbl_lists
              (id, user_id, name, description, mode, created_at, updated_at,
               overlap_decisions_updated_at)
            VALUES (765440, 765400, 'Normalized', 'target', 'loose', NOW(), NOW(), NOW());
            INSERT INTO public.custom_cbl_entries (id, list_id, issue_id, position, created_at)
            VALUES (765441, 765440, 765412, 0, NOW());
            "#,
        )
        .await
        .unwrap();
}

/// Three rows: the full last-writer shape, the column defaults, and bare id
/// arrays without origin pairs.
async fn seed_reconciliations(client: &Client) {
    seed_parents(client).await;
    client
        .batch_execute(
            r#"
            INSERT INTO public.issue_duplicate_reconciliations
              (id, user_id, canonical_issue_id, duplicate_issue_ids, preview_token,
               applied_at, undo_snapshot, details)
            VALUES
              (765450, 765400, 765410, ARRAY[765411, 765412], 'token-full',
               '2026-12-21 01:10:00+00',
               $json${"canonical_issue_id":765410,"duplicate_issue_ids":[765411,765412],
                 "canonical":{"issue_id":765410,"thread_id":765401,"status":"read",
                   "read_at":"2026-12-20T20:00:00.000Z"},
                 "duplicates":[
                   {"issue_id":765411,"status":"unread","read_at":null},
                   {"issue_id":765412,"status":"read",
                    "read_at":"2026-12-20T21:30:00.000Z"}]}$json$::jsonb,
               $json${"moved_event_ids":[765420,765421],
                 "moved_mapping_ids":[765431],
                 "moved_list_entry_ids":[765441],
                 "moved_event_origins":[
                   {"event_id":765420,"original_issue_id":765411},
                   {"event_id":765421,"original_issue_id":765411}],
                 "moved_mapping_origins":[
                   {"mapping_id":765431,"original_issue_id":765411}],
                 "moved_list_entry_origins":[
                   {"entry_id":765441,"original_issue_id":765412}],
                 "suppressed_duplicate_issue_ids":[765411],
                 "undo_snapshot_id":null,
                 "warnings":["first warning","second warning"]}$json$::jsonb),
              (765451, 765400, 765410, ARRAY[765411], 'token-default',
               '2026-12-21 01:11:00+00', NULL, '{}'::jsonb),
              (765452, 765400, 765410, ARRAY[765412], 'token-ids-only',
               '2026-12-21 01:12:00+00', NULL,
               $json${"moved_event_ids":[765421],
                 "moved_mapping_ids":[765431],
                 "moved_list_entry_ids":[765441],
                 "suppressed_duplicate_issue_ids":[765412],
                 "warnings":[]}$json$::jsonb);
            "#,
        )
        .await
        .unwrap();
}

async fn assert_backfill_counts(client: &Client) {
    assert_eq!(
        count(client, "issue_duplicate_reconciliation_undo_issues").await,
        3
    );
    assert_eq!(
        count(client, "issue_duplicate_reconciliation_moved_events").await,
        3
    );
    assert_eq!(
        count(client, "issue_duplicate_reconciliation_moved_mappings").await,
        2
    );
    assert_eq!(
        count(client, "issue_duplicate_reconciliation_moved_list_entries").await,
        2
    );
    assert_eq!(
        count(client, "issue_duplicate_reconciliation_suppressed_issues").await,
        2
    );
    assert_eq!(
        count(client, "issue_duplicate_reconciliation_warnings").await,
        2
    );
}

#[tokio::test]
async fn duplicate_reconciliation_tables_backfill_round_trip_and_replay() {
    let migrations = real_migrations();
    let version = target_version(&migrations);
    // Stop at the migration under test: the seeded JSON columns are dropped
    // by a later migration (#7662), so later migrations do not join the run.
    let through: Vec<(i32, String, String)> = migrations
        .iter()
        .filter(|(candidate, _, _)| *candidate <= version)
        .cloned()
        .collect();
    let prior = refinery_migrations(&through, Some(version));
    let all = refinery_migrations(&through, None);

    let db = Scratch::create().await;
    let mut client = db.client().await;
    run_migrations(&mut client, &prior).await;
    // The baseline carries session-level settings (empty search_path, ...),
    // exactly as the production runner resets after applying them.
    client.batch_execute("RESET ALL").await.unwrap();
    seed_reconciliations(&client).await;
    run_migrations(&mut client, &all).await;

    assert_backfill_counts(&client).await;

    // Before-state rows: exactly what undo read from the JSON.
    let undo: Vec<(i32, String, String, Option<String>)> = client
        .query(
            "SELECT issue_id, role, status,
                    to_char(read_at AT TIME ZONE 'UTC', 'YYYY-MM-DD HH24:MI:SS')
             FROM public.issue_duplicate_reconciliation_undo_issues
             WHERE reconciliation_id = 765450 ORDER BY issue_id",
            &[],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| (row.get(0), row.get(1), row.get(2), row.get(3)))
        .collect();
    assert_eq!(
        undo,
        vec![
            (
                765410,
                "canonical".into(),
                "read".into(),
                Some("2026-12-20 20:00:00".into())
            ),
            (765411, "duplicate".into(), "unread".into(), None),
            (
                765412,
                "duplicate".into(),
                "read".into(),
                Some("2026-12-20 21:30:00".into())
            ),
        ]
    );

    // Origin pairs keep both ids; the id-only row keeps the id with no origin.
    let moved: Vec<(i32, Option<i32>)> = client
        .query(
            "SELECT event_id, original_issue_id
             FROM public.issue_duplicate_reconciliation_moved_events
             WHERE reconciliation_id = 765450 ORDER BY event_id",
            &[],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| (row.get(0), row.get(1)))
        .collect();
    assert_eq!(moved, vec![(765420, Some(765411)), (765421, Some(765411))]);
    let id_only: Vec<(i32, Option<i32>)> = client
        .query(
            "SELECT event_id, original_issue_id
             FROM public.issue_duplicate_reconciliation_moved_events
             WHERE reconciliation_id = 765452",
            &[],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| (row.get(0), row.get(1)))
        .collect();
    assert_eq!(id_only, vec![(765421, None)]);

    let mappings: Vec<(i32, Option<i32>)> = client
        .query(
            "SELECT mapping_id, original_issue_id
             FROM public.issue_duplicate_reconciliation_moved_mappings
             WHERE reconciliation_id = 765450",
            &[],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| (row.get(0), row.get(1)))
        .collect();
    assert_eq!(mappings, vec![(765431, Some(765411))]);

    let entries: Vec<(i32, Option<i32>)> = client
        .query(
            "SELECT entry_id, original_issue_id
             FROM public.issue_duplicate_reconciliation_moved_list_entries
             WHERE reconciliation_id = 765450",
            &[],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| (row.get(0), row.get(1)))
        .collect();
    assert_eq!(entries, vec![(765441, Some(765412))]);

    let warnings: Vec<(i32, String)> = client
        .query(
            "SELECT ordinal, message
             FROM public.issue_duplicate_reconciliation_warnings
             WHERE reconciliation_id = 765450 ORDER BY ordinal",
            &[],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| (row.get(0), row.get(1)))
        .collect();
    assert_eq!(warnings.len(), 2);
    assert_eq!(warnings[0], (0, "first warning".to_string()));
    assert_eq!(warnings[1], (1, "second warning".to_string()));

    // Replaying the shipped backfill copies nothing twice.
    client.batch_execute(backfill_sql()).await.unwrap();
    assert_backfill_counts(&client).await;

    // A payload outside the pinned shape is refused before anything copies.
    client
        .batch_execute(
            r#"INSERT INTO public.issue_duplicate_reconciliations
                 (id, user_id, canonical_issue_id, duplicate_issue_ids, preview_token,
                  applied_at, details)
               VALUES (765453, 765400, 765410, ARRAY[765411], 'token-bad',
                       '2026-12-21 01:13:00+00',
                       '{"moved_event_ids":["not-an-id"]}'::jsonb)"#,
        )
        .await
        .unwrap();
    let error = client.batch_execute(backfill_sql()).await.unwrap_err();
    // tokio-postgres's Display is only "db error"; the RAISE text lives on the
    // DbError, so assert the exact counted refusal there.
    let message = error
        .as_db_error()
        .expect("the refused backfill is a database error")
        .message();
    assert_eq!(
        message,
        "issue_duplicate_reconciliations normalization refused: 1 details id \
         elements are not positive integers; nothing was copied",
        "unexpected error: {error}"
    );
    assert_backfill_counts(&client).await;
    client
        .execute(
            "DELETE FROM public.issue_duplicate_reconciliations WHERE id = 765453",
            &[],
        )
        .await
        .unwrap();

    // Children cascade with the reconciliation row.
    client
        .execute(
            "DELETE FROM public.issue_duplicate_reconciliations WHERE id = 765450",
            &[],
        )
        .await
        .unwrap();
    let remaining: i64 = client
        .query_one(
            "SELECT count(*) FROM public.issue_duplicate_reconciliation_undo_issues
             WHERE reconciliation_id = 765450",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(remaining, 0);

    db.drop_database().await;
}
