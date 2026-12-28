#![allow(clippy::unwrap_used, clippy::expect_used)]
//! DB-backed rehearsal for the typed Reading List abandonment preview
//! (#7652): `reading_abandonment_operations.preview` copies into typed child
//! tables without losing any value, refuses a row it cannot represent, and is
//! re-runnable. The table is empty on production; the fixture carries every
//! key and type variant the writer can emit, including nulls and empty lists.
//!
//! Every assertion compares the document rebuilt from the typed tables with
//! the stored JSON (both as `jsonb` text, so key order and whitespace are
//! canonical and only real structural differences fail).

use comicpile_migrate::connect;
use refinery::{Migration, Runner};
use std::sync::atomic::{AtomicU32, Ordering};
use tokio_postgres::Client;

#[path = "support/local_server.rs"]
mod local_server;
#[path = "support/preview_document.rs"]
mod preview_document;

use preview_document::TYPED_PREVIEW_SQL;

static NEXT: AtomicU32 = AtomicU32::new(0);

/// The migration under test: unique epoch-seconds number, later than every
/// migration it could depend on (it depends only on landed schema).
const MIGRATION: i32 = 1797817952;
const MARKER: &str = "-- reading-abandonment-preview: backfill";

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
            "migrate_test_preview_{}_{}",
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

/// Scratch database migrated through every migration before the one under
/// test, so the fixture seeds the pre-normalization state.
async fn migrated_before_the_preview_tables() -> (Scratch, Client) {
    let all = all_migrations();
    let prior: Vec<Migration> = all
        .iter()
        .filter(|migration| migration.version() < MIGRATION)
        .cloned()
        .collect();
    let db = Scratch::create().await;
    let mut client = db.client().await;
    let mut runner = Runner::new(&prior);
    runner.set_migration_table_name("public.refinery_schema_history");
    runner.run_async(&mut client).await.unwrap();
    // The baseline carries session-level settings (empty search_path, ...),
    // exactly as the production runner resets after applying them.
    client.batch_execute("RESET ALL").await.unwrap();
    (db, client)
}

async fn apply_preview_migration(client: &mut Client) -> Result<(), String> {
    let all = all_migrations();
    // Stop at the migration under test so later tail migrations do not join
    // the run (the JSON column this test reads is dropped by #7662).
    let through: Vec<Migration> = all
        .into_iter()
        .filter(|migration| migration.version() <= MIGRATION)
        .collect();
    let mut runner = Runner::new(&through);
    runner.set_migration_table_name("public.refinery_schema_history");
    runner
        .run_async(client)
        .await
        .map(|_report| ())
        .map_err(|error| format!("{error:?}"))
}

async fn seed_shared_rows(client: &Client) {
    client
        .batch_execute(
            "INSERT INTO users (id, username) VALUES (765200, 'preview-fixture-owner');
             INSERT INTO threads
               (id, user_id, title, issues_remaining, queue_position, status, created_at)
             VALUES (765201, 765200, 'Fixture series one', 0, 1, 'active', NOW()),
                    (765202, 765200, 'Fixture series two', 0, 2, 'active', NOW());
             INSERT INTO issues (id, thread_id, issue_number, position, status, created_at)
             VALUES (765211, 765201, '1', 1, 'unread', NOW()),
                    (765212, 765201, '2', 2, 'unread', NOW()),
                    (765213, 765202, '1', 1, 'unread', NOW()),
                    (765214, 765202, '2', 2, 'unread', NOW());
             INSERT INTO custom_cbl_lists
               (id, user_id, name, mode, created_at, updated_at)
             VALUES (765230, 765200, 'Fixture list', 'strict', NOW(), NOW()),
                    (765231, 765200, 'Shared list', 'loose', NOW(), NOW());
             INSERT INTO custom_cbl_entries
               (id, list_id, issue_id, position, created_at, skipped, gate)
             VALUES (765221, 765230, 765211, 1, NOW(), false, 'none'),
                    (765222, 765230, 765212, 2, NOW(), false, 'none'),
                    (765223, 765230, 765213, 3, NOW(), false, 'none'),
                    (765224, 765231, 765211, 1, NOW(), false, 'none');
             INSERT INTO cbl_sources
               (id, repository, revision_sha, synced_at, created_at, updated_at)
             VALUES (765240, 'fixture-repo', 'fixture-rev', NOW(), NOW(), NOW());
             INSERT INTO cbl_source_lists
               (id, source_id, source_path, name, declared_issue_count,
                content_hash, revision_sha, active, created_at, updated_at)
             VALUES (765241, 765240, '/fixture/list.cbl', 'Fixture source', 0,
                     'fixture-hash', 'fixture-rev', TRUE, NOW(), NOW());
             INSERT INTO global_cbl_definitions
               (id, definition_key, name, mode, authority_user_id,
                authority_custom_cbl_list_id)
             VALUES (765250, 'fixture-def-key', 'Fixture definition', 'loose',
                     765200, 765230);
             INSERT INTO global_cbl_definition_adoptions
               (id, definition_id, user_id, custom_cbl_list_id, adopted_at)
             VALUES (765251, 765250, 765200, 765230, NOW());",
        )
        .await
        .unwrap();
}

