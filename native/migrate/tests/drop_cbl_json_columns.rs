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
             VALUES ($1, $2, $3, $4, $5::text::jsonb, NOW())",
            &[&SNAPSHOT, &LIST, &USER, &"test:key", &SNAPSHOT_JSON],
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

/// The stored document keeps the retired checkpoint keys. The typed copy does not.
fn expected_json() -> Value {
    let mut document: Value = serde_json::from_str(SNAPSHOT_JSON).unwrap();
    for entry in document["entries"].as_array_mut().unwrap() {
        let entry = entry.as_object_mut().unwrap();
        entry.remove("is_checkpoint");
        entry.remove("checkpoint_target_issue_ids");
    }
    document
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

#[tokio::test]
async fn the_drop_refuses_a_retired_key_that_holds_data() {
    let (db, mut client, all) = before_drop_with_snapshot().await;
    client
        .execute(
            "UPDATE public.global_cbl_migration_snapshots
             SET snapshot_json = jsonb_set(snapshot_json, '{entries,0,is_checkpoint}', 'true')
             WHERE id = $1",
            &[&SNAPSHOT],
        )
        .await
        .unwrap();
    assert_refused(&mut client, &all, "differs from the typed tables").await;
    db.drop_database().await;
}

#[tokio::test]
async fn the_drop_accepts_legacy_source_link_and_receipt_shapes() {
    let (db, mut client, all) = before_drop_with_snapshot().await;
    client
        .batch_execute(&format!(
            "INSERT INTO public.cbl_sources
               (id, repository, revision_sha, synced_at, created_at, updated_at)
             VALUES (7965620, 'fixture/drop', 'rev', NOW(), NOW(), NOW());
             INSERT INTO public.cbl_source_lists
               (id, source_id, source_path, name, declared_issue_count, content_hash,
                revision_sha, active, created_at, updated_at)
             VALUES (7965621, 7965620, 'a.cbl', 'A', 2, 'hash-a', 'rev', true, NOW(), NOW()),
                    (7965622, 7965620, 'b.cbl', 'B', 0, 'hash-b', 'rev', true, NOW(), NOW());
             INSERT INTO public.custom_cbl_lists
               (id, user_id, name, description, mode, created_at, updated_at)
             VALUES (7965631, {USER}, 'Empty decisions', NULL, 'loose', NOW(), NOW());
             INSERT INTO public.custom_cbl_source_links
               (id, user_id, cbl_source_list_id, custom_cbl_list_id,
                source_revision_sha, source_content_hash, list_version,
                selections_json, overlap_decisions_json, created_at, updated_at)
             VALUES
               (7965650, {USER}, 7965621, {LIST}, 'rev', 'hash-a', 1,
                '{{\"entry_decisions\":{{\"0\":\"include\"}},\"series_decisions\":{{\"series-a\":\"exclude\"}},\"series_overrides\":{{\"0\":\"include\"}},\"adopted_issue_ids\":[{ISSUE2},{ISSUE1}]}}'::jsonb,
                '[{{\"overlap_id\":\"ov-1\",\"choice\":\"protect_order\"}}]'::jsonb, NOW(), NOW()),
               (7965651, {USER}, 7965622, 7965631, 'rev', 'hash-b', 1,
                '{{}}'::jsonb, 'null'::jsonb, NOW(), NOW());
             INSERT INTO public.cbl_source_link_entry_decisions (link_id, entry_key, decision)
             VALUES (7965650, 0, 'include');
             INSERT INTO public.cbl_source_link_series_decisions (link_id, series_key, decision)
             VALUES (7965650, 'series-a', 'exclude');
             INSERT INTO public.cbl_source_link_series_overrides (link_id, cbl_position, decision)
             VALUES (7965650, 0, 'include');
             INSERT INTO public.cbl_source_link_adopted_issues (link_id, ordinal, issue_id)
             VALUES (7965650, 0, {ISSUE2}), (7965650, 1, {ISSUE1});
             INSERT INTO public.cbl_source_link_overlap_decisions
               (link_id, ordinal, overlap_id, choice)
             VALUES (7965650, 0, 'ov-1', 'protect_order');
             INSERT INTO public.cbl_adoption_receipts
               (id, user_id, cbl_source_list_id, custom_cbl_list_id,
                request_fingerprint, created_at, response_json)
             VALUES
               (7965660, {USER}, 7965621, {LIST}, 'fp-legacy', NOW(),
                '{{\"id\":1,\"user_id\":{USER},\"nodes\":[],\"lanes\":[]}}'::jsonb),
               (7965661, {USER}, 7965622, {LIST}, 'fp-null', NOW(), 'null'::jsonb);
             INSERT INTO public.catalog_commit_receipts
               (id, user_id, idempotency_key, endpoint, request_fingerprint,
                response_json, created_at, updated_at)
             VALUES (7965680, {USER}, 'key-null', 'catalog_series_mapping_commit',
                     'fp-null', 'null'::json, NOW(), NOW())",
            USER = USER,
            LIST = LIST,
            ISSUE1 = ISSUE1,
            ISSUE2 = ISSUE2,
        ))
        .await
        .unwrap();

    let applied = run(&mut client, &all).await;
    assert!(applied.contains(&DROP_JSON), "the drop runs: {applied:?}");
    assert_eq!(json_columns(&client).await, 0, "all JSON columns are gone");
    db.drop_database().await;
}

#[tokio::test]
async fn the_drop_refuses_receipt_json_that_differs_from_typed_rows() {
    let (db, mut client, all) = before_drop_with_snapshot().await;
    client
        .batch_execute(&format!(
            "INSERT INTO public.external_identities
               (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
             VALUES (7965670, 'comicvine', 'series', 'cv-7965', '{{}}'::json, NOW(), NOW());
             INSERT INTO public.catalog_commit_receipts
               (id, user_id, idempotency_key, endpoint, request_fingerprint,
                response_json, created_at, updated_at)
             VALUES (7965671, {USER}, 'key-copy', 'catalog_series_mapping_commit', 'fp-copy',
                '{{\"idempotency_key\":\"key-copy\",\"confirmed_issue_ids\":[{ISSUE1}],\"already_confirmed_issue_ids\":[],\"needs_review_issue_ids\":[],\"hydration_queued_issue_ids\":[],\"series_mapping\":{{\"provider\":\"comicvine\",\"external_id\":\"cv-7965\",\"status\":\"confirmed\",\"evidence_source\":\"user_series_confirmation\"}},\"refused_rows\":[],\"cover_outcomes\":[]}}'::json,
                NOW(), NOW());
             INSERT INTO public.catalog_commit_receipt_series
               (receipt_id, external_identity_id, status, evidence_source)
             VALUES (7965671, 7965670, 'confirmed', 'user_series_confirmation')",
            USER = USER,
            ISSUE1 = ISSUE1,
        ))
        .await
        .unwrap();
    assert_refused(&mut client, &all, "catalog commit receipts hold issue JSON").await;
    client
        .execute(
            "INSERT INTO public.catalog_commit_receipt_issues
               (receipt_id, outcome, position, issue_id)
             VALUES (7965671, 'confirmed', 0, $1)",
            &[&ISSUE1],
        )
        .await
        .unwrap();

    client
        .batch_execute(&format!(
            "INSERT INTO public.cbl_sources
               (id, repository, revision_sha, synced_at, created_at, updated_at)
             VALUES (7965620, 'fixture/drop', 'rev', NOW(), NOW(), NOW());
             INSERT INTO public.cbl_source_lists
               (id, source_id, source_path, name, declared_issue_count, content_hash,
                revision_sha, active, created_at, updated_at)
             VALUES (7965621, 7965620, 'a.cbl', 'A', 2, 'hash-a', 'rev', true, NOW(), NOW());
             INSERT INTO public.cbl_adoption_receipts
               (id, user_id, cbl_source_list_id, custom_cbl_list_id,
                request_fingerprint, created_at, response_json)
             VALUES (7965672, {USER}, 7965621, {LIST}, 'fp-cbl-copy', NOW(),
                '{{\"reused_positions\":[],\"created_positions\":[1,2],\"excluded_positions\":[],\"unresolved_positions\":[],\"overlap_decisions\":[]}}'::jsonb);
             INSERT INTO public.cbl_adoption_receipt_positions
               (receipt_id, outcome, ordinal, position)
             VALUES (7965672, 'created', 0, 1)",
            USER = USER,
            LIST = LIST,
        ))
        .await
        .unwrap();
    assert_refused(
        &mut client,
        &all,
        "CBL adoption receipts hold position JSON",
    )
    .await;
    client
        .execute(
            "INSERT INTO public.cbl_adoption_receipt_positions
               (receipt_id, outcome, ordinal, position)
             VALUES (7965672, 'created', 1, 2)",
            &[],
        )
        .await
        .unwrap();

    let applied = run(&mut client, &all).await;
    assert!(applied.contains(&DROP_JSON), "the drop runs: {applied:?}");
    assert_eq!(json_columns(&client).await, 0, "all JSON columns are gone");
    db.drop_database().await;
}

#[tokio::test]
async fn the_drop_accepts_legitimate_replacement_and_source_link_drift() {
    let (db, mut client, all) = before_drop_with_snapshot().await;
    client
        .batch_execute(&format!(
            "INSERT INTO public.issues
               (id, thread_id, issue_number, status, created_at, position)
             VALUES (7965612, {THREAD}, '3', 'unread', NOW(), 3);
             INSERT INTO public.cbl_sources
               (id, repository, revision_sha, synced_at, created_at, updated_at)
             VALUES (7965620, 'fixture/drop', 'rev', NOW(), NOW(), NOW());
             INSERT INTO public.cbl_source_lists
               (id, source_id, source_path, name, declared_issue_count, content_hash,
                revision_sha, active, created_at, updated_at)
             VALUES (7965621, 7965620, 'a.cbl', 'A', 2, 'hash-a', 'rev', true, NOW(), NOW());
             INSERT INTO public.custom_cbl_replacement_snapshots
               (id, user_id, list_id, source_list_id, source_revision_sha, source_content_hash,
                list_version_before, list_version_after,
                before_state_json, after_state_json,
                response_json, undo_response_json, created_at)
             VALUES (
               7965700, {USER}, {LIST}, 7965621, 'rev', 'hash-a',
               1, 2,
               '{{\"name\":null,\"description\":\"d\",\"mode\":null,\"entries\":[
                   {{\"issue_id\":{ISSUE1},\"position\":0,\"series_name\":\"Old name\",\"issue_number\":\"99\",\"is_checkpoint\":false,\"checkpoint_target_issue_ids\":[{ISSUE2},{ISSUE1}],\"gate\":\"none\",\"skipped\":false}},
                   {{\"issue_id\":999999,\"position\":1,\"series_name\":\"Gone\",\"issue_number\":\"1\",\"is_checkpoint\":false,\"checkpoint_target_issue_ids\":[],\"gate\":\"none\",\"skipped\":false}}
                 ],\"overlap_decisions\":[
                   {{\"continuing_external_identity_id\":2,\"waiting_external_identity_id\":1}},
                   {{\"continuing_external_identity_id\":1,\"waiting_external_identity_id\":2}}
                 ]}}'::jsonb,
               '{{\"name\":\"After\",\"description\":null,\"mode\":\"strict\",\"updated_at\":\"2026-01-01T00:00:00Z\",\"entries\":[],\"overlap_decisions\":[]}}'::jsonb,
               '{{\"applied_issue_ids\":[{ISSUE1},999999],\"preserved_manual_issue_ids\":[999999]}}'::jsonb,
               '{{\"updated_at\":\"2026-01-01T00:00:00Z\",\"restored_issue_ids\":[999999,{ISSUE1}]}}'::jsonb,
               NOW()
             );
             INSERT INTO public.cbl_replacement_states
               (snapshot_id, side, name, mode, description, updated_at)
             VALUES
               (7965700, 'before', '', 'strict', 'd', NULL),
               (7965700, 'after', 'After', 'strict', NULL, '2026-01-01T00:00:00Z'::timestamptz);
             INSERT INTO public.cbl_replacement_state_entries
               (snapshot_id, side, position, issue_id, gate, is_checkpoint, skipped)
             VALUES (7965700, 'before', 0, {ISSUE1}, 'none', false, false);
             INSERT INTO public.cbl_replacement_state_checkpoint_targets
               (snapshot_id, side, entry_position, issue_id)
             VALUES (7965700, 'before', 0, {ISSUE1}), (7965700, 'before', 0, {ISSUE2});
             INSERT INTO public.cbl_replacement_state_overlap_decisions
               (snapshot_id, side, continuing_external_identity_id, waiting_external_identity_id)
             VALUES (7965700, 'before', 1, 2), (7965700, 'before', 2, 1);
             INSERT INTO public.cbl_replacement_result_issues
               (snapshot_id, kind, position, issue_id)
             VALUES (7965700, 'applied', 0, {ISSUE1}),
                    (7965700, 'restored', 0, {ISSUE1});
             INSERT INTO public.cbl_replacement_undo_responses
               (snapshot_id, updated_at)
             VALUES (7965700, '2026-01-01T00:00:00Z'::timestamptz);

             INSERT INTO public.custom_cbl_source_links
               (id, user_id, cbl_source_list_id, custom_cbl_list_id,
                source_revision_sha, source_content_hash, list_version,
                selections_json, overlap_decisions_json, created_at, updated_at)
             VALUES (7965701, {USER}, 7965621, {LIST}, 'rev', 'hash-a', 1,
                '{{\"entry_decisions\":{{}},\"series_decisions\":{{}},\"series_overrides\":{{}},\"adopted_issue_ids\":[{ISSUE1},999999],\"created_artifacts\":{{\"issue_ids\":[999999,{ISSUE1}],\"thread_ids\":[999999]}}}}'::jsonb,
                '[]'::jsonb, NOW(), NOW());
             INSERT INTO public.cbl_source_link_adopted_issues (link_id, ordinal, issue_id)
             VALUES (7965701, 0, {ISSUE1});
             INSERT INTO public.cbl_source_link_created_issues (link_id, issue_id)
             VALUES (7965701, {ISSUE1});",
            USER = USER,
            LIST = LIST,
            THREAD = THREAD,
            ISSUE1 = ISSUE1,
            ISSUE2 = ISSUE2,
        ))
        .await
        .unwrap();

    let applied = run(&mut client, &all).await;
    assert!(applied.contains(&DROP_JSON), "the drop runs: {applied:?}");
    assert_eq!(json_columns(&client).await, 0, "all JSON columns are gone");
    db.drop_database().await;
}
