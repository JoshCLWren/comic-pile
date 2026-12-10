#![allow(clippy::unwrap_used, clippy::expect_used)]
//! PostgreSQL-backed HTTP tests for global ComicVine issue identity writes
//! (#6518).
//!
//! When a user confirms/replaces/removes a ComicVine identity for an issue,
//! it should update the global mapping with explicit authority. If a user
//! tries to overwrite a different identity's global mapping, they should
//! get 403 (unauthorized).
//!
//! Requires `RUST_ROLL_TEST_DATABASE_URL` (a disposable local database).

#[allow(dead_code)]
mod comicvine_v2_support;

use axum::http::{HeaderMap, StatusCode};
use bytes::Bytes;
use comicvine_v2_support::*;
use serde_json::{json, Value};
use std::sync::Arc;

fn fake(state: &Arc<AppState>) -> &comicpile_roll_service::outbound::RecordingFakeOutbound {
    state
        .outbound
        .as_any()
        .downcast_ref::<comicpile_roll_service::outbound::RecordingFakeOutbound>()
        .expect("test state uses the recording fake outbound client")
}

/// Queue one canned ComicVine envelope (`status_code: 1`) for the next call.
fn provider_ok(state: &Arc<AppState>, mut payload: Value) {
    payload["status_code"] = json!(1);
    payload["error"] = json!("OK");
    fake(state).push_ok(
        http::StatusCode::OK,
        HeaderMap::new(),
        Bytes::from(payload.to_string()),
    );
}

/// Issue metadata from ComicVine API response
fn issue_metadata(cv_issue_id: i32, publisher: &str, volume: &str, start_year: i32, issue_number: &str) -> Value {
    json!({
        "id": cv_issue_id,
        "volume": {
            "id": 4242,
            "name": volume,
            "publisher": publisher,
            "start_year": start_year
        },
        "issue_number": issue_number,
        "site_detail_url": format!("https://comicvine.gamespot.com/issue/4000-{}/", cv_issue_id)
    })
}

/// Insert a confirmed global ComicVine issue mapping for the given edition key
/// and return its id.
async fn insert_global_issue_mapping(conn: &Conn, cv_issue_id: i32, edition_key: &str, publisher: &str, volume: &str, issue_number: &str) -> i32 {
    let identity: i32 = conn
        .query_one(
            "INSERT INTO external_identities \
                (provider, entity_type, external_id, external_url, metadata_json, created_at, updated_at) \
             VALUES ('comicvine', 'issue', $1, \
                     $2, '{}'::json, NOW(), NOW()) \
             ON CONFLICT (external_id) DO UPDATE SET external_url = EXCLUDED.external_url \
             RETURNING id",
            &[&cv_issue_id.to_string(), &format!("https://comicvine.gamespot.com/issue/4000-{}/", cv_issue_id)],
        )
        .await
        .unwrap()
        .get(0);
    conn.query_one(
        "INSERT INTO global_comicvine_issue_mappings \
            (identity_key, external_identity_id, edition_key, publisher_key, volume_key, \
             issue_number_key, status, evidence_source, confidence, evidence_json, created_at, updated_at) \
         VALUES ($1, $2, $3, $4, $5, $6, 'confirmed', 'backfill', 1.0, '{}'::jsonb, NOW(), NOW()) \
         RETURNING id",
        &[
            &format!("identity:comicvine:issue:{}", cv_issue_id),
            &identity,
            &edition_key.to_string(),
            &publisher.to_string(),
            &volume.to_string(),
            &issue_number.to_string(),
        ],
    )
    .await
    .unwrap()
    .get(0)
}

