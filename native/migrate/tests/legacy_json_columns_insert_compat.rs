#![allow(clippy::unwrap_used, clippy::expect_used)]
//! The retired JSON columns of four tables (#7662).
//!
//! Step 1 stopped every read and write of the columns. Step 2, the
//! `drop_retired_json_columns` migration, drops them after a guard that
//! compares values and refuses to drop a document that the typed tables do
//! not hold. These tests prove both states on the real migration chain:
//! before the drop, inserts that omit the columns still work. After it, the
//! columns are gone, the same inserts work, and the guard refuses each kind
//! of document it would lose.

use comicpile_migrate::connect;
use refinery::{Migration, Runner};
use std::sync::atomic::{AtomicU32, Ordering};
use tokio_postgres::Client;

#[path = "support/local_server.rs"]
mod local_server;
#[path = "support/migration_files.rs"]
mod migration_files;

use migration_files::all_migrations;

static NEXT: AtomicU32 = AtomicU32::new(0);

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
            "migrate_test_legacy_insert_{}_{}",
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

/// Version of the #7662 drop migration.
fn drop_version() -> i64 {
    all_migrations()
        .iter()
        .find(|migration| migration.name() == "drop_retired_json_columns")
        .map(|migration| i64::from(migration.version()))
        .expect("the #7662 drop migration exists")
}

/// Every migration, or only those before the #7662 drop.
fn migrations(before_drop: bool) -> Vec<Migration> {
    let drop = drop_version();
    all_migrations()
        .into_iter()
        .filter(|migration| !before_drop || i64::from(migration.version()) < drop)
        .collect()
}

async fn migrate(client: &mut Client, before_drop: bool) -> Result<(), String> {
    let mut runner = Runner::new(&migrations(before_drop));
    runner.set_migration_table_name("public.refinery_schema_history");
    let result = runner
        .run_async(client)
        .await
        .map(|_report| ())
        .map_err(|error| format!("{error:?}"));
    // The baseline carries session-level settings (empty search_path, ...),
    // exactly as the production runner resets after applying them.
    client.batch_execute("RESET ALL").await.unwrap();
    result
}

async fn legacy_column_count(client: &Client) -> i64 {
    client
        .query_one(
            "SELECT count(*) FROM information_schema.columns
             WHERE table_schema = 'public'
               AND (table_name, column_name) IN (
                   ('reading_abandonment_operations', 'preview'),
                   ('delivery_records', 'metadata_json'),
                   ('issue_duplicate_reconciliations', 'details'),
                   ('issue_duplicate_reconciliations', 'undo_snapshot'),
                   ('release_sync_runs', 'failures'),
                   ('release_sync_runs', 'user_failures'))",
            &[],
        )
        .await
        .unwrap()
        .get(0)
}

async fn seed_owner_and_list(client: &Client) {
    client
        .batch_execute(
            "INSERT INTO public.users (id, username)
             VALUES (766200, 'legacy-json-compat-owner');
             INSERT INTO public.custom_cbl_lists
               (id, user_id, name, mode, created_at, updated_at)
             VALUES (766230, 766200, 'Legacy JSON compat list', 'strict', NOW(), NOW());",
        )
        .await
        .unwrap();
}

/// The two writers that stopped filling legacy columns in #7662.
async fn insert_without_legacy_columns(client: &Client) -> (i32, i64) {
    let operation_id: i32 = client
        .query_one(
            "INSERT INTO public.reading_abandonment_operations
                 (user_id, list_id, mode, scope_hash)
             VALUES (766200, 766230, 'whole_list', 'compat-scope-hash')
             RETURNING id",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    let run_id: i64 = client
        .query_one(
            "INSERT INTO public.release_sync_runs (
                 started_at, finished_at, status, success, users_total,
                 users_processed, users_failed, users_deferred, truncated,
                 duration_ms, total_sources, enabled_sources, checked_sources,
                 successful_sources, failed_sources, issues_checked,
                 created_issues, reused_issues, future_skips, unknown_date_skips,
                 conflicts, issue_failures, excluded_sources, skipped_sources,
                 excluded_issues, deferred_sources)
             VALUES (NOW(), NOW(), 'completed', true, 0, 0, 0, 0, false, 0, 0, 0,
                     0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0)
             RETURNING id",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    (operation_id, run_id)
}

#[tokio::test]
async fn before_the_drop_the_columns_exist_and_accept_inserts_that_omit_them() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    migrate(&mut client, true).await.unwrap();

    seed_owner_and_list(&client).await;
    let (operation_id, run_id) = insert_without_legacy_columns(&client).await;
    assert_eq!(legacy_column_count(&client).await, 6);

    let preview_is_null: bool = client
        .query_one(
            "SELECT preview IS NULL FROM public.reading_abandonment_operations
             WHERE id = $1",
            &[&operation_id],
        )
        .await
        .unwrap()
        .get(0);
    assert!(preview_is_null, "the omitted preview column must stay NULL");

    let row = client
        .query_one(
            "SELECT failures::text, user_failures::text
             FROM public.release_sync_runs WHERE id = $1",
            &[&run_id],
        )
        .await
        .unwrap();
    assert_eq!(row.get::<_, String>(0), "[]");
    assert_eq!(row.get::<_, String>(1), "[]");

    drop(client);
    db.drop_database().await;
}