async fn insert_operation(
    client: &Client,
    id: i32,
    mode: &str,
    anchor_issue_id: Option<i32>,
    scope_hash: &str,
    preview: &str,
) {
    client
        .execute(
            // `$5::text::json` keeps the wire type text (a bare `$5::json`
            // makes PostgreSQL infer a json parameter and reject the String).
            "INSERT INTO reading_abandonment_operations
                 (id, user_id, list_id, mode, anchor_issue_id, status, scope_hash,
                  preview, created_at)
             VALUES ($1, 765200, 765230, $2, $3, 'committed', $4, $5::text::json, NOW())",
            &[&id, &mode, &anchor_issue_id, &scope_hash, &preview],
        )
        .await
        .unwrap();
}

/// Every key and type variant the writer can emit: whole-list and branch,
/// null and present anchor, null and object discard generation, series with
/// `series` and `issue` scope, protected true/false, empty and non-empty id
/// lists, empty and non-empty commitments, affected lists, reachable issues.
async fn seed_operations(client: &Client) {
    insert_operation(
        client,
        765260,
        "whole_list",
        None,
        "fixture-scope-hash-a",
        r#"{
          "mode": "whole_list",
          "anchor_issue_id": null,
          "scope_hash": "fixture-scope-hash-a",
          "series": [
            {"thread_id": 765201, "series_title": "Fixture series one",
             "scope": "series", "issue_ids": [765211, 765212],
             "excluded_issue_ids": [765211, 765212], "protected_issue_ids": [],
             "off_list_issue_count": 0, "list_entry_ids": [765221, 765222],
             "shared_commitments": [], "protected": false},
            {"thread_id": 765202, "series_title": "Fixture series two",
             "scope": "issue", "issue_ids": [765213],
             "excluded_issue_ids": [], "protected_issue_ids": [765213],
             "off_list_issue_count": 1, "list_entry_ids": [765223],
             "shared_commitments": [
               {"kind": "reading_list", "id": 765231, "name": "Shared list",
                "issue_count": 1}],
             "protected": true}
          ],
          "affected_lists": [
            {"id": 765230, "name": "Fixture list", "is_source": true,
             "shared_issue_count": 0},
            {"id": 765231, "name": "Shared list", "is_source": false,
             "shared_issue_count": 1}
          ],
          "shared_commitments": [
            {"kind": "reading_list", "id": 765231, "name": "Shared list",
             "issue_count": 1}],
          "reachable_issue_ids": [765214],
          "discards_unstarted_adoption": false,
          "discard_generation": null
        }"#,
    )
    .await;
    insert_operation(
        client,
        765261,
        "branch",
        Some(765211),
        "fixture-scope-hash-b",
        r#"{
          "mode": "branch",
          "anchor_issue_id": 765211,
          "scope_hash": "fixture-scope-hash-b",
          "series": [
            {"thread_id": 765202, "series_title": "Fixture series two",
             "scope": "issue", "issue_ids": [], "excluded_issue_ids": [],
             "protected_issue_ids": [], "off_list_issue_count": 0,
             "list_entry_ids": [], "shared_commitments": [], "protected": true}
          ],
          "affected_lists": [],
          "shared_commitments": [],
          "reachable_issue_ids": [],
          "discards_unstarted_adoption": false,
          "discard_generation": null
        }"#,
    )
    .await;
    insert_operation(
        client,
        765262,
        "whole_list",
        None,
        "fixture-scope-hash-c",
        r#"{
          "mode": "whole_list",
          "anchor_issue_id": null,
          "scope_hash": "fixture-scope-hash-c",
          "series": [],
          "affected_lists": [],
          "shared_commitments": [],
          "reachable_issue_ids": [],
          "discards_unstarted_adoption": true,
          "discard_generation": {
            "source_list_id": 765241,
            "list_id": 765230,
            "adoption_id": 765251
          }
        }"#,
    )
    .await;
}

async fn document_pair(client: &Client, operation_id: i32) -> (String, String) {
    let stored: String = client
        .query_one(
            "SELECT preview::jsonb::text FROM reading_abandonment_operations WHERE id = $1",
            &[&operation_id],
        )
        .await
        .unwrap()
        .get(0);
    let rebuilt: String = client
        .query_one(
            &format!("SELECT ({TYPED_PREVIEW_SQL})::text"),
            &[&operation_id],
        )
        .await
        .unwrap()
        .get(0);
    (stored, rebuilt)
}

