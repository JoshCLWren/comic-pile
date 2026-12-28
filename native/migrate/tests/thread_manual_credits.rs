#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Backfill, dual-write and read-path proof for `thread_manual_credits`
//! (#7586).
//!
//! The migration is additive: it creates `thread_manual_credits`, a sync
//! function, a dual-write trigger on the legacy JSON column and the
//! `thread_manual_credits_json` read helper, then copies the existing JSON.
//! These tests run the real migration SQL against a scratch database named by
//! `MIGRATE_TEST_DATABASE_URL` with the minimal `threads` columns the
//! migration reads (id and the legacy JSON column).

use comicpile_migrate::connect;
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};
use tokio_postgres::Client;

#[path = "support/local_server.rs"]
mod local_server;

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

/// The real migration SQL, located by slug so a renumbering stays valid.
fn migration_sql() -> String {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("migrations");
    for entry in std::fs::read_dir(&directory).expect("migrations directory") {
        let path = entry.expect("migration entry").path();
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if name.contains("thread_manual_credits")
            && !name.contains("drop_threads_manual_creator_credits")
        {
            return std::fs::read_to_string(&path).expect("migration SQL");
        }
    }
    panic!("thread manual credits migration is missing");
}

struct Scratch {
    name: String,
    url: String,
}

