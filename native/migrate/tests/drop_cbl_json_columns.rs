#![allow(clippy::unwrap_used, clippy::expect_used)]
//! DB-backed proof for the #7661 drop of the CBL snapshot, receipt and
//! source-link JSON columns (U1798317672).
//!
//! - A migration snapshot written as JSON with a matching typed copy keeps
//!   its typed copy, and the rebuild function still returns its document
//!   after the drop.
//! - The drop removes every listed JSON column, the copy triggers and their
//!   functions.
//! - The drop refuses, and changes nothing, when a stored document differs
//!   from its typed copy.

#[path = "support/comicvine.rs"]
mod comicvine;

use comicvine::Scratch;
use refinery::{Migration, Runner};
use serde_json::Value;
use tokio_postgres::Client;

const DROP_JSON: i32 = 1798317672;
const USER: i32 = 7965601;
const LIST: i32 = 7965630;
const SNAPSHOT: i32 = 7965640;
const ISSUE1: i32 = 7965610;
const ISSUE2: i32 = 7965611;
const THREAD: i32 = 7965601;

const SNAPSHOT_JSON: &str = r#"{"custom_cbl_list_id":7965630,"user_id":7965601,"name":"Migration snapshot","description":null,"mode":"loose","source_cbl_source_list_id":null,"source_revision_sha":null,"source_content_hash":null,"entries":[{"position":0,"issue_id":7965610,"is_checkpoint":false,"checkpoint_target_issue_ids":[],"gate":"none"},{"position":1,"issue_id":7965611,"is_checkpoint":false,"checkpoint_target_issue_ids":[],"gate":"none"}]}"#;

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

/// One global CBL migration snapshot whose JSON document matches its typed
/// copy, on the schema just before the drop.
async fn before_drop_with_snapshot() -> (Scratch, Client, Vec<Migration>) {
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
            "INSERT INTO public.users (id, username) VALUES ({USER}, 'drop-cbl-json-owner');
             INSERT INTO public.custom_cbl_lists
               (id, user_id, name, mode, created_at, updated_at)
             VALUES ({LIST}, {USER}, 'Migration list', 'loose', NOW(), NOW());
             INSERT INTO public.threads
               (id, user_id, title, format, issues_remaining, queue_position, status, created_at)
             VALUES ({THREAD}, {USER}, 'One', 'Comic', 3, 1, 'active', NOW());
             INSERT INTO public.issues
               (id, thread_id, issue_number, status, created_at, position)
             VALUES ({ISSUE1}, {THREAD}, '1', 'unread', NOW(), 1),
                    ({ISSUE2}, {THREAD}, '2', 'unread', NOW(), 2);"
        ))
        .await
        .unwrap();
    client
        .execute(
            "INSERT INTO public.global_cbl_migration_snapshots
               (id, custom_cbl_list_id, user_id, definition_key, snapshot_json, created_at)
             VALUES ($1, $2, $3, $4, $5::jsonb, NOW())",
            &[&SNAPSHOT, &LIST, &USER, &"test:key", &SNAPSHOT_JSON],
        )
        .await
        .unwrap();
    client
        .execute(
            "INSERT INTO public.global_cbl_migration_snapshot_fields
               (snapshot_id, custom_cbl_list_id, user_id, name, description, mode,
                source_cbl_source_list_id, source_revision_sha, source_content_hash, entry_count)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)",
            &[
                &SNAPSHOT,
                &LIST,
                &USER,
                &"Migration snapshot",
                &(None as Option<String>),
                &"loose",
                &(None as Option<i32>),
                &(None as Option<&str>),
                &(None as Option<&str>),
                &2i32,
            ],
        )
        .await
        .unwrap();
    client
        .execute(
            "INSERT INTO public.global_cbl_migration_snapshot_entries
               (snapshot_id, ordinal, position, issue_id, is_checkpoint, gate)
             VALUES ($1, $2, $3, $4, $5, $6), ($1, $7, $8, $9, $10, $11)",
            &[
                &SNAPSHOT, &0i32, &0i32, &ISSUE1, &false, &"none", &SNAPSHOT, &1i32, &1i32,
                &ISSUE2, &false, &"none",
            ],
        )
        .await
        .unwrap();
    (db, client, all)
}