async fn counts(client: &Client) -> Vec<i64> {
    let tables = [
        "reading_abandonment_previews",
        "reading_abandonment_preview_series",
        "reading_abandonment_preview_series_issues",
        "reading_abandonment_preview_series_entries",
        "reading_abandonment_preview_series_commitments",
        "reading_abandonment_preview_commitments",
        "reading_abandonment_preview_affected_lists",
        "reading_abandonment_preview_reachable_issues",
    ];
    let mut counts = Vec::new();
    for table in tables {
        counts.push(
            client
                .query_one(&format!("SELECT count(*) FROM public.{table}"), &[])
                .await
                .unwrap()
                .get(0),
        );
    }
    counts
}

#[tokio::test]
async fn backfill_copies_every_key_variant_exactly_and_reruns_without_changes() {
    let (db, mut client) = migrated_before_the_preview_tables().await;
    seed_shared_rows(&client).await;
    seed_operations(&client).await;

    apply_preview_migration(&mut client).await.unwrap();

    assert_eq!(
        counts(&client).await,
        vec![3, 3, 6, 3, 1, 1, 2, 1],
        "one header per operation; series, ordered id lists, commitments, \
         affected lists and reachable issues copied"
    );
    for operation_id in [765260, 765261, 765262] {
        let (stored, rebuilt) = document_pair(&client, operation_id).await;
        assert_eq!(
            rebuilt, stored,
            "typed rows must reproduce operation {operation_id}'s JSON exactly"
        );
    }
    let discard_row = client
        .query_one(
            "SELECT discards_unstarted_adoption, discard_source_list_id,
                    discard_list_id, discard_adoption_id
             FROM reading_abandonment_previews WHERE operation_id = 765262",
            &[],
        )
        .await
        .unwrap();
    let discard = (
        discard_row.get::<_, bool>(0),
        discard_row.get::<_, Option<i32>>(1),
        discard_row.get::<_, Option<i32>>(2),
        discard_row.get::<_, Option<i32>>(3),
    );
    assert_eq!(discard, (true, Some(765241), Some(765230), Some(765251)));

    // Re-running the copy section verbatim is a no-op.
    let migration =
        std::fs::read_dir(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("migrations"))
            .unwrap()
            .filter_map(|entry| entry.ok().map(|entry| entry.path()))
            .find(|path| {
                path.file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.ends_with("__reading_abandonment_preview_tables.sql"))
            })
            .expect("the preview migration exists");
    let sql = std::fs::read_to_string(migration).unwrap();
    let backfill = &sql[sql.find(MARKER).expect("backfill marker")..];
    let before = counts(&client).await;
    client.batch_execute(backfill).await.unwrap();
    assert_eq!(
        counts(&client).await,
        before,
        "a rerun copies nothing twice"
    );
    for operation_id in [765260, 765261, 765262] {
        let (stored, rebuilt) = document_pair(&client, operation_id).await;
        assert_eq!(rebuilt, stored);
    }

    drop(client);
    db.drop_database().await;
}

async fn refused_for(preview: &str, expected_message: &str) {
    let (db, mut client) = migrated_before_the_preview_tables().await;
    seed_shared_rows(&client).await;
    insert_operation(
        &client,
        765263,
        "whole_list",
        None,
        "fixture-scope-hash-d",
        preview,
    )
    .await;

    let message = apply_preview_migration(&mut client).await.unwrap_err();
    assert!(message.contains(expected_message), "{message}");
    // Nothing was copied. A transactional runner also rolls the new tables
    // back, so only assert emptiness when they exist.
    let table_exists: bool = client
        .query_one(
            "SELECT to_regclass('public.reading_abandonment_previews') IS NOT NULL",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    if table_exists {
        assert_eq!(
            client
                .query_one("SELECT count(*) FROM reading_abandonment_previews", &[])
                .await
                .unwrap()
                .get::<_, i64>(0),
            0
        );
    }

    drop(client);
    db.drop_database().await;
}

#[tokio::test]
async fn a_non_object_preview_is_counted_and_refused() {
    refused_for("null", "reading_abandonment_preview normalization refused").await;
}

#[tokio::test]
async fn a_preview_outside_the_pinned_shape_is_counted_and_refused() {
    // issue_ids is a scalar instead of an array: the row cannot be copied.
    refused_for(
        r#"{
          "mode": "whole_list", "anchor_issue_id": null,
          "scope_hash": "fixture-scope-hash-d",
          "series": [
            {"thread_id": 765201, "series_title": "Fixture series one",
             "scope": "series", "issue_ids": 765211,
             "excluded_issue_ids": [], "protected_issue_ids": [],
             "off_list_issue_count": 0, "list_entry_ids": [],
             "shared_commitments": [], "protected": false}
          ],
          "affected_lists": [], "shared_commitments": [],
          "reachable_issue_ids": [], "discards_unstarted_adoption": false,
          "discard_generation": null
        }"#,
        "reading_abandonment_preview normalization refused",
    )
    .await;
}
