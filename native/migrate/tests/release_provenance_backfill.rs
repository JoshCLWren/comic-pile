#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Backfill proof for the release provenance normalization (#7645).
//!
//! The migration is additive: it creates the typed tables, copies the legacy
//! `releases.provenance_json` object into them, and refuses to silently lose a
//! row it cannot represent. These tests run the real migration SQL against a
//! scratch database named by `MIGRATE_TEST_DATABASE_URL`, using the minimal
//! `releases` columns the migration reads (id and provenance_json); the full
//! schema application is covered by the migration runner and schema parity
//! suites.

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
    migration_by_slug("release_provenance_normalization")
}

fn migration_by_slug(slug: &str) -> String {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("migrations");
    for entry in std::fs::read_dir(&directory).expect("migrations directory") {
        let path = entry.expect("migration entry").path();
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if name.contains(slug) {
            return std::fs::read_to_string(&path).expect("migration SQL");
        }
    }
    panic!("migration {slug} is missing");
}

struct Scratch {
    name: String,
    url: String,
}

impl Scratch {
    async fn create() -> Scratch {
        let name = format!(
            "migrate_test_provenance_{}_{}",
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

const MINIMAL_RELEASES: &str = "CREATE TABLE public.releases (\
     id integer PRIMARY KEY, provenance_json json NOT NULL);";

const SEED: &str = r#"
INSERT INTO public.releases (id, provenance_json) VALUES
(1, $json${
  "classification": "public",
  "classification_reason": "Release notes are stored in typed tables.",
  "reason": "normalization",
  "reader_reachable": true,
  "reader_reachable_path": "/whats-new",
  "user_visible_evidence": "The release API still serves the same payload.",
  "readers_benefit": "Release provenance survives normalization exactly.",
  "source": "github",
  "source_path": "native/roll-service/src/releases.rs",
  "source_date": "2026-12-20",
  "source_checksum": "abc123",
  "source_order": 7,
  "importer_version": "release-writer/2",
  "raw_source": "merged PR #7645",
  "source_pr_number": 7645,
  "source_merge_sha": "722091dc9de12c05f3e9d63c654a2f2572040c81",
  "linked_issue": 7645,
  "inspected_issue_numbers": [7645, 7590],
  "scope_fences": ["database"],
  "contradicting_evidence": ["the reader path is unchanged"],
  "linked_issues": [7590, 7592],
  "closes": [7645],
  "changed_files": ["native/migrate/migrations/release.sql", "native/roll-service/src/releases.rs"],
  "internal_engineering_terms": ["provenance"]
}$json$::json),
(2, $json${
  "classification": "internal",
  "reason": "Internal bookkeeping.",
  "reader_reachable": false,
  "user_visible_evidence": "",
  "inspected_issue_numbers": [],
  "scope_fences": [],
  "contradicting_evidence": []
}$json$::json),
(3, '{}'::json);
"#;

#[tokio::test]
async fn backfills_every_known_key_and_repeats_without_duplicating() {
    let db = Scratch::create().await;
    let client = db.client().await;
    client.batch_execute(MINIMAL_RELEASES).await.unwrap();
    client.batch_execute(SEED).await.unwrap();
    let sql = migration_sql();
    client.batch_execute(&sql).await.unwrap();

    // Re-run only the copy statements: the DDL is already applied, and the
    // backfill must stay an idempotent INSERT ... ON CONFLICT DO NOTHING.
    let (_, copy) = sql
        .split_once("INSERT INTO public.release_provenance")
        .expect("migration has the provenance copy");
    let copy = format!("INSERT INTO public.release_provenance{copy}");
    client.batch_execute(&copy).await.unwrap();

    let row = client
        .query_one(
            "SELECT classification, reader_reachable, source_date::text, source_order, \
                    provenance_source_pr_number, present_keys, null_keys \
             FROM release_provenance WHERE release_id = 1",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(row.get::<_, Option<String>>(0).as_deref(), Some("public"));
    assert_eq!(row.get::<_, Option<bool>>(1), Some(true));
    assert_eq!(
        row.get::<_, Option<String>>(2).as_deref(),
        Some("2026-12-20")
    );
    assert_eq!(row.get::<_, Option<i64>>(3), Some(7));
    assert_eq!(row.get::<_, Option<i64>>(4), Some(7645));
    let present: Vec<String> = row.get(5);
    assert_eq!(
        present.len(),
        24,
        "every legacy key is present: {present:?}"
    );
    let nulls: Vec<String> = row.get(6);
    assert!(nulls.is_empty());

    let empty = client
        .query_one(
            "SELECT present_keys, classification FROM release_provenance WHERE release_id = 3",
            &[],
        )
        .await
        .unwrap();
    assert!(empty.get::<_, Vec<String>>(0).is_empty());
    assert_eq!(empty.get::<_, Option<String>>(1), None);

    let counts = client
        .query_one(
            "SELECT \
                 (SELECT count(*) FROM release_provenance) AS provenance, \
                 (SELECT count(*) FROM release_inspected_issue_numbers WHERE release_id = 1) AS inspected, \
                 (SELECT count(*) FROM release_scope_fences WHERE release_id = 1) AS fences, \
                 (SELECT count(*) FROM release_contradicting_evidence WHERE release_id = 1) AS contradicting, \
                 (SELECT count(*) FROM release_linked_issues WHERE release_id = 1 AND relation = 'linked') AS linked, \
                 (SELECT count(*) FROM release_linked_issues WHERE release_id = 1 AND relation = 'closes') AS closes, \
                 (SELECT count(*) FROM release_changed_files WHERE release_id = 1) AS files, \
                 (SELECT count(*) FROM release_internal_terms WHERE release_id = 1) AS terms",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(counts.get::<_, i64>("provenance"), 3);
    assert_eq!(counts.get::<_, i64>("inspected"), 2);
    assert_eq!(counts.get::<_, i64>("fences"), 1);
    assert_eq!(counts.get::<_, i64>("contradicting"), 1);
    assert_eq!(counts.get::<_, i64>("linked"), 2);
    assert_eq!(counts.get::<_, i64>("closes"), 1);
    assert_eq!(counts.get::<_, i64>("files"), 2);
    assert_eq!(counts.get::<_, i64>("terms"), 1);

    drop(client);
    db.drop_database().await;
}

#[tokio::test]
async fn malformed_provenance_raises_and_leaves_no_tables() {
    let db = Scratch::create().await;
    let client = db.client().await;
    client.batch_execute(MINIMAL_RELEASES).await.unwrap();
    client
        .batch_execute(
            r#"
INSERT INTO public.releases (id, provenance_json) VALUES
(1, '{"classification": "reader"}'::json),
(2, '{"scope_fences": "not-an-array"}'::json);
"#,
        )
        .await
        .unwrap();
    client.batch_execute("BEGIN").await.unwrap();
    let error = client
        .batch_execute(&migration_sql())
        .await
        .expect_err("malformed provenance blocks the migration");
    client.batch_execute("ROLLBACK").await.unwrap();
    let message = error
        .as_db_error()
        .expect("migration refusal is a PostgreSQL error")
        .message();
    assert!(
        message.contains("release provenance normalization"),
        "{message}"
    );
    assert!(message.contains("2 release row(s)"), "{message}");
    assert!(message.contains("first release id 1"), "{message}");
    let created: bool = client
        .query_one(
            "SELECT to_regclass('public.release_provenance') IS NOT NULL",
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

/// A JSON null is a valid value for every array key (the guard accepts it, and
/// the trigger and the Rust writer keep it in `null_keys`). The backfill must
/// copy such a release without asking `jsonb_array_elements` to expand it.
const NULL_ARRAYS_SEED: &str = r#"
INSERT INTO public.releases (id, provenance_json) VALUES
(4, $json${
  "classification": "public",
  "inspected_issue_numbers": null,
  "scope_fences": null,
  "contradicting_evidence": null,
  "linked_issues": null,
  "closes": null,
  "changed_files": null,
  "internal_engineering_terms": null
}$json$::json),
(5, $json${
  "scope_fences": ["kept"],
  "closes": null
}$json$::json);
"#;

#[tokio::test]
async fn backfills_null_arrays_without_expanding_them() {
    let db = Scratch::create().await;
    let client = db.client().await;
    client.batch_execute(MINIMAL_RELEASES).await.unwrap();
    client.batch_execute(NULL_ARRAYS_SEED).await.unwrap();
    client.batch_execute(&migration_sql()).await.unwrap();

    let row = client
        .query_one(
            "SELECT null_keys FROM release_provenance WHERE release_id = 4",
            &[],
        )
        .await
        .unwrap();
    let mut nulls: Vec<String> = row.get(0);
    nulls.sort();
    assert_eq!(
        nulls,
        [
            "changed_files",
            "closes",
            "contradicting_evidence",
            "inspected_issue_numbers",
            "internal_engineering_terms",
            "linked_issues",
            "scope_fences",
        ]
    );

    let counts = client
        .query_one(
            "SELECT \
                 (SELECT count(*) FROM release_inspected_issue_numbers) \
               + (SELECT count(*) FROM release_contradicting_evidence) \
               + (SELECT count(*) FROM release_linked_issues) \
               + (SELECT count(*) FROM release_changed_files) \
               + (SELECT count(*) FROM release_internal_terms) AS other_children, \
                 (SELECT count(*) FROM release_scope_fences WHERE release_id = 4) AS null_fences, \
                 (SELECT count(*) FROM release_scope_fences WHERE release_id = 5) AS kept_fences",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(counts.get::<_, i64>("other_children"), 0);
    assert_eq!(counts.get::<_, i64>("null_fences"), 0);
    assert_eq!(counts.get::<_, i64>("kept_fences"), 1);

    drop(client);
    db.drop_database().await;
}

#[tokio::test]
async fn malformed_writer_updates_invalidate_and_valid_updates_rebuild_provenance() {
    let db = Scratch::create().await;
    let client = db.client().await;
    client.batch_execute(MINIMAL_RELEASES).await.unwrap();
    client.batch_execute(&migration_sql()).await.unwrap();
    client
        .batch_execute(&migration_by_slug("release_provenance_projection_trigger"))
        .await
        .unwrap();
    client
        .batch_execute(
            r#"INSERT INTO public.releases VALUES
               (8, '{"classification":"public","scope_fences":["old"]}')"#,
        )
        .await
        .unwrap();
    let read_projection = "SELECT p.classification, f.fence \
                           FROM public.releases r \
                           LEFT JOIN public.release_provenance p ON p.release_id = r.id \
                           LEFT JOIN public.release_scope_fences f ON f.release_id = r.id \
                           WHERE r.id = 8";
    let projected = client.query_one(read_projection, &[]).await.unwrap();
    assert_eq!(projected.get::<_, &str>(0), "public");
    assert_eq!(projected.get::<_, &str>(1), "old");

    client
        .batch_execute(r#"UPDATE public.releases SET provenance_json = '[]' WHERE id = 8"#)
        .await
        .unwrap();
    let projected = client.query_one(read_projection, &[]).await.unwrap();
    assert_eq!(projected.get::<_, Option<&str>>(0), None);
    assert_eq!(projected.get::<_, Option<&str>>(1), None);
    let stored = client
        .query_one(
            "SELECT provenance_json::text FROM public.releases WHERE id = 8",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(stored.get::<_, &str>(0), "[]");

    client
        .batch_execute(
            r#"UPDATE public.releases
               SET provenance_json = '{"classification":"internal","scope_fences":["new"]}'
               WHERE id = 8"#,
        )
        .await
        .unwrap();
    let projected = client.query_one(read_projection, &[]).await.unwrap();
    assert_eq!(projected.get::<_, &str>(0), "internal");
    assert_eq!(projected.get::<_, &str>(1), "new");

    drop(client);
    db.drop_database().await;
}
