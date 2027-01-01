//! #8294: index-path guard for the library issue search reader.
//!
//! The guard explains the real issueMatches statement with sequential scans
//! off on the shared 1,000-series library shape, so a missing index on any
//! table the viewer-owned read touches fails the test.

use super::sql::SEARCH_SQL;
use crate::{
    db,
    test_support::{self, index_path::assert_index_path},
};

/// Series (threads) in the 1,000-series fixture.
const SERIES: i32 = 1_000;
/// Issues in every series, matching the READ_ONCE_PLAN library.
const ISSUES_PER_SERIES: i32 = 10;

/// Reader tables the search statement reads.
const GUARDED: &[&str] = &[
    "threads",
    "issues",
    "issue_external_identity_mappings",
    "external_identities",
    "catalog_issues",
    "comicvine_issues",
    "comicvine_volumes",
    "facts",
    "entities",
    "entity_source_ids",
];

#[tokio::test]
async fn issue_matches_browse_reads_an_index_path_on_the_thousand_series_library() {
    let state = test_support::test_state(1).await.expect("local test database");
    let _guard = test_support::reset_for_test(&state).await;
    let mut conn = db::checkout(&state).await.expect("guard connection");
    seed_library(&conn).await;
    let reader = 1i32;
    let pattern: Option<String> = None;
    let normalized_query: Option<String> = None;
    let scope = "library".to_owned();
    let tags: Vec<i32> = Vec::new();
    let kinds: Vec<String> = Vec::new();
    let values: Vec<String> = Vec::new();
    let after_id = 0i64;
    let fetch_limit = 26i64;
    assert_index_path(
        &mut conn,
        &SEARCH_SQL,
        &[
            &reader,
            &pattern,
            &normalized_query,
            &scope,
            &tags,
            &kinds,
            &values,
            &after_id,
            &fetch_limit,
        ],
        GUARDED,
    )
    .await
    .expect("issueMatches browse index path");
}

#[tokio::test]
async fn issue_matches_queue_scope_reads_an_index_path_on_the_thousand_series_library() {
    let state = test_support::test_state(1).await.expect("local test database");
    let _guard = test_support::reset_for_test(&state).await;
    let mut conn = db::checkout(&state).await.expect("guard connection");
    seed_library(&conn).await;
    let reader = 1i32;
    let pattern: Option<String> = None;
    let normalized_query: Option<String> = None;
    let scope = "queue".to_owned();
    let tags: Vec<i32> = Vec::new();
    let kinds: Vec<String> = Vec::new();
    let values: Vec<String> = Vec::new();
    let after_id = 0i64;
    let fetch_limit = 26i64;
    assert_index_path(
        &mut conn,
        &SEARCH_SQL,
        &[
            &reader,
            &pattern,
            &normalized_query,
            &scope,
            &tags,
            &kinds,
            &values,
            &after_id,
            &fetch_limit,
        ],
        &["threads", "issues", "issue_external_identity_mappings", "external_identities", "comicvine_issues"],
    )
    .await
    .expect("issueMatches queue browse index path");
}

/// Seed the 1,000-series shape with confirmed ComicVine identities, typed
/// issue/volume rows and a few credit entities, so every guarded relation
/// contributes real rows on the browse path.
async fn seed_library(conn: &tokio_postgres::Client) {
    conn.batch_execute(&format!(
        r#"
        INSERT INTO users (id, username, created_at)
        VALUES (1, 'search-reader', NOW());
        INSERT INTO threads
            (id, user_id, title, issues_remaining, queue_position, status, created_at)
        SELECT n, 1, 'Series ' || n, 5, n, 'active', NOW()
        FROM generate_series(1, {SERIES}) n;
        INSERT INTO issues
            (id, thread_id, issue_number, status, created_at, "position")
        SELECT n * {ISSUES_PER_SERIES} + p, n, p::text,
               CASE WHEN p <= 5 THEN 'read' ELSE 'unread' END, NOW(), p
        FROM generate_series(1, {SERIES}) n,
             generate_series(0, {last}) p;
        INSERT INTO external_identities
            (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
        SELECT 200000 + i.id, 'comicvine', 'issue', 'cv-' || i.id, '{{}}'::json, NOW(), NOW()
        FROM issues i;
        INSERT INTO external_identities
            (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
        SELECT 900000 + v, 'comicvine', 'series', 'cv-vol-' || v, '{{}}'::json, NOW(), NOW()
        FROM generate_series(0, 99) v;
        INSERT INTO comicvine_volumes
            (external_identity_id, comicvine_id, name, publisher_name)
        SELECT 900000 + v, 900000 + v, 'Volume ' || v, 'Marvel'
        FROM generate_series(0, 99) v;
        INSERT INTO comicvine_issues
            (external_identity_id, comicvine_id, issue_number, cover_image_url, cover_date,
             volume_comicvine_id, refreshed_at)
        SELECT ei.id, ei.id, '1',
               'https://comicvine.gamespot.com/a/uploads/scale_small/' || ei.id || '.jpg',
               DATE '2020-01-01', 900000 + (ei.id % 100), NOW()
        FROM external_identities ei
        WHERE ei.entity_type = 'issue';
        INSERT INTO issue_external_identity_mappings
            (issue_id, external_identity_id, status, confidence, created_at, updated_at)
        SELECT i.id, ei.id, 'confirmed', 0.9, NOW(), NOW()
        FROM issues i
        JOIN external_identities ei ON ei.id = 200000 + i.id;
        INSERT INTO comicvine_entities (kind, comicvine_id, name)
        VALUES
            ('person', 1, 'Creator One'),
            ('character', 2, 'Character One');
        INSERT INTO comicvine_issue_entities
            (issue_external_identity_id, kind, comicvine_id, role, ordinal)
        SELECT ei.id, 'person', 1, 'writer', 1
        FROM external_identities ei
        WHERE ei.entity_type = 'issue' AND ei.id % 10 = 0;
        INSERT INTO comicvine_issue_entities
            (issue_external_identity_id, kind, comicvine_id, role, ordinal)
        SELECT ei.id, 'character', 2, NULL, 2
        FROM external_identities ei
        WHERE ei.entity_type = 'issue' AND ei.id % 10 = 0;
        "#,
        last = ISSUES_PER_SERIES - 1,
    ))
    .await
    .expect("seed the 1,000-series library");
}
