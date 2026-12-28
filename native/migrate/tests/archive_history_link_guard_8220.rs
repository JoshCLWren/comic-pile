#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #8220 regression: archive_reader_history() must not reference the dropped
//! row_data column, and must null stale FK links during cascades.

use comicpile_migrate::connect;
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
            "migrate_test_archive_guard_8220_{}_{}",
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

fn all_migrations() -> Vec<refinery::Migration> {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("migrations");
    let mut entries: Vec<(i32, String, String)> = std::fs::read_dir(&dir)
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
    entries.sort_by_key(|(version, _, _)| *version);
    entries
        .into_iter()
        .map(|(_, name, sql)| refinery::Migration::unapplied(&name, &sql).unwrap())
        .collect()
}

async fn migrated_client() -> (Scratch, Client) {
    let scratch = Scratch::create().await;
    let mut client = scratch.client().await;
    let mut runner = refinery::Runner::new(&all_migrations());
    runner.set_migration_table_name("public.refinery_schema_history");
    runner.run_async(&mut client).await.unwrap();
    client.batch_execute("RESET ALL").await.unwrap();
    (scratch, client)
}

#[tokio::test]
async fn archive_trigger_works_without_row_data_and_survives_cascade() {
    let (scratch, client) = migrated_client().await;

    client
        .batch_execute(
            r#"
INSERT INTO users (id, username) VALUES (8220001, 'reader-8220');
INSERT INTO threads (id, user_id, title, issues_remaining, queue_position, status)
VALUES (8220002, 8220001, 'Series', 1, 1, 'active');
INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
VALUES (8220003, 8220002, '1', 'read', NOW(), 1);
INSERT INTO events (id, type, user_id, thread_id, issue_id)
VALUES (8220004, 'snooze', 8220001, 8220002, 8220003);
DELETE FROM events WHERE id = 8220004;
"#,
        )
        .await
        .unwrap();

    let archived: i64 = client
        .query_one(
            "SELECT count(*) FROM public.reader_history_records WHERE source_table = 'events' AND source_id = 8220004",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(archived, 1, "event delete should archive one row");

    // Cascading thread delete removes issues while archive rows still link
    // those targets; the link guard and immutable-trigger FK-null path must
    // both survive without referencing dropped row_data.
    client
        .execute("DELETE FROM threads WHERE id = 8220002", &[])
        .await
        .unwrap();

    let remaining_threads: i64 = client
        .query_one(
            "SELECT count(*) FROM public.threads WHERE id = 8220002",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(remaining_threads, 0);

    // User row remains deletable after the cascade.
    client
        .execute("DELETE FROM users WHERE id = 8220001", &[])
        .await
        .unwrap();

    scratch.drop_database().await;
}
