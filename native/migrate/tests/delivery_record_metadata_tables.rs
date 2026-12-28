#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Backfill proof for the delivery metadata normalization (#7653).
//!
//! The migration is additive: it creates `delivery_record_metadata`, copies
//! the legacy `delivery_records.metadata_json` object into typed rows, and
//! refuses to silently lose a row it cannot represent. These tests run the
//! real migration SQL against a scratch database named by
//! `MIGRATE_TEST_DATABASE_URL`, using the minimal `delivery_records` columns
//! the migration reads (id and metadata_json); full schema application is
//! covered by the migration runner and schema parity suites.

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
        if name.contains("delivery_record_metadata_tables") {
            return std::fs::read_to_string(&path).expect("migration SQL");
        }
    }
    panic!("delivery record metadata migration is missing");
}

/// The server's own message: `Display` for a database error is the opaque
/// `db error`, and the raised text only exists on the `DbError` in the source
/// chain (the same reason the runner walks it, #6570).
fn error_chain_message(error: &tokio_postgres::Error) -> String {
    let mut message = error.to_string();
    let mut source = std::error::Error::source(error);
    while let Some(cause) = source {
        message.push_str(&format!(": {cause}"));
        source = std::error::Error::source(cause);
    }
    message
}

struct Scratch {
    name: String,
    url: String,
}

