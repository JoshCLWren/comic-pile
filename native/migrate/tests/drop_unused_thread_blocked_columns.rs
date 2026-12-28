#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #7594 DB-backed regression for
//! `U1797968542__drop_unused_thread_blocked_columns`: the migration removes
//! both legacy columns when present, and succeeds without changing data when
//! they are already absent.

use comicpile_migrate::connect;
use std::sync::atomic::{AtomicU32, Ordering};
use tokio_postgres::Client;

#[path = "support/local_server.rs"]
mod local_server;

const DROP_COLUMNS: i32 = 1797968542;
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
            "migrate_test_drop_thread_blocked_{}_{}",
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

async fn apply_before_drop(client: &mut Client) {
    let before: Vec<refinery::Migration> = all_migrations()
        .into_iter()
        .filter(|migration| migration.version() < DROP_COLUMNS)
        .collect();
    let mut runner = refinery::Runner::new(&before);
    runner.set_migration_table_name("public.refinery_schema_history");
    runner.run_async(client).await.unwrap();
    client.batch_execute("RESET ALL").await.unwrap();
}

async fn apply_through_drop(client: &mut Client) {
    let through: Vec<refinery::Migration> = all_migrations()
        .into_iter()
        .filter(|migration| migration.version() <= DROP_COLUMNS)
        .collect();
    let mut runner = refinery::Runner::new(&through);
    runner.set_migration_table_name("public.refinery_schema_history");
    let report = runner.run_async(client).await.unwrap();
    let applied: Vec<i32> = report
        .applied_migrations()
        .iter()
        .map(|migration| migration.version())
        .collect();
    assert_eq!(applied, vec![DROP_COLUMNS]);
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

async fn seed_thread(client: &Client) {
    client
        .batch_execute(
            "INSERT INTO public.users (id, username) VALUES (9401, 'legacy-reader');
             INSERT INTO public.threads
                 (id, user_id, title, format, issues_remaining, queue_position, status)
             VALUES (9402, 9401, 'Blocked leftovers', 'Comic', 2, 1, 'active');",
        )
        .await
        .unwrap();
}

async fn assert_seed_thread_intact(client: &Client) {
    let row = client
        .query_one(
            "SELECT title, status, issues_remaining FROM public.threads WHERE id = 9402",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(row.get::<_, String>(0), "Blocked leftovers");
    assert_eq!(row.get::<_, String>(1), "active");
    assert_eq!(row.get::<_, i32>(2), 2);
}

#[tokio::test]
async fn drop_removes_present_columns_and_is_a_noop_when_absent() {
    // Case 1: both legacy columns exist with values. The migration removes
    // them and leaves the thread row intact.
    let with_columns = Scratch::create().await;
    let mut client = with_columns.client().await;
    apply_before_drop(&mut client).await;
    seed_thread(&client).await;
    client
        .batch_execute(
            "ALTER TABLE public.threads ADD COLUMN blocked_by_issue_ids json;
             ALTER TABLE public.threads ADD COLUMN blocked_by_thread_ids json;
             UPDATE public.threads
             SET blocked_by_issue_ids = '[1, 2]'::json,
                 blocked_by_thread_ids = '[3]'::json
             WHERE id = 9402;",
        )
        .await
        .unwrap();
    assert!(has_column(&client, "threads", "blocked_by_issue_ids").await);
    assert!(has_column(&client, "threads", "blocked_by_thread_ids").await);

    apply_through_drop(&mut client).await;
    assert!(!has_column(&client, "threads", "blocked_by_issue_ids").await);
    assert!(!has_column(&client, "threads", "blocked_by_thread_ids").await);
    assert_seed_thread_intact(&client).await;
    drop(client);
    with_columns.drop_database().await;

    // Case 2: the baseline never creates the columns. The migration still
    // succeeds and changes no thread data.
    let without_columns = Scratch::create().await;
    let mut client = without_columns.client().await;
    apply_before_drop(&mut client).await;
    assert!(!has_column(&client, "threads", "blocked_by_issue_ids").await);
    assert!(!has_column(&client, "threads", "blocked_by_thread_ids").await);
    seed_thread(&client).await;

    apply_through_drop(&mut client).await;
    assert!(!has_column(&client, "threads", "blocked_by_issue_ids").await);
    assert!(!has_column(&client, "threads", "blocked_by_thread_ids").await);
    assert_seed_thread_intact(&client).await;
    drop(client);
    without_columns.drop_database().await;
}
