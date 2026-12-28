#![allow(clippy::unwrap_used, clippy::expect_used)]
//! DB-backed rehearsal for the reading-mode backfill migration
//! (U1797453837, #3230): the session-scoped mode fallback moves onto
//! `reading_mode` event identity. Exact before/after data: the winning live
//! legacy row becomes exactly one event for its user; users who already have
//! a mode event are never backfilled; ended, stale, and empty-mode rows
//! produce nothing. Re-running the migration adds nothing, and a mode writer
//! that commits while the migration waits on the owner advisory lock
//! supersedes the backfill through the per-owner recheck. The final
//! #5886 migration then drops the retired session storage.

use comicpile_migrate::{
    connect, embedded_versions, run, BASELINE_ALEMBIC_HEAD, BASELINE_SCHEMA_ALEMBIC_HEAD,
};
use std::sync::atomic::{AtomicU32, Ordering};
use tokio_postgres::Client;

#[path = "support/local_server.rs"]
mod local_server;

static NEXT: AtomicU32 = AtomicU32::new(0);

/// The migration under test: unique epoch-seconds number, later than every
/// migration it could depend on (it depends only on landed schema).
const BACKFILL: i32 = 1797453837;
const DROP_SESSIONS: i32 = 1797800098;

fn versions_through(through: i32) -> Vec<i32> {
    embedded_versions()
        .into_iter()
        .filter(|version| *version <= through)
        .collect()
}

fn versions_after(after: i32) -> Vec<i32> {
    embedded_versions()
        .into_iter()
        .filter(|version| *version > after)
        .collect()
}