#[tokio::test]
async fn drop_keeps_runs_whose_failures_match_the_typed_rows() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    migrate(&mut client, true).await.unwrap();
    seed_owner_and_list(&client).await;
    seed_run_with_failures(&client, "volume sync failed").await;

    migrate(&mut client, false).await.unwrap();

    assert_eq!(legacy_column_count(&client).await, 0);
    let typed: i64 = client
        .query_one(
            "SELECT count(*) FROM public.release_sync_run_failures WHERE run_id = 766240",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(typed, 2, "the typed failure rows survive the drop");
    // The writers that stopped filling the columns still insert.
    insert_without_legacy_columns(&client).await;

    drop(client);
    db.drop_database().await;
}

/// A run whose JSON lists one source failure and one user failure, with the
/// matching typed rows. The source failure message in the typed row is
/// `typed_message`, so a different message makes the two disagree.
async fn seed_run_with_failures(client: &Client, typed_message: &str) {
    client
        .batch_execute(
            r#"SET session_replication_role = replica;
             INSERT INTO public.release_sync_runs (
                 id, started_at, finished_at, status, success, users_total,
                 users_processed, users_failed, users_deferred, truncated,
                 duration_ms, total_sources, enabled_sources, checked_sources,
                 successful_sources, failed_sources, issues_checked,
                 created_issues, reused_issues, future_skips, unknown_date_skips,
                 conflicts, issue_failures, excluded_sources, skipped_sources,
                 excluded_issues, deferred_sources, failures, user_failures)
             VALUES (766240, NOW(), NOW(), 'completed', false, 1, 1, 1, 0, false,
                     0, 1, 1, 1, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
                     '[{"source_id": 766250, "reading_list_id": null, "thread_id": 766260,
                        "volume_id": 4050, "error": "volume sync failed"}]'::jsonb,
                     '[{"user_id": 766200, "error": "user sync failed"}]'::jsonb);"#,
        )
        .await
        .unwrap();
    client
        .execute(
            "INSERT INTO public.release_sync_run_failures
                 (run_id, kind, ordinal, user_id, source_id, reading_list_id,
                  thread_id, volume_id, message, occurred_at)
             VALUES (766240, 'source', 1, NULL, 766250, NULL, 766260, 4050, $1, NOW()),
                    (766240, 'user', 1, 766200, NULL, NULL, NULL, NULL,
                     'user sync failed', NOW())",
            &[&typed_message],
        )
        .await
        .unwrap();
    client
        .batch_execute("RESET session_replication_role")
        .await
        .unwrap();
}

/// Seeds one document the drop would lose, runs the rest of the chain, and
/// returns the migration error.
async fn refused_drop(seed: &str) -> String {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    migrate(&mut client, true).await.unwrap();
    seed_owner_and_list(&client).await;
    if seed == "release_sync_runs" {
        seed_run_with_failures(&client, "a different message").await;
    } else {
        client
            .batch_execute(&format!(
                "SET session_replication_role = replica; {} RESET session_replication_role;",
                lost_document_sql(seed)
            ))
            .await
            .unwrap();
    }

    let error = migrate(&mut client, false)
        .await
        .expect_err("the guard must refuse the drop");
    assert_eq!(
        legacy_column_count(&client).await,
        6,
        "a refused drop leaves every column in place"
    );
    drop(client);
    db.drop_database().await;
    error
}

fn lost_document_sql(table: &str) -> &'static str {
    match table {
        "reading_abandonment_operations" => {
            "INSERT INTO public.reading_abandonment_operations
                 (user_id, list_id, mode, scope_hash, preview)
             VALUES (766200, 766230, 'whole_list', 'lost-preview', '{\"issues\": [1]}');"
        }
        "delivery_records" => {
            "INSERT INTO public.delivery_records
                 (source_repository, target_repository, target_branch, status,
                  worker_id, metadata_json, created_at, updated_at)
             VALUES ('fixture/source', 'JoshCLWren/comic-pile', 'main', 'pending',
                     'fixture-worker', '{\"pr\": 7662}', NOW(), NOW());"
        }
        "issue_duplicate_reconciliations" => {
            "INSERT INTO public.issue_duplicate_reconciliations
                 (user_id, canonical_issue_id, duplicate_issue_ids, preview_token, details)
             VALUES (766200, 766270, '{766271}', 'lost-details', '{\"moved\": 2}');"
        }
        other => panic!("no lost-document fixture for {other}"),
    }
}

#[tokio::test]
async fn drop_refuses_release_sync_failures_that_differ_from_the_typed_rows() {
    let error = refused_drop("release_sync_runs").await;
    assert!(error.contains("1 release sync runs"), "{error}");
}

#[tokio::test]
async fn drop_refuses_a_reading_abandonment_preview() {
    let error = refused_drop("reading_abandonment_operations").await;
    assert!(
        error.contains("1 reading abandonment operations"),
        "{error}"
    );
}

#[tokio::test]
async fn drop_refuses_delivery_metadata() {
    let error = refused_drop("delivery_records").await;
    assert!(error.contains("1 delivery records"), "{error}");
}

#[tokio::test]
async fn drop_refuses_duplicate_reconciliation_details() {
    let error = refused_drop("issue_duplicate_reconciliations").await;
    assert!(error.contains("1 duplicate reconciliations"), "{error}");
}
