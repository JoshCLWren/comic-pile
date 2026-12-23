#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Insert compatibility while the retired JSON columns still exist (#7662).
//!
//! The drop ships in its own later pull request, so the legacy columns remain
//! in this schema. The writers that stopped filling them must still insert:
//! `reading_abandonment_operations.preview` is the NOT NULL case the companion
//! migration relaxes, and the `release_sync_runs` failure columns keep their
//! defaults. This test applies every committed migration, inserts while
//! omitting those columns, and reads back what the database stored.

use comicpile_migrate::connect;
use refinery::{Migration, Runner};
use std::sync::atomic::{AtomicU32, Ordering};
use tokio_postgres::Client;

#[path = "support/local_server.rs"]
mod local_server;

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
async fn legacy_columns_still_exist_and_accept_inserts_that_omit_them() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    let mut runner = Runner::new(&all_migrations());
    runner.set_migration_table_name("public.refinery_schema_history");
    runner.run_async(&mut client).await.unwrap();
    // The baseline carries session-level settings (empty search_path, ...),
    // exactly as the production runner resets after applying them.
    client.batch_execute("RESET ALL").await.unwrap();

    seed_owner_and_list(&client).await;
    let (operation_id, run_id) = insert_without_legacy_columns(&client).await;

    // The columns are still part of this schema; only the drop removes them.
    let columns: i64 = client
        .query_one(
            "SELECT count(*) FROM information_schema.columns
             WHERE table_schema = 'public'
               AND (table_name, column_name) IN (
                   ('reading_abandonment_operations', 'preview'),
                   ('release_sync_runs', 'failures'),
                   ('release_sync_runs', 'user_failures'))",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(columns, 3, "legacy columns must still exist in this PR");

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