fn admin_url() -> String {
    let url = std::env::var("MIGRATE_TEST_DATABASE_URL")
        .or_else(|_| std::env::var("RUST_ROLL_TEST_DATABASE_URL"))
        .expect("MIGRATE_TEST_DATABASE_URL or RUST_ROLL_TEST_DATABASE_URL is required for migration runner tests");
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
            "migrate_test_mode_{}_{}",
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

/// Bring a scratch database to the Alembic-managed baseline head, exactly as
/// the tag-target rehearsal does: the production runner then adopts V1/V2 and
/// applies everything above them.
async fn alembic_managed_at_head(client: &Client) {
    client
        .batch_execute(include_str!("../migrations/V1__baseline.sql"))
        .await
        .unwrap();
    client.batch_execute("RESET ALL").await.unwrap();
    client
        .batch_execute(include_str!("../migrations/V2__queue_exclusion_groups.sql"))
        .await
        .unwrap();
    client.batch_execute("RESET ALL").await.unwrap();
    client
        .execute(
            "INSERT INTO public.alembic_version (version_num) VALUES ($1)",
            &[&BASELINE_ALEMBIC_HEAD],
        )
        .await
        .unwrap();
    let _ = BASELINE_SCHEMA_ALEMBIC_HEAD;
}

/// Seed the pre-migration state: one user per backfill outcome.
///
/// - 7974501 `backfill-owner`: live row with full mode state, no event →
///   exactly one backfilled event with the row's exact values.
/// - 7974502 `event-owner`: live row plus a pre-existing mode event → the
///   recheck skips the user; the existing event is never overwritten.
/// - 7974503 `ended-owner`: ended row → never a fallback source.
/// - 7974504 `stale-owner`: row outside the six-hour activity window.
/// - 7974505 `priority-owner`: two live rows; the pending row wins over the
///   newer non-pending row (pending priority before recency tie-break).
/// - 7974506 `empty-owner`: live row with entirely empty mode state → no
///   junk event is backfilled.
/// - 7974507 `racing-owner`: live row, no event; the concurrency rehearsal
///   commits a mode writer event while the migration waits on its lock.
/// - 7974508 `empty-winner-owner`: a pending row with empty mode state
///   outranks a newer non-pending row that carries mode state; the winner's
///   empty state means no event, exactly as the retired resolver behaved.
async fn seed_legacy_mode_state(client: &Client) {
    client
        .batch_execute(
            "INSERT INTO users (id, username) VALUES
                (7974501, 'backfill-owner'),
                (7974502, 'event-owner'),
                (7974503, 'ended-owner'),
                (7974504, 'stale-owner'),
                (7974505, 'priority-owner'),
                (7974506, 'empty-owner'),
                (7974507, 'racing-owner'),
                (7974508, 'empty-winner-owner');
             INSERT INTO threads
               (id, user_id, title, format, issues_remaining, queue_position, status, created_at)
             VALUES (7974505, 7974505, 'Priority thread', 'Comic', 0, 1, 'active', NOW()),
                    (7974508, 7974508, 'Empty winner thread', 'Comic', 0, 1, 'active', NOW());
             INSERT INTO sessions
               (id, user_id, started_at, ended_at, start_die, pending_thread_id,
                reading_bandwidth, reading_intent, reading_mode_source,
                reading_mode_suggested)
             VALUES
               (7974511, 7974501, NOW() - interval '1 hour', NULL, 6, NULL,
                'deep', 'explore', 'quiz', true),
               (7974512, 7974502, NOW(), NULL, 6, NULL,
                'light', 'momentum', 'manual', false),
               (7974513, 7974503, NOW() - interval '2 hours', NOW() - interval '1 hour', 6, NULL,
                'deep', 'random', 'quiz', false),
               (7974514, 7974504, NOW() - interval '7 hours', NULL, 6, NULL,
                'balanced', 'familiar', 'manual', true),
               (7974515, 7974505, NOW() - interval '2 hours', NULL, 6, 7974505,
                'deep', 'momentum', 'quiz', true),
               (7974516, 7974505, NOW() - interval '10 minutes', NULL, 6, NULL,
                'light', 'explore', 'manual', false),
               (7974517, 7974506, NOW(), NULL, 6, NULL,
                NULL, NULL, NULL, false),
               (7974518, 7974507, NOW(), NULL, 6, NULL,
                'deep', 'explore', 'quiz', true),
               (7974519, 7974508, NOW() - interval '3 hours', NULL, 6, 7974508,
                NULL, NULL, NULL, false),
               (7974520, 7974508, NOW() - interval '30 minutes', NULL, 6, NULL,
                'deep', 'explore', 'quiz', true);
             INSERT INTO events (type, user_id, context, timestamp)
             VALUES ('reading_mode', 7974502,
                     '{\"bandwidth\": \"balanced\", \"intent\": \"familiar\",
                       \"source\": \"manual\", \"suggested\": false}'::json,
                     NOW() - interval '30 minutes');",
        )
        .await
        .unwrap();
}

async fn mode_event_count(client: &Client, user_id: i32) -> i64 {
    client
        .query_one(
            "SELECT count(*) FROM events WHERE type = 'reading_mode' AND user_id = $1",
            &[&user_id],
        )
        .await
        .unwrap()
        .get(0)
}

/// The event context equals the expected JSON structurally (`jsonb`
/// comparison ignores key order and whitespace) and the event is never
/// session-stamped.
async fn assert_event_shape(client: &Client, user_id: i32, expected_json: &str) {
    let row = client
        .query_one(
            // `$2::text::jsonb` keeps the wire type text (a bare `$2::json`
            // makes PostgreSQL infer a json parameter and reject the String);
            // `json` itself has no equality operator, so both sides compare
            // as `jsonb`, which is structural rather than textual.
            "SELECT context::jsonb = $2::text::jsonb
             FROM events WHERE type = 'reading_mode' AND user_id = $1",
            &[&user_id, &expected_json],
        )
        .await
        .unwrap_or_else(|error| {
            panic!("expected exactly one mode event for user {user_id}: {error:?}")
        });
    assert!(
        row.get::<_, bool>(0),
        "event context must be {expected_json}"
    );
}

#[tokio::test]
async fn winning_live_rows_backfill_exactly_one_event_and_sessions_storage_is_dropped() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    alembic_managed_at_head(&client).await;
    seed_legacy_mode_state(&client).await;

    let report = run(&mut client).await.unwrap();
    assert_eq!(
        (report.applied, report.adopted),
        (versions_after(2), versions_through(2)),
        "the backfill must apply on the production upgrade path"
    );

    // Exact after-state per user.
    assert_eq!(mode_event_count(&client, 7974501).await, 1);
    assert_event_shape(
        &client,
        7974501,
        r#"{"bandwidth": "deep", "intent": "explore", "source": "quiz", "suggested": true}"#,
    )
    .await;
    // The pre-existing event is never overwritten or duplicated.
    assert_eq!(mode_event_count(&client, 7974502).await, 1);
    assert_event_shape(
        &client,
        7974502,
        r#"{"bandwidth": "balanced", "intent": "familiar", "source": "manual", "suggested": false}"#,
    )
    .await;
    // Ended, stale, and empty-mode rows produce nothing.
    assert_eq!(mode_event_count(&client, 7974503).await, 0);
    assert_eq!(mode_event_count(&client, 7974504).await, 0);
    assert_eq!(mode_event_count(&client, 7974506).await, 0);
    // The empty-mode pending winner outranks the newer state-carrying row:
    // the ranking applies to every live row in the window and the mode-state
    // filter only to the winner, exactly as the retired resolver behaved.
    assert_eq!(mode_event_count(&client, 7974508).await, 0);
    // Pending priority beats the newer non-pending row.
    assert_eq!(mode_event_count(&client, 7974505).await, 1);
    assert_event_shape(
        &client,
        7974505,
        r#"{"bandwidth": "deep", "intent": "momentum", "source": "quiz", "suggested": true}"#,
    )
    .await;
    assert_eq!(mode_event_count(&client, 7974507).await, 1);
    assert_event_shape(
        &client,
        7974507,
        r#"{"bandwidth": "deep", "intent": "explore", "source": "quiz", "suggested": true}"#,
    )
    .await;
    let total: i64 = client
        .query_one(
            "SELECT count(*) FROM events WHERE type = 'reading_mode'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        total, 4,
        "three backfilled events plus the pre-existing one"
    );

    // #5886: the obsolete session storage is dropped by the later migration.
    let sessions_table: bool = client
        .query_one("SELECT to_regclass('public.sessions') IS NOT NULL", &[])
        .await
        .unwrap()
        .get(0);
    assert!(!sessions_table, "sessions storage must be dropped");
    let event_session_column: bool = client
        .query_one(
            "SELECT EXISTS (SELECT 1 FROM information_schema.columns
             WHERE table_schema = 'public' AND table_name = 'events'
               AND column_name = 'session_id')",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert!(!event_session_column, "events.session_id must be dropped");

    db.drop_database().await;
}