impl Scratch {
    async fn create() -> Scratch {
        let name = format!(
            "migrate_test_delivery_metadata_{}_{}",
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

const MINIMAL_DELIVERY_RECORDS: &str = "CREATE TABLE public.delivery_records (\
     id integer PRIMARY KEY, metadata_json json NOT NULL);";

/// Every scalar type variant, an empty object, repeated keys across different
/// rows with different types, and a JSON object with duplicate keys (the
/// pinned shape is the `jsonb` view, which keeps the last duplicate).
const SEED: &str = r#"
INSERT INTO public.delivery_records (id, metadata_json) VALUES
(1, '{}'::json),
(2, $json${
  "string": "hello",
  "empty_string": "",
  "unicode": "h\u00e9llo \u2603",
  "integer": 42,
  "negative": -7,
  "decimal": 1.5,
  "exponent": 1e3,
  "big": 123456789012345678901234567890,
  "boolean_true": true,
  "boolean_false": false,
  "null_value": null
}$json$::json),
(3, $json${
  "string": 7,
  "nested_null": null,
  "boolean_true": "not-a-boolean"
}$json$::json),
(4, '{"dup": 1, "dup": 2}'::json);
"#;

/// The read path: rebuild the legacy object from the typed rows. A record
/// with no metadata rows reads as `{}`, exactly like the legacy default.
const REBUILT: &str = r#"
COALESCE(
    jsonb_object_agg(
        m.metadata_key,
        CASE m.value_type
            WHEN 'string' THEN to_jsonb(m.value_text)
            WHEN 'number' THEN to_jsonb(m.value_number)
            WHEN 'boolean' THEN to_jsonb(m.value_boolean)
            ELSE 'null'::jsonb
        END
    ),
    '{}'::jsonb
)
"#;

#[tokio::test]
async fn backfills_typed_entries_and_repeats_without_duplicating() {
    let db = Scratch::create().await;
    let client = db.client().await;
    client
        .batch_execute(MINIMAL_DELIVERY_RECORDS)
        .await
        .unwrap();
    client.batch_execute(SEED).await.unwrap();
    let sql = migration_sql();
    client.batch_execute(&sql).await.unwrap();

    // Re-run only the copy statement: the DDL is already applied, and the
    // backfill must stay an idempotent INSERT ... ON CONFLICT DO NOTHING.
    let (_, copy) = sql
        .split_once("INSERT INTO public.delivery_record_metadata")
        .expect("migration has the metadata copy");
    let copy = format!("INSERT INTO public.delivery_record_metadata{copy}");
    client.batch_execute(&copy).await.unwrap();

    let counts = client
        .query_one(
            "SELECT count(*), \
                    count(*) FILTER (WHERE value_type = 'string'), \
                    count(*) FILTER (WHERE value_type = 'number'), \
                    count(*) FILTER (WHERE value_type = 'boolean'), \
                    count(*) FILTER (WHERE value_type = 'null') \
             FROM public.delivery_record_metadata",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(counts.get::<_, i64>(0), 15, "copied metadata rows");
    assert_eq!(counts.get::<_, i64>(1), 4, "string values");
    assert_eq!(counts.get::<_, i64>(2), 7, "number values");
    assert_eq!(counts.get::<_, i64>(3), 2, "boolean values");
    assert_eq!(counts.get::<_, i64>(4), 2, "null values");

    // Round trip: the typed read path reproduces the legacy object exactly
    // (jsonb equality is the pinned shape) for every seeded row.
    let mismatches: Vec<i32> = client
        .query(
            &format!(
                "SELECT d.id \
                   FROM public.delivery_records d \
                   JOIN LATERAL ( \
                       SELECT {REBUILT} AS rebuilt \
                         FROM public.delivery_record_metadata m \
                        WHERE m.delivery_record_id = d.id \
                   ) typed ON true \
                  WHERE typed.rebuilt <> d.metadata_json::jsonb \
                  ORDER BY d.id"
            ),
            &[],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| row.get(0))
        .collect();
    assert!(
        mismatches.is_empty(),
        "typed read path must reproduce the legacy JSON: {mismatches:?}"
    );

    // Typed columns carry the value, and only the matching column is set.
    let integer = client
        .query_one(
            "SELECT value_type, value_text, value_number::text, value_boolean \
             FROM public.delivery_record_metadata \
             WHERE delivery_record_id = 2 AND metadata_key = 'integer'",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(integer.get::<_, String>(0), "number");
    assert_eq!(integer.get::<_, Option<String>>(1), None);
    assert_eq!(integer.get::<_, Option<String>>(2).as_deref(), Some("42"));
    assert_eq!(integer.get::<_, Option<bool>>(3), None);

    let big = client
        .query_one(
            "SELECT value_number::text \
             FROM public.delivery_record_metadata \
             WHERE delivery_record_id = 2 AND metadata_key = 'big'",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(
        big.get::<_, Option<String>>(0).as_deref(),
        Some("123456789012345678901234567890")
    );

    let empty = client
        .query_one(
            "SELECT value_type, value_text \
             FROM public.delivery_record_metadata \
             WHERE delivery_record_id = 2 AND metadata_key = 'empty_string'",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(empty.get::<_, String>(0), "string");
    assert_eq!(empty.get::<_, Option<String>>(1).as_deref(), Some(""));

    let boolean = client
        .query_one(
            "SELECT value_type, value_boolean \
             FROM public.delivery_record_metadata \
             WHERE delivery_record_id = 2 AND metadata_key = 'boolean_false'",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(boolean.get::<_, String>(0), "boolean");
    assert_eq!(boolean.get::<_, Option<bool>>(1), Some(false));

    let null = client
        .query_one(
            "SELECT value_type, value_text, value_number::text, value_boolean \
             FROM public.delivery_record_metadata \
             WHERE delivery_record_id = 2 AND metadata_key = 'null_value'",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(null.get::<_, String>(0), "null");
    assert_eq!(null.get::<_, Option<String>>(1), None);
    assert_eq!(null.get::<_, Option<String>>(2), None);
    assert_eq!(null.get::<_, Option<bool>>(3), None);

    drop(client);
    db.drop_database().await;
}

#[tokio::test]
async fn malformed_metadata_raises_and_leaves_no_tables() {
    let db = Scratch::create().await;
    let client = db.client().await;
    client
        .batch_execute(MINIMAL_DELIVERY_RECORDS)
        .await
        .unwrap();
    client
        .batch_execute(
            r#"
INSERT INTO public.delivery_records (id, metadata_json) VALUES
(1, '{"nested": {"a": 1}}'::json),
(2, '[1, 2]'::json),
(3, '{"items": ["a", "b"]}'::json);
"#,
        )
        .await
        .unwrap();
    client.batch_execute("BEGIN").await.unwrap();
    let error = client
        .batch_execute(&migration_sql())
        .await
        .expect_err("unrepresentable metadata blocks the migration");
    client.batch_execute("ROLLBACK").await.unwrap();
    let message = error_chain_message(&error);
    assert!(
        message.contains("delivery metadata normalization"),
        "{message}"
    );
    assert!(message.contains("3 delivery_records row(s)"), "{message}");
    assert!(message.contains("first delivery id 1"), "{message}");
    let created: bool = client
        .query_one(
            "SELECT to_regclass('public.delivery_record_metadata') IS NOT NULL",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert!(
        !created,
        "a refused migration must not leave partial objects"
    );
    let kept: i64 = client
        .query_one("SELECT count(*) FROM public.delivery_records", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(kept, 3, "refused rows stay in the legacy column");

    drop(client);
    db.drop_database().await;
}
