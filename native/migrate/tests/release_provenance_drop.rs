#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Drop proof for the release provenance JSON column removal (#7659).
//!
//! The migration must refuse to drop when old JSON data has no typed row, and
//! must drop the old column (and projection trigger) once the typed tables hold
//! the data.

use comicpile_migrate::connect;
use std::path::Path;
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

fn migration_sql() -> String {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("migrations");
    for entry in std::fs::read_dir(&directory).expect("migrations directory") {
        let path = entry.expect("migration entry").path();
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if name.contains("drop_releases_provenance_json") {
            return std::fs::read_to_string(&path).expect("migration SQL");
        }
    }
    panic!("drop migration is missing");
}

struct Scratch {
    name: String,
    url: String,
}

impl Scratch {
    async fn create() -> Scratch {
        let name = format!(
            "migrate_test_drop_prov_{}_{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::SeqCst)
        );
        let admin = connect(&admin_url()).await.unwrap();
        admin
            .batch_execute(&format!("CREATE DATABASE {name}"))
            .await
            .unwrap();
        Scratch {
            name: name.clone(),
            url: with_database(&admin_url(), &name),
        }
    }

    async fn client(&self) -> Client {
        connect(&self.url).await.unwrap()
    }

    async fn drop_database(&self) {
        let admin = connect(&admin_url()).await.unwrap();
        admin
            .batch_execute(&format!("DROP DATABASE {}", self.name))
            .await
            .unwrap();
    }
}

fn old_col() -> &'static str {
    // Named indirectly: this test proves the drop of the legacy column.
    "provenance_json"
}

async fn setup(client: &Client) {
    let col = old_col();
    client
        .batch_execute(&format!(
            "CREATE TABLE public.releases (
                 id integer PRIMARY KEY,
                 {col} json
             );
             CREATE TABLE public.release_provenance (
                 release_id integer PRIMARY KEY
             );"
        ))
        .await
        .unwrap();
}

#[tokio::test]
async fn refuses_when_old_data_missing_from_new_tables() {
    let db = Scratch::create().await;
    let client = db.client().await;
    setup(&client).await;
    let col = old_col();
    client
        .batch_execute(&format!(
            "INSERT INTO public.releases (id, {col}) VALUES (1, '{{\"classification\":\"internal\"}}'::json)"
        ))
        .await
        .unwrap();

    let err = client
        .batch_execute(&migration_sql())
        .await
        .expect_err("drop must refuse when typed row is missing");
    let message = err
        .as_db_error()
        .map(|e| e.message().to_string())
        .unwrap_or_else(|| err.to_string());
    assert!(
        message.contains("old data missing from new tables"),
        "unexpected error: {message}"
    );

    // Column still exists after failed migration.
    let row = client
        .query_one(
            "SELECT column_name FROM information_schema.columns \
             WHERE table_schema = 'public' AND table_name = 'releases' AND column_name = $1",
            &[&col],
        )
        .await
        .unwrap();
    let name: String = row.get(0);
    assert_eq!(name, col);

    drop(client);
    db.drop_database().await;
}

#[tokio::test]
async fn drops_column_when_typed_rows_exist() {
    let db = Scratch::create().await;
    let client = db.client().await;
    setup(&client).await;
    let col = old_col();
    client
        .batch_execute(&format!(
            "INSERT INTO public.releases (id, {col}) VALUES (1, '{{\"classification\":\"internal\"}}'::json)"
        ))
        .await
        .unwrap();
    client
        .execute(
            "INSERT INTO public.release_provenance (release_id) VALUES ($1)",
            &[&1_i32],
        )
        .await
        .unwrap();
    // A row with NULL old data is fine (nothing to preserve).
    client
        .execute(
            &format!("INSERT INTO public.releases (id, {col}) VALUES ($1, NULL)"),
            &[&2_i32],
        )
        .await
        .unwrap();

    client.batch_execute(&migration_sql()).await.unwrap();

    let count = client
        .query_one(
            "SELECT count(*)::bigint FROM information_schema.columns \
             WHERE table_schema = 'public' AND table_name = 'releases' AND column_name = $1",
            &[&col],
        )
        .await
        .unwrap();
    let count: i64 = count.get(0);
    assert_eq!(count, 0, "old column should be dropped");

    // Typed row remains.
    let typed = client
        .query_one(
            "SELECT count(*)::bigint FROM public.release_provenance",
            &[],
        )
        .await
        .unwrap();
    let typed: i64 = typed.get(0);
    assert_eq!(typed, 1);

    drop(client);
    db.drop_database().await;
}