impl Scratch {
    async fn create() -> Scratch {
        let name = format!(
            "migrate_test_thread_manual_credits_{}_{}",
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

    async fn drop_database(&self) {
        let admin = connect(&admin_url()).await.unwrap();
        admin
            .batch_execute(&format!("DROP DATABASE {} WITH (FORCE)", self.name))
            .await
            .unwrap();
    }
}

const MINIMAL_THREADS: &str = "CREATE TABLE public.threads (\
     id integer PRIMARY KEY, \
     title text NOT NULL DEFAULT '', \
     manual_creator_credits json NOT NULL DEFAULT '[]'::json);";

/// Normalized credits, a legacy comma-separated role string, invalid entries
/// (blank name, missing name, non-object), a credit with no role, an empty
/// list and a non-array document.
const SEED: &str = r#"
INSERT INTO public.threads (id, title, manual_creator_credits) VALUES
(1, 'Normalized', $json$[
    {"name": "Alan Moore", "roles": ["Writer", "Artist"]},
    {"name": "Dave Gibbons", "roles": []}
]$json$::json),
(2, 'Legacy', $json$[
    {"name": "Legacy One", "roles": "Writer, Artist"},
    {"name": "  "},
    {"roles": ["Writer"]},
    42,
    {"name": "No Roles"},
    {"name": "Empty Roles", "roles": [" ", "Writer", 3]}
]$json$::json),
(3, 'Empty', '[]'::json),
(4, 'Not an array', '"oops"'::json);
"#;

async fn typed_rows(client: &Client, thread_id: i32) -> Vec<(String, Option<String>, i32)> {
    client
        .query(
            "SELECT name, role, \"position\" FROM public.thread_manual_credits \
             WHERE thread_id = $1 ORDER BY \"position\"",
            &[&thread_id],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| (row.get(0), row.get(1), row.get(2)))
        .collect()
}

/// Every thread's rebuilt credits equal the normalized JSON that was stored.
async fn assert_backfill_parity(client: &Client, expected: &[(i32, serde_json::Value)]) {
    for (thread_id, want) in expected {
        let rebuilt: serde_json::Value = client
            .query_one(
                "SELECT public.thread_manual_credits_json($1)::text",
                &[thread_id],
            )
            .await
            .unwrap()
            .get::<_, String>(0)
            .parse()
            .unwrap();
        assert_eq!(&rebuilt, want, "thread {thread_id} rebuilt credits");
    }
}

#[tokio::test]
async fn backfills_typed_rows_and_rebuilds_the_same_credits() {
    let db = Scratch::create().await;
    let client = db.client().await;
    client.batch_execute(MINIMAL_THREADS).await.unwrap();
    client.batch_execute(SEED).await.unwrap();
    let sql = migration_sql();
    client.batch_execute(&sql).await.unwrap();

    assert_eq!(
        typed_rows(&client, 1).await,
        vec![
            ("Alan Moore".to_string(), Some("Writer".to_string()), 0),
            ("Alan Moore".to_string(), Some("Artist".to_string()), 1),
            ("Dave Gibbons".to_string(), None, 2),
        ]
    );
    assert_eq!(
        typed_rows(&client, 2).await,
        vec![
            ("Legacy One".to_string(), Some("Writer".to_string()), 0),
            ("Legacy One".to_string(), Some("Artist".to_string()), 1),
            ("No Roles".to_string(), None, 2),
            ("Empty Roles".to_string(), Some("Writer".to_string()), 3),
        ]
    );
    assert!(typed_rows(&client, 3).await.is_empty());
    assert!(typed_rows(&client, 4).await.is_empty());

    assert_backfill_parity(
        &client,
        &[
            (
                1,
                serde_json::json!([
                    {"name": "Alan Moore", "roles": ["Writer", "Artist"]},
                    {"name": "Dave Gibbons", "roles": []}
                ]),
            ),
            (
                2,
                serde_json::json!([
                    {"name": "Legacy One", "roles": ["Writer", "Artist"]},
                    {"name": "No Roles", "roles": []},
                    {"name": "Empty Roles", "roles": ["Writer"]}
                ]),
            ),
            (3, serde_json::json!([])),
            (4, serde_json::json!([])),
        ],
    )
    .await;

    // Schema comments carry the database defaults: the provider id is an
    // external id (ADR R2), and the rows cascade with their thread.
    let comment: Option<String> = client
        .query_one(
            "SELECT col_description('public.thread_manual_credits'::regclass, 4)",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(comment.as_deref(), Some("external-id"));

    // Idempotent rerun: only the copy statement runs again and inserts nothing.
    let (_, copy) = sql
        .rsplit_once("INSERT INTO public.thread_manual_credits")
        .expect("migration has the backfill copy");
    let copy = format!("INSERT INTO public.thread_manual_credits{copy}");
    client.batch_execute(&copy).await.unwrap();
    let count: i64 = client
        .query_one("SELECT count(*) FROM public.thread_manual_credits", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(count, 7, "rerun must not duplicate rows");

    drop(client);
    db.drop_database().await;
}

#[tokio::test]
async fn trigger_dual_writes_inserts_updates_and_cascade() {
    let db = Scratch::create().await;
    let client = db.client().await;
    client.batch_execute(MINIMAL_THREADS).await.unwrap();
    client.batch_execute(&migration_sql()).await.unwrap();

    // Insert through the JSON column only: the trigger fills the typed rows.
    client
        .batch_execute(
            r#"INSERT INTO public.threads (id, title, manual_creator_credits)
               VALUES (10, 'Inserted', '[{"name":"First","roles":["Writer","Artist"]}]'::json);"#,
        )
        .await
        .unwrap();
    assert_eq!(
        typed_rows(&client, 10).await,
        vec![
            ("First".to_string(), Some("Writer".to_string()), 0),
            ("First".to_string(), Some("Artist".to_string()), 1),
        ]
    );

    // Update of the JSON column replaces the rows, including the no-role row.
    client
        .batch_execute(
            r#"UPDATE public.threads
               SET manual_creator_credits = '[{"name":"Second","roles":[]}]'::json
               WHERE id = 10;"#,
        )
        .await
        .unwrap();
    assert_eq!(
        typed_rows(&client, 10).await,
        vec![("Second".to_string(), None, 0)]
    );
    let rebuilt: serde_json::Value = client
        .query_one("SELECT public.thread_manual_credits_json(10)::text", &[])
        .await
        .unwrap()
        .get::<_, String>(0)
        .parse()
        .unwrap();
    assert_eq!(
        rebuilt,
        serde_json::json!([{"name": "Second", "roles": []}])
    );

    // An update of an unrelated column leaves the typed rows untouched.
    client
        .batch_execute("UPDATE public.threads SET title = 'Renamed' WHERE id = 10;")
        .await
        .unwrap();
    assert_eq!(
        typed_rows(&client, 10).await,
        vec![("Second".to_string(), None, 0)]
    );

    // Deleting the thread cascades to its rows.
    client
        .batch_execute("DELETE FROM public.threads WHERE id = 10;")
        .await
        .unwrap();
    assert!(typed_rows(&client, 10).await.is_empty());

    drop(client);
    db.drop_database().await;
}
