#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Backfill proof for the release-sync failure normalization (#7655).
//!
//! The migration is additive: it creates `release_sync_run_failures`, copies
//! both legacy JSON arrays into it and refuses to silently lose a row it
//! cannot represent. These tests run the real migration SQL against a scratch
//! database named by `MIGRATE_TEST_DATABASE_URL`, using only the columns the
//! migration reads and the parent rows its foreign keys require.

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
        if name.contains("release_sync_failure_tables") {
            return std::fs::read_to_string(&path).expect("migration SQL");
        }
    }
    panic!("release sync failure normalization migration is missing");
}

/// The server's own refusal text. `tokio-postgres` renders a database error
/// as the literal `db error` in `Display`, so walk the source chain down to
/// the `DbError` carrying the counted `RAISE` message.
fn db_error_message(error: &tokio_postgres::Error) -> &str {
    let mut current: Option<&(dyn std::error::Error + 'static)> = Some(error);
    while let Some(error) = current {
        if let Some(db) = error
            .downcast_ref::<tokio_postgres::Error>()
            .and_then(tokio_postgres::Error::as_db_error)
        {
            return db.message();
        }
        current = std::error::Error::source(error);
    }
    panic!("no database error in the chain: {error}");
}

struct Scratch {
    name: String,
    url: String,
}

impl Scratch {
    async fn create() -> Scratch {
        let name = format!(
            "migrate_test_release_sync_failure_{}_{}",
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
            .batch_execute(&format!("DROP DATABASE {}", self.name))
            .await
            .unwrap();
    }
}

const MINIMAL_SCHEMA: &str = "\
CREATE TABLE public.users (id integer PRIMARY KEY);\
CREATE TABLE public.custom_cbl_lists (id integer PRIMARY KEY);\
CREATE TABLE public.threads (id integer PRIMARY KEY);\
CREATE TABLE public.thread_release_follows (id integer PRIMARY KEY);\
CREATE TABLE public.release_sync_runs (\
    id bigint PRIMARY KEY,\
    finished_at timestamp with time zone NOT NULL,\
    failures jsonb NOT NULL DEFAULT '[]'::jsonb,\
    user_failures jsonb NOT NULL DEFAULT '[]'::jsonb);";

const SEED: &str = r#"
INSERT INTO public.users (id) VALUES (7), (8);
INSERT INTO public.custom_cbl_lists (id) VALUES (8410), (8411);
INSERT INTO public.threads (id) VALUES (9410), (9411);
INSERT INTO public.thread_release_follows (id) VALUES (11410), (11411);
INSERT INTO public.release_sync_runs (id, finished_at, failures, user_failures) VALUES
(1, '2026-12-20 01:00:00+00', '[]'::jsonb, '[]'::jsonb),
(2, '2026-12-20 02:00:00+00',
 $json$[{"source_id": 11410, "reading_list_id": 8410, "thread_id": 9410, "volume_id": 4050, "error": "volume sync failed"},
        {"source_id": 11411, "reading_list_id": null, "thread_id": 9411, "volume_id": -1, "error": "bad volume id"}]$json$::jsonb,
 $json$[{"user_id": 7, "error": "user sync failed"}]$json$::jsonb),
(3, '2026-12-20 03:00:00+00',
 $json$[{"source_id": 11410, "reading_list_id": null, "thread_id": 9410, "volume_id": 4050, "error": "source sync failed"}]$json$::jsonb,
 $json$[{"user_id": 8, "error": "second user failed"}]$json$::jsonb);
"#;

#[tokio::test]
async fn backfills_both_failure_kinds_and_repeats_without_duplicating() {
    let db = Scratch::create().await;
    let client = db.client().await;
    client.batch_execute(MINIMAL_SCHEMA).await.unwrap();
    client.batch_execute(SEED).await.unwrap();
    let sql = migration_sql();
    client.batch_execute(&sql).await.unwrap();

    let rows = client
        .query(
            "SELECT run_id, kind, ordinal, source_id, reading_list_id, thread_id, volume_id, \
                    user_id, message \
             FROM public.release_sync_run_failures ORDER BY run_id, kind, ordinal",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(rows.len(), 5, "every fixture element becomes one typed row");

    // Run 2: two source failures keep their order and every odd value, then
    // the owner failure.
    let first = &rows[0];
    assert_eq!(first.get::<_, i64>("run_id"), 2);
    assert_eq!(first.get::<_, String>("kind"), "source");
    assert_eq!(first.get::<_, i32>("ordinal"), 1);
    assert_eq!(first.get::<_, i32>("source_id"), 11410);
    assert_eq!(first.get::<_, Option<i32>>("reading_list_id"), Some(8410));
    assert_eq!(first.get::<_, i32>("thread_id"), 9410);
    assert_eq!(first.get::<_, i32>("volume_id"), 4050);
    assert_eq!(first.get::<_, Option<i32>>("user_id"), None);
    assert_eq!(first.get::<_, String>("message"), "volume sync failed");

    let second = &rows[1];
    assert_eq!(second.get::<_, String>("kind"), "source");
    assert_eq!(second.get::<_, i32>("ordinal"), 2);
    assert_eq!(second.get::<_, i32>("source_id"), 11411);
    assert_eq!(
        second.get::<_, Option<i32>>("reading_list_id"),
        None,
        "a null reading list stays null"
    );
    assert_eq!(second.get::<_, i32>("thread_id"), 9411);
    assert_eq!(
        second.get::<_, i32>("volume_id"),
        -1,
        "a corrupt-volume failure keeps its -1"
    );
    assert_eq!(second.get::<_, String>("message"), "bad volume id");

    let owner = &rows[2];
    assert_eq!(owner.get::<_, i64>("run_id"), 2);
    assert_eq!(owner.get::<_, String>("kind"), "user");
    assert_eq!(owner.get::<_, i32>("ordinal"), 1);
    assert_eq!(owner.get::<_, Option<i32>>("user_id"), Some(7));
    assert_eq!(owner.get::<_, Option<i32>>("source_id"), None);
    assert_eq!(owner.get::<_, String>("message"), "user sync failed");

    assert_eq!(rows[3].get::<_, i64>("run_id"), 3);
    assert_eq!(rows[3].get::<_, String>("kind"), "source");
    assert_eq!(rows[4].get::<_, String>("kind"), "user");
    assert_eq!(rows[4].get::<_, Option<i32>>("user_id"), Some(8));

    // The empty arrays on run 1 produce no rows, and every copied row carries
    // the run's finish time as occurred_at.
    let empty_runs: i64 = client
        .query_one(
            "SELECT count(*) FROM public.release_sync_run_failures WHERE run_id = 1",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(empty_runs, 0);
    let wrong_times: i64 = client
        .query_one(
            "SELECT count(*) FROM public.release_sync_run_failures f \
             JOIN public.release_sync_runs r ON r.id = f.run_id \
             WHERE f.occurred_at <> r.finished_at",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(wrong_times, 0);

    // Re-run only the copy statements: the DDL is already applied, and the
    // backfill must stay an idempotent INSERT ... ON CONFLICT DO NOTHING.
    let (_, copy) = sql
        .split_once("INSERT INTO public.release_sync_run_failures")
        .expect("migration has the failure copy");
    let copy = format!("INSERT INTO public.release_sync_run_failures{copy}");
    client.batch_execute(&copy).await.unwrap();
    let count: i64 = client
        .query_one("SELECT count(*) FROM public.release_sync_run_failures", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(count, 5, "a rerun inserts nothing");
    let message: String = client
        .query_one(
            "SELECT message FROM public.release_sync_run_failures \
             WHERE run_id = 2 AND kind = 'source' AND ordinal = 2",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(message, "bad volume id", "a rerun never rewrites a row");

    drop(client);
    db.drop_database().await;
}

#[tokio::test]
async fn malformed_json_raises_with_a_count_and_creates_nothing() {
    let db = Scratch::create().await;
    let client = db.client().await;
    client.batch_execute(MINIMAL_SCHEMA).await.unwrap();
    client
        .batch_execute(
            r#"
INSERT INTO public.release_sync_runs (id, finished_at, failures, user_failures) VALUES
(1, NOW(), '{"not": "an array"}'::jsonb, '[]'::jsonb),
(2, NOW(), '[]'::jsonb, $json$[{"user_id": 7}]$json$::jsonb);
"#,
        )
        .await
        .unwrap();
    client.batch_execute("BEGIN").await.unwrap();
    let error = client
        .batch_execute(&migration_sql())
        .await
        .expect_err("malformed failures block the migration");
    client.batch_execute("ROLLBACK").await.unwrap();
    let message = db_error_message(&error);
    assert!(
        message.contains("release sync failure normalization"),
        "{message}"
    );
    assert!(message.contains("2 release_sync_runs row(s)"), "{message}");
    assert!(message.contains("first run id 1"), "{message}");
    let created: bool = client
        .query_one(
            "SELECT to_regclass('public.release_sync_run_failures') IS NOT NULL",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert!(
        !created,
        "a refused migration must not leave partial objects"
    );

    drop(client);
    db.drop_database().await;
}