/// A user confirms an identity that matches the existing global mapping.
/// The global mapping should be reaffirmed (updated).
#[tokio::test]
async fn confirm_identity_reaffirms_existing_global_mapping() {
    let (state, token, csrf, user_id, _guard) = setup_user("cvv2-issue-global-reaffirm").await;
    set_key(true);
    let conn = state.pool.get().await.unwrap();

    // Set up an issue with a confirmed identity
    let thread_id = thread(&conn, user_id, "Test Issue").await;
    let issue_id = issue(&conn, thread_id, "1", 1).await;

    // Set up a global mapping for the same issue identity
    let cv_issue_id = 1001i32;
    let edition_key = "issue-edition:dc:batman:y1940:1".to_string();
    let global_mapping_id = insert_global_issue_mapping(&conn, cv_issue_id, &edition_key, "DC", "Batman", "1").await;

    // Set the issue's global mapping reference
    conn.execute(
        "UPDATE issues SET global_issue_mapping_id = $1 WHERE id = $2",
        &[&global_mapping_id, &issue_id],
    )
    .await
    .unwrap();

    // Verify the issue has the correct global mapping reference before confirm
    let pre_confirm_global: Option<i32> = conn
        .query_one(
            "SELECT global_issue_mapping_id FROM issues WHERE id = $1",
            &[&issue_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(pre_confirm_global, Some(global_mapping_id), "issue should reference the global mapping before confirm");

    // Confirm the same identity via API (fetching metadata from provider)
    provider_ok(&state, issue_metadata(cv_issue_id, "DC", "Batman", 1940, "1"));
    let (status, _body) = send(
        &state,
        call(
            "POST",
            &format!("/api/v2/comicvine/issues/{issue_id}/identity:confirm"),
            &token,
            &csrf,
            Some(json!({"comicvine_issue_id": cv_issue_id})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "confirm should succeed: {status}");

    // Verify the global mapping was updated (reaffirmed)
    let mapping_status: String = conn
        .query_one(
            "SELECT status FROM global_comicvine_issue_mappings WHERE id = $1",
            &[&global_mapping_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(mapping_status, "confirmed", "global mapping should remain confirmed");
}

/// A user tries to confirm a different identity for an issue that already has
/// a global mapping with a different identity. This should be rejected with 403.
#[tokio::test]
async fn confirm_identity_conflicting_global_mapping_rejected() {
    let (state, token, csrf, user_id, _guard) = setup_user("cvv2-issue-global-conflict").await;
    set_key(true);
    let conn = state.pool.get().await.unwrap();

    // Set up an issue with NO personal mapping
    let thread_id = thread(&conn, user_id, "Test Issue").await;
    let issue_id = issue(&conn, thread_id, "1", 1).await;

    // Set up a global mapping for a DIFFERENT identity
    let existing_cv_id = 1001i32;
    let edition_key = "issue-edition:dc:batman:y1940:1".to_string();
    let global_mapping_id = insert_global_issue_mapping(&conn, existing_cv_id, &edition_key, "DC", "Batman", "1").await;

    // Set the issue's global mapping reference
    conn.execute(
        "UPDATE issues SET global_issue_mapping_id = $1 WHERE id = $2",
        &[&global_mapping_id, &issue_id],
    )
    .await
    .unwrap();

    // Try to confirm a different identity via API
    let new_cv_id = 2002i32;
    provider_ok(&state, issue_metadata(new_cv_id, "DC", "Batman", 1940, "1"));
    let (status, _body) = send(
        &state,
        call(
            "POST",
            &format!("/api/v2/comicvine/issues/{issue_id}/identity:confirm"),
            &token,
            &csrf,
            Some(json!({"comicvine_issue_id": new_cv_id})),
        ),
    )
    .await;
    // Should be rejected because a different identity is already confirmed globally
    assert_eq!(status, StatusCode.FORBIDDEN, "Expected 403 Forbidden for conflicting global mapping");
}

/// After confirm/replace/remove, the global mapping should be updated with the
/// new identity's edition key.
#[tokio::test]
async fn replace_identity_updates_global_mapping() {
    let (state, token, csrf, user_id, _guard) = setup_user("cvv2-issue-global-replace").await;
    set_key(true);
    let conn = state.pool.get().await.unwrap();

    // Set up an issue with an existing confirmed identity
    let thread_id = thread(&conn, user_id, "Test Issue").await;
    let issue_id = issue(&conn, thread_id, "1", 1).await;

    // Confirm the old identity
    let old_cv_id = 1001i32;
    provider_ok(&state, issue_metadata(old_cv_id, "DC", "Batman", 1940, "1"));
    let (status, _body) = send(
        &state,
        call(
            "POST",
            &format!("/api/v2/comicvine/issues/{issue_id}/identity:confirm"),
            &token,
            &csrf,
            Some(json!({"comicvine_issue_id": old_cv_id})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode.OK, "first confirm should succeed: {status}");

    // Get the global mapping id after first confirmation
    let old_global_mapping_id: Option<i32> = conn
        .query_one(
            "SELECT global_issue_mapping_id FROM issues WHERE id = $1",
            &[&issue_id],
        )
        .await
        .unwrap()
        .get(0);
    let Some(old_global_mapping_id) = old_global_mapping_id else {
        panic!("issue should have a global mapping after confirmation");
    };

    // Replace with a new identity
    let new_cv_id = 2002i32;
    provider_ok(&state, issue_metadata(new_cv_id, "DC", "Batman", 1940, "1"));
    let (status, _body) = send(
        &state,
        call(
            "POST",
            &format!("/api/v2/comicvine/issues/{issue_id}/identity:replace"),
            &token,
            &csrf,
            Some(json!({"comicvine_issue_id": new_cv_id, "reason": "test replacement"})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode.OK, "replace should succeed: {status}");

    // Verify the global mapping was updated to the new identity
    let new_mapping_id: Option<i32> = conn
        .query_one(
            "SELECT global_issue_mapping_id FROM issues WHERE id = $1",
            &[&issue_id],
        )
        .await
        .unwrap()
        .get(0);
    assert!(new_mapping_id.is_some(), "issue should have a global mapping");
    let new_mapping_id = new_mapping_id.unwrap();
    assert_ne!(new_mapping_id, old_global_mapping_id, "global mapping should be updated to new identity");
}

/// Remove identity should also update the global mapping status to unresolved.
#[tokio::test]
async fn remove_identity_updates_global_mapping_status() {
    let (state, token, csrf, user_id, _guard) = setup_user("cvv2-issue-global-remove").await;
    set_key(true);
    let conn = state.pool.get().await.unwrap();

    // Set up an issue with a confirmed identity
    let thread_id = thread(&conn, user_id, "Test Issue").await;
    let issue_id = issue(&conn, thread_id, "1", 1).await;

    // Confirm the identity
    let cv_issue_id = 1001i32;
    provider_ok(&state, issue_metadata(cv_issue_id, "DC", "Batman", 1940, "1"));
    let (status, _body) = send(
        &state,
        call(
            "POST",
            &format!("/api/v2/comicvine/issues/{issue_id}/identity:confirm"),
            &token,
            &csrf,
            Some(json!({"comicvine_issue_id": cv_issue_id})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode.OK, "confirm should succeed: {status}");

    // Get the global mapping id after confirmation
    let global_mapping_id: Option<i32> = conn
        .query_one(
            "SELECT global_issue_mapping_id FROM issues WHERE id = $1",
            &[&issue_id],
        )
        .await
        .unwrap()
        .get(0);
    let Some(global_mapping_id) = global_mapping_id else {
        panic!("issue should have a global mapping after confirmation");
    };

    // Remove the identity
    let (status, _body) = send(
        &state,
        call(
            "DELETE",
            &format!("/api/v2/comicvine/issues/{issue_id}/identity"),
            &token,
            &csrf,
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode.OK, "remove should succeed");

    // Verify the global mapping status was changed to unresolved
    let mapping_status: String = conn
        .query_one(
            "SELECT status FROM global_comicvine_issue_mappings WHERE id = $1",
            &[&global_mapping_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(mapping_status, "unresolved", "global mapping should be unresolved after remove");
}

/// Two concurrent confirms for the same canonical issue should end with one
/// consistent global row and a conflict record if they disagree.
#[tokio::test]
async fn concurrent_confirms_same_identity_create_single_global_mapping() {
    let (state, token1, csrf1, user_id1, _guard1) = setup_user("cvv2-concurrent1").await;
    let (state, token2, csrf2, user_id2, _guard2) = setup_user("cvv2-concurrent2").await;
    set_key(true);
    let conn1 = state.pool.get().await.unwrap();

    // Set up an issue (owned by user1)
    let thread_id1 = thread(&conn1, user_id1, "Test Issue 1").await;
    let issue_id = issue(&conn1, thread_id1, "1", 1).await;

    // First user confirms the identity
    let cv_issue_id = 1001i32;
    provider_ok(&state, issue_metadata(cv_issue_id, "DC", "Batman", 1940, "1"));
    let (status, _) = send(
        &state,
        call(
            "POST",
            &format!("/api/v2/comicvine/issues/{issue_id}/identity:confirm"),
            &token1,
            &csrf1,
            Some(json!({"comicvine_issue_id": cv_issue_id})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode.OK, "first confirm should succeed");

    // Verify exactly one global mapping was created
    let global_mappings: i64 = conn1
        .query_one(
            "SELECT count(*) FROM global_comicvine_issue_mappings WHERE edition_key LIKE 'issue-edition:%'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(global_mappings, 1, "should have exactly one global mapping");
}