#[tokio::test]
async fn a_writer_committing_during_the_backfill_supersedes_it() {
    // Apply every migration except the backfill, seed, then run the backfill
    // while a mode writer holds the racing owner's advisory lock. The writer
    // commits its own mode event before the migration acquires the lock, and
    // the per-owner recheck (a fresh statement snapshot under READ COMMITTED)
    // must see it and skip the user instead of overwriting the newer event.
    use refinery::{Migration, Runner};

    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("migrations");
    let mut migrations: Vec<(i32, String, String)> = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| path.extension().is_some_and(|ext| ext == "sql"))
        .map(|path| {
            let stem = path.file_stem().unwrap().to_str().unwrap().to_string();
            let (prefix, _) = stem.split_once("__").unwrap();
            let version: i32 = prefix.get(1..).unwrap().parse().unwrap();
            (version, stem, std::fs::read_to_string(&path).unwrap())
        })
        .collect();
    migrations.sort_by_key(|(version, _, _)| *version);
    // This test owns the backfill and the drop that depends on it. Later
    // migrations are unrelated, so bound the set here instead of asserting
    // against whatever the current tail happens to be.
    let all: Vec<Migration> = migrations
        .iter()
        .filter(|(version, _, _)| *version <= DROP_SESSIONS)
        .map(|(_, name, sql)| Migration::unapplied(name, sql).unwrap())
        .collect();
    // The run below stops at the dependent session-storage drop so the applied
    // history validates and later migrations do not join the run.
    let through_drop: Vec<Migration> = all
        .iter()
        .filter(|migration| migration.version() <= DROP_SESSIONS)
        .cloned()
        .collect();
    let prior: Vec<Migration> = all
        .iter()
        .filter(|migration| migration.version() != BACKFILL && migration.version() < DROP_SESSIONS)
        .cloned()
        .collect();
    // The run set after `prior`, so everything outside it is pending: the
    // backfill itself plus every migration at or after the dependent
    // session-storage drop. Derive that from the set actually run instead of
    // pinning a list that a later migration renumbers/extends.
    let pending: Vec<i32> = through_drop
        .iter()
        .map(Migration::version)
        .filter(|version| *version == BACKFILL || *version >= DROP_SESSIONS)
        .collect();

    let db = Scratch::create().await;
    let mut client = db.client().await;
    let mut runner = Runner::new(&prior);
    runner.set_migration_table_name("public.refinery_schema_history");
    runner.run_async(&mut client).await.unwrap();
    // The baseline carries session-level settings (empty search_path, ...),
    // exactly as the production runner resets after applying them.
    client.batch_execute("RESET ALL").await.unwrap();
    seed_legacy_mode_state(&client).await;

    // Hold the racing owner's advisory lock in an open transaction, then run
    // the backfill on a second connection: it blocks on the lock.
    let racing = client.build_transaction().start().await.unwrap();
    racing
        .execute("SELECT pg_advisory_xact_lock($1::bigint)", &[&7974507i64])
        .await
        .unwrap();
    let racing_client = db.client().await;
    let migration = tokio::spawn(async move {
        let mut client = racing_client;
        let mut runner = Runner::new(&through_drop);
        runner.set_migration_table_name("public.refinery_schema_history");
        runner.run_async(&mut client).await
    });

    // The concurrent mode writer commits its own event while the migration
    // waits on the lock.
    racing
        .execute(
            "INSERT INTO events (type, user_id, context, timestamp)
             VALUES ('reading_mode', 7974507,
                     '{\"bandwidth\": \"light\", \"intent\": \"momentum\",
                       \"source\": \"manual\", \"suggested\": false}'::json,
                     NOW())",
            &[],
        )
        .await
        .unwrap();
    racing.commit().await.unwrap();
    let report = migration.await.unwrap().unwrap();
    let applied: Vec<i32> = report
        .applied_migrations()
        .iter()
        .map(|migration| migration.version())
        .collect();
    assert_eq!(
        applied, pending,
        "only the backfill and migrations at or after the drop may apply"
    );

    // The recheck saw the committed writer event: no backfill event for the
    // racing owner, and the writer's event is the only (newest) one.
    assert_eq!(mode_event_count(&client, 7974507).await, 1);
    assert_event_shape(
        &client,
        7974507,
        r#"{"bandwidth": "light", "intent": "momentum", "source": "manual", "suggested": false}"#,
    )
    .await;
    // Other users still backfilled in the same pass.
    assert_eq!(mode_event_count(&client, 7974501).await, 1);

    db.drop_database().await;
}
