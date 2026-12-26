#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #7776: drop `threads.manual_creator_credits`.
//!
//! The guard test proves no application code references the dropped JSON
//! column (all reads use `thread_manual_credits_json` and writers write to
//! `thread_manual_credits` directly). The DB-backed test runs the real drop
//! migration against a scratch database and proves the column, its dual-write
//! trigger and its sync functions are removed while the typed table keeps
//! serving reads.

use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};

use comicpile_migrate::connect;
use tokio_postgres::Client;

#[path = "support/local_server.rs"]
mod local_server;

const DROP_VERSION: i32 = 1798257948;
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
            "migrate_test_drop_threads_manual_creator_credits_{}_{}",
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

    async fn drop_database(self) {
        let admin = connect(&admin_url()).await.unwrap();
        admin
            .batch_execute(&format!("DROP DATABASE {} WITH (FORCE)", self.name))
            .await
            .unwrap();
    }
}

/// The repository's real migrations, sorted the way refinery applies them.
fn real_migrations() -> Vec<refinery::Migration> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("migrations");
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
        .into_iter()
        .map(|(_, name, sql)| refinery::Migration::unapplied(&name, &sql).unwrap())
        .collect()
}

/// All migrations that precede the drop: the schema the drop starts from.
fn migrations_before_drop() -> Vec<refinery::Migration> {
    real_migrations()
        .into_iter()
        .filter(|migration| migration.version() < DROP_VERSION)
        .collect()
}

/// Only the drop migration itself.
fn drop_migration() -> Vec<refinery::Migration> {
    real_migrations()
        .into_iter()
        .filter(|migration| migration.version() == DROP_VERSION)
        .collect()
}

async fn run(client: &mut Client, migrations: &[refinery::Migration]) {
    let mut runner = refinery::Runner::new(migrations);
    runner.set_migration_table_name("public.refinery_schema_history");
    runner.run_async(client).await.unwrap();
    client.batch_execute("RESET ALL").await.unwrap();
}

async fn has_column(client: &Client, table: &str, column: &str) -> bool {
    client
        .query_one(
            "SELECT EXISTS (SELECT 1 FROM information_schema.columns
             WHERE table_schema = 'public' AND table_name = $1
               AND column_name = $2)",
            &[&table, &column],
        )
        .await
        .unwrap()
        .get(0)
}

async fn has_trigger(client: &Client, trigger: &str) -> bool {
    client
        .query_one(
            "SELECT EXISTS (SELECT 1 FROM pg_trigger
             WHERE tgname = $1 AND NOT tgisinternal)",
            &[&trigger],
        )
        .await
        .unwrap()
        .get(0)
}

async fn has_function(client: &Client, function: &str) -> bool {
    client
        .query_one(
            "SELECT EXISTS (SELECT 1 FROM pg_proc WHERE proname = $1)",
            &[&function],
        )
        .await
        .unwrap()
        .get(0)
}

/// One thread with a credit, seeded through the JSON column while it still
/// exists. The dual-write trigger mirrors it into the typed table.
async fn seed_thread(client: &Client) {
    client
        .batch_execute(
            "INSERT INTO public.users (id, username) VALUES (977600, 'credits-owner');
             INSERT INTO public.threads
               (id, user_id, title, issues_remaining, queue_position, status,
                manual_creator_credits, is_test, is_blocked,
                queue_position_is_manual, created_at)
             VALUES (977601, 977600, 'Credits thread', 1, 1, 'active',
                     '[{\"name\":\"Jane Doe\",\"roles\":[\"Writer\"]}]'::json,
                     false, false, false, NOW());",
        )
        .await
        .unwrap();
}

async fn typed_rows(client: &Client, thread_id: i32) -> Vec<(String, Option<String>)> {
    client
        .query(
            "SELECT name, role FROM public.thread_manual_credits
             WHERE thread_id = $1 ORDER BY \"position\"",
            &[&thread_id],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| (row.get(0), row.get(1)))
        .collect()
}

/// Guard: no application code references the `threads.manual_creator_credits`
// column. Every reader uses `thread_manual_credits_json` and every writer
// writes to `thread_manual_credits` directly, so the column is fully unused.
#[test]
fn no_application_code_references_the_dropped_column() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../roll-service/src");
    let mut found = Vec::new();
    scan_rs_files(&src, &mut found);
    assert!(
        found.is_empty(),
        "application code must not reference threads.manual_creator_credits:\n{}",
        found.join("\n")
    );
}

/// Recursively collect `threads.manual_creator_credits` references in `.rs`
/// files under `directory`.
fn scan_rs_files(directory: &Path, found: &mut Vec<String>) {
    let mut entries: Vec<_> = std::fs::read_dir(directory)
        .unwrap()
        .filter_map(|entry| entry.ok())
        .collect();
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let path = entry.path();
        if path.is_dir() {
            scan_rs_files(&path, found);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            let text = std::fs::read_to_string(&path).unwrap();
            for (line, source_line) in text.lines().enumerate() {
                if source_line.contains("threads.manual_creator_credits") {
                    found.push(format!(
                        "{}:{}: {}",
                        path.display(),
                        line + 1,
                        source_line
                    ));
                }
            }
        }
    }
}

#[tokio::test]
async fn drop_removes_column_trigger_and_functions_keeping_typed_reads() {
    let db = Scratch::create().await;
    let mut client = db.client().await;

    // Everything up to (but not including) the drop: the column, trigger and
    // sync functions exist.
    run(&mut client, &migrations_before_drop()).await;
    assert!(has_column(&client, "threads", "manual_creator_credits").await);
    assert!(has_trigger(&client, "tr_threads_manual_creator_credits").await);
    assert!(has_function(&client, "thread_manual_credits_sync").await);

    // Seed through the JSON column: the trigger mirrors it to the typed table.
    seed_thread(&client).await;
    assert_eq!(
        typed_rows(&client, 977601).await,
        vec![("Jane Doe".to_string(), Some("Writer".to_string()))]
    );

    // Apply the drop migration: only it runs.
    let report = {
        let mut runner = refinery::Runner::new(&drop_migration());
        runner.set_migration_table_name("public.refinery_schema_history");
        runner.run_async(&mut client).await.unwrap()
    };
    let applied: Vec<i32> = report
        .applied_migrations()
        .iter()
        .map(|migration| migration.version())
        .collect();
    assert_eq!(applied, vec![DROP_VERSION]);
    client.batch_execute("RESET ALL").await.unwrap();

    // The column, trigger and sync functions are gone.
    assert!(!has_column(&client, "threads", "manual_creator_credits").await);
    assert!(!has_trigger(&client, "tr_threads_manual_creator_credits").await);
    assert!(!has_function(&client, "thread_manual_credits_sync").await);

    // The thread row itself survives and the typed table still serves reads.
    let row = client
        .query_one(
            "SELECT title, status FROM public.threads WHERE id = 977601",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(row.get::<_, String>(0), "Credits thread");
    assert_eq!(row.get::<_, String>(1), "active");
    assert_eq!(
        typed_rows(&client, 977601).await,
        vec![("Jane Doe".to_string(), Some("Writer".to_string()))]
    );
    let rebuilt: serde_json::Value = client
        .query_one("SELECT public.thread_manual_credits_json(977601)::text", &[])
        .await
        .unwrap()
        .get::<_, String>(0)
        .parse()
        .unwrap();
    assert_eq!(
        rebuilt,
        serde_json::json!([{"name": "Jane Doe", "roles": ["Writer"]}])
    );

    drop(client);
    db.drop_database().await;
}
