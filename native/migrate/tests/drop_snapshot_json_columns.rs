#![allow(clippy::unwrap_used, clippy::expect_used)]
//! DB-backed proof for the #7656 drop of `snapshots.thread_states` and
//! `snapshots.session_state` (U1798269779).
//!
//! - A snapshot written through the old JSON columns keeps its typed copy,
//!   and the rebuild still returns its documents after the drop.
//! - The drop removes both columns, the dual-write trigger and its function.
//! - A new-style insert plus the writer's `snapshot_state_copy` still works.
//! - The drop refuses, and changes nothing, when a stored document has no
//!   typed copy or differs from its typed copy.

#[path = "support/comicvine.rs"]
mod comicvine;

use comicvine::Scratch;
use refinery::{Migration, Runner};
use serde_json::Value;
use tokio_postgres::Client;

const DROP_JSON: i32 = 1798269779;
const USER: i32 = 7965601;
const THREAD: i32 = 7965611;
const OLD: i32 = 7965631;
const NEW: i32 = 7965632;
const THREAD_STATES: &str = r#"{"_version":2,"7965611":{"title":"One","issues_remaining":3,
    "last_rating":4.5,"last_activity_at":"2026-12-01 08:00:00+00","issue_changes":[]}}"#;
const SESSION_STATE: &str = r#"{"current_die":8}"#;

fn all_migrations() -> Vec<Migration> {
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
    migrations
        .iter()
        .map(|(_, name, sql)| Migration::unapplied(name, sql).unwrap())
        .collect()
}

async fn try_run(client: &mut Client, migrations: &[Migration]) -> Result<Vec<i32>, String> {
    let mut runner = Runner::new(migrations);
    runner.set_migration_table_name("public.refinery_schema_history");
    let report = runner.run_async(client).await;
    client.batch_execute("RESET ALL").await.unwrap();
    client.batch_execute("SET TimeZone = 'UTC'").await.unwrap();
    report
        .map(|report| {
            report
                .applied_migrations()
                .iter()
                .map(Migration::version)
                .collect()
        })
        .map_err(|error| format!("{error:?}"))
}

async fn run(client: &mut Client, migrations: &[Migration]) -> Vec<i32> {
    try_run(client, migrations).await.unwrap()
}

/// A database just before the drop, holding one snapshot that the old
/// writer stored as JSON and the dual-write trigger copied.
async fn before_drop_with_old_snapshot() -> (Scratch, Client, Vec<Migration>) {
    let all = all_migrations();
    let before: Vec<Migration> = all
        .iter()
        .filter(|migration| migration.version() < DROP_JSON)
        .cloned()
        .collect();
    let db = Scratch::create().await;
    let mut client = db.client().await;
    run(&mut client, &before).await;
    client
        .batch_execute(&format!(
            "INSERT INTO public.users (id, username) VALUES ({USER}, 'drop-json-owner');
             INSERT INTO public.threads
               (id, user_id, title, format, issues_remaining, queue_position, status, created_at)
             VALUES ({THREAD}, {USER}, 'One', 'Comic', 3, 1, 'active', NOW());"
        ))
        .await
        .unwrap();
    client
        .execute(
            "INSERT INTO public.snapshots
               (id, user_id, thread_states, session_state, created_at, expires_at,
                snapshot_kind, schema_version)
             VALUES ($1, $2, $3::text::json, $4::text::json, NOW(),
                     NOW() + interval '1 day', 'delta', 2)",
            &[&OLD, &USER, &THREAD_STATES, &SESSION_STATE],
        )
        .await
        .unwrap();
    (db, client, all)
}

async fn json_columns(client: &Client) -> i64 {
    client
        .query_one(
            "SELECT count(*) FROM information_schema.columns
             WHERE table_schema = 'public' AND table_name = 'snapshots'
               AND column_name IN ('thread_states', 'session_state')",
            &[],
        )
        .await
        .unwrap()
        .get(0)
}