async fn json_columns(client: &Client) -> i64 {
    client
        .query_one(
            "SELECT count(*) FROM information_schema.columns
             WHERE table_schema = 'public'
               AND (table_name, column_name) IN (
                   ('custom_cbl_replacement_snapshots','before_state_json'),
                   ('custom_cbl_replacement_snapshots','after_state_json'),
                   ('custom_cbl_replacement_snapshots','response_json'),
                   ('custom_cbl_replacement_snapshots','undo_response_json'),
                   ('catalog_commit_receipts','response_json'),
                   ('cbl_adoption_receipts','response_json'),
                   ('custom_cbl_source_links','selections_json'),
                   ('custom_cbl_source_links','overlap_decisions_json'),
                   ('global_cbl_personal_state_snapshots','personal_state_json'),
                   ('global_cbl_personal_state_snapshots','definition_identity_sequence'),
                   ('global_cbl_migration_snapshots','snapshot_json'))",
            &[],
        )
        .await
        .unwrap()
        .get(0)
}

/// The drop must stop with `reason` and leave every JSON column in place.
async fn assert_refused(client: &mut Client, all: &[Migration], reason: &str) {
    let error = try_run(client, all)
        .await
        .expect_err("the drop must refuse");
    assert!(
        error.contains("#7661 drop refused") && error.contains(reason),
        "the error names the reason: {error}"
    );
    assert_eq!(json_columns(client).await, 11, "nothing is dropped");
}

async fn migration_snapshot_json(client: &Client, id: i32) -> Value {
    let row = client
        .query_one(
            "SELECT public.global_cbl_migration_snapshot_json($1)::text",
            &[&id],
        )
        .await
        .unwrap();
    serde_json::from_str(row.get::<_, &str>(0)).unwrap()
}

fn expected_json() -> Value {
    serde_json::from_str(SNAPSHOT_JSON).unwrap()
}

#[tokio::test]
async fn the_drop_removes_the_json_columns_and_keeps_the_typed_copy() {
    let (db, mut client, all) = before_drop_with_snapshot().await;
    assert_eq!(
        migration_snapshot_json(&client, SNAPSHOT).await,
        expected_json()
    );
    assert_eq!(
        json_columns(&client).await,
        11,
        "all JSON columns exist before the drop"
    );

    let applied = run(&mut client, &all).await;
    assert!(applied.contains(&DROP_JSON), "the drop runs: {applied:?}");
    assert_eq!(json_columns(&client).await, 0, "all JSON columns are gone");

    let personal_trigger: i64 = client
        .query_one(
            "SELECT count(*) FROM pg_trigger
             WHERE tgrelid = 'public.global_cbl_personal_state_snapshots'::regclass
               AND tgname = 'tr_global_cbl_personal_state_snapshots_copy'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        personal_trigger, 0,
        "the personal snapshot copy trigger is gone"
    );
    let migration_trigger: i64 = client
        .query_one(
            "SELECT count(*) FROM pg_trigger
             WHERE tgrelid = 'public.global_cbl_migration_snapshots'::regclass
               AND tgname = 'tr_global_cbl_migration_snapshots_copy'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        migration_trigger, 0,
        "the migration snapshot copy trigger is gone"
    );
    let personal_fn: bool = client
        .query_one(
            "SELECT to_regprocedure('public.global_cbl_copy_personal_state_snapshot(integer)') IS NULL",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert!(personal_fn, "the personal snapshot copy function is gone");
    let migration_fn: bool = client
        .query_one(
            "SELECT to_regprocedure('public.global_cbl_copy_migration_snapshot(integer)') IS NULL",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert!(migration_fn, "the migration snapshot copy function is gone");

    assert_eq!(
        migration_snapshot_json(&client, SNAPSHOT).await,
        expected_json(),
        "the typed copy outlives the JSON column"
    );

    db.drop_database().await;
}

#[tokio::test]
async fn the_drop_refuses_a_document_that_differs_from_its_typed_copy() {
    let (db, mut client, all) = before_drop_with_snapshot().await;
    client
        .execute(
            "UPDATE public.global_cbl_migration_snapshots
             SET snapshot_json = jsonb_set(snapshot_json, '{name}', '\"tampered\"'::jsonb)
             WHERE id = $1",
            &[&SNAPSHOT],
        )
        .await
        .unwrap();
    assert_refused(&mut client, &all, "differs from the typed tables").await;
    db.drop_database().await;
}
