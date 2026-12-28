#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Projection trigger proof for release provenance (#7645).
//!
//! The production release writer inserts into `releases` directly and sets
//! only `provenance_json`. The projection trigger must keep the typed tables
//! in step for that writer. These tests apply the normalization migration and
//! the trigger migration to a scratch database named by
//! `MIGRATE_TEST_DATABASE_URL`, then write `releases` with raw SQL, as the
//! publisher does.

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

/// A migration's SQL, located by slug so a renumbering stays valid.
fn migration_sql(slug: &str) -> String {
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
            "migrate_test_provenance_trigger_{}_{}",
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

const FULL: &str = r#"{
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
  "raw_source": null,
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
}"#;

/// Everything stored for one release in the typed tables, without the id.
const TYPED_SNAPSHOT: &str = "SELECT jsonb_build_object(\
     'provenance', (SELECT to_jsonb(p) - 'release_id' FROM release_provenance p WHERE p.release_id = $1), \
     'inspected', (SELECT jsonb_agg(to_jsonb(c) - 'release_id' ORDER BY c.position) FROM release_inspected_issue_numbers c WHERE c.release_id = $1), \
     'fences', (SELECT jsonb_agg(to_jsonb(c) - 'release_id' ORDER BY c.position) FROM release_scope_fences c WHERE c.release_id = $1), \
     'contradicting', (SELECT jsonb_agg(to_jsonb(c) - 'release_id' ORDER BY c.position) FROM release_contradicting_evidence c WHERE c.release_id = $1), \
     'linked', (SELECT jsonb_agg(to_jsonb(c) - 'release_id' ORDER BY c.relation, c.position) FROM release_linked_issues c WHERE c.release_id = $1), \
     'files', (SELECT jsonb_agg(to_jsonb(c) - 'release_id' ORDER BY c.position) FROM release_changed_files c WHERE c.release_id = $1), \
     'terms', (SELECT jsonb_agg(to_jsonb(c) - 'release_id' ORDER BY c.position) FROM release_internal_terms c WHERE c.release_id = $1))::text";

async fn snapshot(client: &Client, release_id: i32) -> serde_json::Value {
    let text: String = client
        .query_one(TYPED_SNAPSHOT, &[&release_id])
        .await
        .unwrap()
        .get(0);
    serde_json::from_str(&text).unwrap()
}

async fn migrated() -> (Scratch, Client) {
    let db = Scratch::create().await;
    let client = db.client().await;
    client.batch_execute(MINIMAL_RELEASES).await.unwrap();
    client
        .batch_execute(&format!(
            "INSERT INTO public.releases (id, provenance_json) VALUES (1, $json${FULL}$json$::json)"
        ))
        .await
        .unwrap();
    client
        .batch_execute(&migration_sql("release_provenance_normalization"))
        .await
        .unwrap();
    client
        .batch_execute(&migration_sql("release_provenance_projection_trigger"))
        .await
        .unwrap();
    (db, client)
}

#[tokio::test]
async fn a_raw_insert_projects_the_same_rows_as_the_backfill() {
    let (db, client) = migrated().await;
    // Release 1 came from the backfill. Release 2 is inserted the way the
    // direct-Neon publisher inserts: JSON only, no typed writes.
    client
        .batch_execute(&format!(
            "INSERT INTO public.releases (id, provenance_json) VALUES (2, $json${FULL}$json$::json)"
        ))
        .await
        .unwrap();

    let backfilled = snapshot(&client, 1).await;
    let projected = snapshot(&client, 2).await;
    assert_eq!(projected, backfilled);
    let present = projected["provenance"]["present_keys"].as_array().unwrap();
    assert_eq!(present.len(), 24, "every legacy key is present");
    assert_eq!(
        projected["provenance"]["null_keys"],
        serde_json::json!(["raw_source"])
    );
    assert_eq!(projected["linked"].as_array().unwrap().len(), 3);

    drop(client);
    db.drop_database().await;
}

#[tokio::test]
async fn an_update_replaces_the_typed_rows_and_an_equal_update_keeps_them() {
    let (db, client) = migrated().await;
    client
        .batch_execute(
            r#"UPDATE public.releases SET provenance_json =
                 '{"classification": "internal", "scope_fences": [], "closes": [9]}'::json
               WHERE id = 1"#,
        )
        .await
        .unwrap();
    let shrunk = snapshot(&client, 1).await;
    assert_eq!(shrunk["provenance"]["classification"], "internal");
    assert_eq!(shrunk["provenance"]["reason"], serde_json::Value::Null);
    assert_eq!(
        shrunk["fences"],
        serde_json::Value::Null,
        "no old fence remains"
    );
    assert_eq!(shrunk["inspected"], serde_json::Value::Null);
    assert_eq!(
        shrunk["linked"],
        serde_json::json!([{"relation": "closes", "position": 0, "github_issue_number": 9}])
    );

    // An update that leaves the JSON equal must not rewrite the typed rows.
    client
        .batch_execute(
            "UPDATE release_provenance SET reason = 'marker' WHERE release_id = 1; \
             UPDATE public.releases SET provenance_json = provenance_json WHERE id = 1",
        )
        .await
        .unwrap();
    assert_eq!(snapshot(&client, 1).await["provenance"]["reason"], "marker");

    drop(client);
    db.drop_database().await;
}

#[tokio::test]
async fn a_malformed_object_is_published_and_clears_the_typed_projection() {
    let (db, client) = migrated().await;
    client
        .batch_execute(
            r#"UPDATE public.releases SET provenance_json = '{"classification": "reader"}'::json WHERE id = 1;
               INSERT INTO public.releases (id, provenance_json) VALUES (3, '{"scope_fences": "x"}'::json)"#,
        )
        .await
        .unwrap();
    assert_eq!(
        snapshot(&client, 1).await,
        serde_json::json!({
            "provenance": null,
            "inspected": null,
            "fences": null,
            "contradicting": null,
            "linked": null,
            "files": null,
            "terms": null,
        }),
        "a malformed update clears the stale typed projection"
    );
    let projected: i64 = client
        .query_one(
            "SELECT count(*) FROM release_provenance WHERE release_id = 3",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(projected, 0);
    let stored: i64 = client
        .query_one("SELECT count(*) FROM public.releases WHERE id = 3", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(stored, 1, "the outside writer's insert still commits");

    drop(client);
    db.drop_database().await;
}