/// The drop must stop with `reason` and leave both columns in place.
async fn assert_refused(client: &mut Client, all: &[Migration], reason: &str) {
    let error = try_run(client, all)
        .await
        .expect_err("the drop must refuse");
    assert!(
        error.contains("#7656 drop refused") && error.contains(reason),
        "the error names the reason: {error}"
    );
    assert_eq!(json_columns(client).await, 2, "nothing is dropped");
}

async fn rebuilt(client: &Client, id: i32) -> (Value, Value) {
    let row = client
        .query_one(
            "SELECT public.snapshot_thread_states_json($1)::text,
                    public.snapshot_session_state_json($1)::text",
            &[&id],
        )
        .await
        .unwrap();
    (
        serde_json::from_str(row.get::<_, &str>(0)).unwrap(),
        serde_json::from_str(row.get::<_, &str>(1)).unwrap(),
    )
}

fn expected() -> (Value, Value) {
    (
        serde_json::from_str(THREAD_STATES).unwrap(),
        serde_json::from_str(SESSION_STATE).unwrap(),
    )
}

#[tokio::test]
async fn the_drop_removes_the_json_columns_and_keeps_every_typed_copy() {
    let (db, mut client, all) = before_drop_with_old_snapshot().await;
    assert_eq!(rebuilt(&client, OLD).await, expected());
    // The old writers stored times in ISO form. The guard accepts that
    // spelling of the same UTC instant.
    client
        .execute(
            "UPDATE public.snapshots
             SET thread_states = replace(thread_states::text,
                 '2026-12-01 08:00:00+00', '2026-12-01T08:00:00.000000+00:00')::json
             WHERE id = $1",
            &[&OLD],
        )
        .await
        .unwrap();

    let applied = run(&mut client, &all).await;
    assert!(applied.contains(&DROP_JSON), "the drop runs: {applied:?}");
    assert_eq!(json_columns(&client).await, 0, "both JSON columns are gone");
    let trigger: i64 = client
        .query_one(
            "SELECT count(*) FROM pg_trigger
             WHERE tgrelid = 'public.snapshots'::regclass
               AND tgname = 'tr_snapshots_state_tables'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(trigger, 0, "the dual-write trigger is gone");
    let sync: bool = client
        .query_one(
            "SELECT to_regprocedure('public.snapshot_state_sync()') IS NULL",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert!(sync, "the trigger function is gone");

    assert_eq!(
        rebuilt(&client, OLD).await,
        expected(),
        "the typed copy outlives the JSON columns"
    );

    // Today's writers insert the row, then copy the documents themselves.
    client
        .execute(
            "INSERT INTO public.snapshots
               (id, user_id, created_at, expires_at, snapshot_kind, schema_version)
             VALUES ($1, $2, NOW(), NOW() + interval '1 day', 'delta', 2)",
            &[&NEW, &USER],
        )
        .await
        .unwrap();
    client
        .execute(
            "SELECT public.snapshot_state_copy($1, $2::text::json, $3::text::json)",
            &[&NEW, &THREAD_STATES, &SESSION_STATE],
        )
        .await
        .unwrap();
    assert_eq!(rebuilt(&client, NEW).await, expected());

    db.drop_database().await;
}

#[tokio::test]
async fn the_drop_refuses_a_document_with_no_typed_copy() {
    let (db, mut client, all) = before_drop_with_old_snapshot().await;
    client
        .execute(
            "DELETE FROM public.snapshot_sessions WHERE snapshot_id = $1",
            &[&OLD],
        )
        .await
        .unwrap();
    assert_refused(&mut client, &all, "no typed copy").await;
    db.drop_database().await;
}

#[tokio::test]
async fn the_drop_refuses_a_typed_copy_with_a_different_value() {
    let (db, mut client, all) = before_drop_with_old_snapshot().await;
    client
        .execute(
            "UPDATE public.snapshot_sessions SET current_die = 12 WHERE snapshot_id = $1",
            &[&OLD],
        )
        .await
        .unwrap();
    assert_refused(&mut client, &all, "session_state that differs").await;
    db.drop_database().await;
}
