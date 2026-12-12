#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #6630 regression: a saved entry the adoption engine resolves but does not
//! adopt (collection-excluded, `adoption_decision: 'excluded'` with a resolved
//! id) is presented as a checked saved row in the review and sent in
//! `request.issue_ids`, so the transactional commit must keep it instead of
//! silently dropping it from the owned Reading List.

#[path = "reading_list_replacement/support.rs"]
mod support;

use axum::http::StatusCode;
use serde_json::json;
use support::*;

// Markers for scripts/check_native_route_db_tests.mjs (it scans this test crate
// for DB-harness usage and route literals; the actual harness lives in support).
#[allow(dead_code)]
const _DB_ROUTE_GUARD: &str = "test_support::database_url test_support::reset_for_test";

#[tokio::test]
async fn requested_collection_excluded_saved_entry_survives_commit() {
    let fixture = setup().await;
    let conn = fixture.state.pool.get().await.unwrap();
    conn.execute(
        "INSERT INTO collection_exclusions (id, user_id, issue_id, created_at)
         SELECT 4026500, user_id, $1, NOW() FROM custom_cbl_lists WHERE id = $2",
        &[&ISSUE_B, &TARGET_LIST_ID],
    )
    .await
    .unwrap();
    drop(conn);

    // The preview keeps the checked saved row in the after projection while
    // still reporting only true manual extras as omitted.
    let (status, body) = post(
        &fixture,
        &format!("/api/v2/reading-lists/{TARGET_LIST_ID}/replacements:preview"),
        preview_body(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{status} {body}");
    assert_eq!(
        body["omitted_manual_issue_ids"],
        json!([ISSUE_MANUAL]),
        "{body}"
    );
    let after_ids: Vec<i64> = body["after"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["issue_id"].as_i64().unwrap())
        .collect();
    assert!(
        after_ids.contains(&(ISSUE_B as i64)),
        "the saved collection-excluded row must stay in the reviewed after state: {body}"
    );

    let token = updated_at(&fixture.state, TARGET_LIST_ID).await;
    let (status, body) = post(
        &fixture,
        &format!("/api/v2/reading-lists/{TARGET_LIST_ID}/replacements"),
        json!({
            "source_list_id": SOURCE_LIST_ID,
            "content_hash": HASH,
            "revision_sha": REVISION,
            "expected_updated_at": token,
            "issue_ids": [ISSUE_A, ISSUE_B, ISSUE_MANUAL],
            "idempotency_key": "excluded-saved-entry-kept",
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{status} {body}");
    assert_eq!(
        body["applied_issue_ids"],
        json!([ISSUE_A, ISSUE_MANUAL, ISSUE_B]),
        "the requested saved entry must be applied, not dropped: {body}"
    );
    assert_eq!(
        body["preserved_manual_issue_ids"],
        json!([ISSUE_MANUAL]),
        "{body}"
    );
    assert_eq!(
        list_ids(&fixture.state, TARGET_LIST_ID).await,
        vec![ISSUE_A, ISSUE_MANUAL, ISSUE_B],
        "a requested saved entry the source excluded must survive the commit"
    );
    assert_eq!(
        list_ids(&fixture.state, OTHER_LIST_ID).await,
        vec![ISSUE_A],
        "the same-named other list must stay untouched"
    );
}
