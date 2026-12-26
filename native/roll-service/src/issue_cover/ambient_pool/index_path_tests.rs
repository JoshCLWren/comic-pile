//! #8099: index-path guard for the ambient cover pool reader.
//!
//! The guard explains the real cover pool statement with sequential scans
//! off on the shared 1,000-series library shape, so a missing index on any
//! table the viewer-owned read touches fails the test.

use super::sql::COVER_POOL_SQL;
use crate::{
    db,
    test_support::{self, index_path::assert_index_path},
};

/// Series (threads) in the 1,000-series fixture.
const SERIES: i32 = 1_000;
/// Issues in every series, matching the READ_ONCE_PLAN library.
const ISSUES_PER_SERIES: i32 = 10;

/// Reader tables the cover pool statement reads.
const GUARDED: &[&str] = &[
    "threads",
    "issues",
    "events",
    "issue_external_identity_mappings",
    "external_identities",
    "comicvine_issues",
];

#[tokio::test]
async fn cover_pool_reads_an_index_path_on_the_thousand_series_library() {
    let state = test_support::test_state(1).await.expect("local test database");
    let _guard = test_support::reset_for_test(&state).await;
    let mut conn = db::checkout(&state).await.expect("guard connection");
    seed_library(&conn).await;
    let reader = 1i32;
    let after_id = 0i64;
    let fetch_limit = 25i64;
    let seed = "0".to_owned();
    assert_index_path(
        &mut conn,
        &COVER_POOL_SQL,
        &[&reader, &after_id, &fetch_limit, &seed],
        GUARDED,
    )
    .await
    .expect("ambient cover pool index path");
}

/// Seed the 1,000-series shape with read issues, rated issues and confirmed
/// ComicVine covers, so every guarded relation contributes real rows.
async fn seed_library(conn: &tokio_postgres::Client) {
    conn.batch_execute(&format!(
        r#"
        INSERT INTO users (id, username, created_at)
        VALUES (1, 'cover-pool-reader', NOW());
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
        FROM issues i
        WHERE i.status = 'read';
        INSERT INTO comicvine_issues
            (external_identity_id, comicvine_id, issue_number, cover_image_url, refreshed_at)
        SELECT ei.id, ei.id, '1',
               'https://comicvine.gamespot.com/a/uploads/scale_small/' || ei.id || '.jpg',
               NOW()
        FROM external_identities ei;
        INSERT INTO issue_external_identity_mappings
            (issue_id, external_identity_id, status, confidence, created_at, updated_at)
        SELECT i.id, ei.id, 'confirmed', 0.9, NOW(), NOW()
        FROM issues i
        JOIN external_identities ei ON ei.id = 200000 + i.id
        WHERE i.status = 'read';
        INSERT INTO events (type, "timestamp", rating, issue_id, user_id)
        SELECT 'rate', NOW(), 4.0, i.id, 1
        FROM issues i
        WHERE i.status = 'unread' AND i."position" = {last};
        "#,
        last = ISSUES_PER_SERIES - 1,
    ))
    .await
    .expect("seed the 1,000-series library");
    let read_issues: i64 = conn
        .query_one("SELECT count(*) FROM issues WHERE status = 'read'", &[])
        .await
        .expect("count read issues")
        .get(0);
    assert_eq!(read_issues, i64::from(SERIES) * 6, "fixture read shape");
}

/// #8099: a bad row estimate made the planner rebuild the viewer-owned list
/// one time for each catalog cover (19.8 s on production). No plan node may
/// run more than one time for each owned issue. Timing is not asserted.
#[tokio::test]
async fn cover_pool_does_not_rebuild_owned_issues_for_each_catalog_cover() {
    let state = test_support::test_state(1).await.expect("local test database");
    let _guard = test_support::reset_for_test(&state).await;
    let conn = db::checkout(&state).await.expect("guard connection");
    seed_library(&conn).await;
    // A cover for each rated issue too, so each owned issue has one. Statistics
    // on the catalog table alone then give the planner the production mistake:
    // it expects one cover and rebuilds the owned list for each one.
    conn.batch_execute(
        r#"
        INSERT INTO external_identities
            (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
        SELECT 200000 + i.id, 'comicvine', 'issue', 'cv-' || i.id, '{}'::json, NOW(), NOW()
        FROM issues i
        WHERE i."position" = 9;
        INSERT INTO comicvine_issues
            (external_identity_id, comicvine_id, issue_number, cover_image_url, refreshed_at)
        SELECT 200000 + i.id, 200000 + i.id, '1',
               'https://comicvine.gamespot.com/a/uploads/scale_small/' || i.id || 'r.jpg',
               NOW()
        FROM issues i
        WHERE i."position" = 9;
        INSERT INTO issue_external_identity_mappings
            (issue_id, external_identity_id, status, confidence, created_at, updated_at)
        SELECT i.id, 200000 + i.id, 'confirmed', 0.9, NOW(), NOW()
        FROM issues i
        WHERE i."position" = 9;
        ANALYZE comicvine_issues;
        "#,
    )
    .await
    .expect("seed covers for rated issues");
    let owned: i64 = conn
        .query_one(
            "SELECT count(*) FROM issues i WHERE i.status = 'read'
                OR EXISTS (SELECT 1 FROM events e WHERE e.issue_id = i.id)",
            &[],
        )
        .await
        .expect("count owned issues")
        .get(0);
    let reader = 1i32;
    let after_id = 0i64;
    let fetch_limit = 25i64;
    let seed = "0".to_owned();
    let plan: serde_json::Value = conn
        .query_one(
            &format!("EXPLAIN (ANALYZE, FORMAT JSON) {}", *COVER_POOL_SQL),
            &[&reader, &after_id, &fetch_limit, &seed],
        )
        .await
        .expect("explain the cover pool")
        .get(0);
    let loops = most_loops(&plan[0]["Plan"]);
    assert!(
        loops <= owned,
        "a plan node ran {loops} times for {owned} owned issues: {plan:#}"
    );
}

/// The largest `Actual Loops` value in one `EXPLAIN ANALYZE` plan tree.
fn most_loops(node: &serde_json::Value) -> i64 {
    let own = node["Actual Loops"].as_f64().expect("actual loops") as i64;
    node["Plans"]
        .as_array()
        .into_iter()
        .flatten()
        .map(most_loops)
        .fold(own, i64::max)
}
