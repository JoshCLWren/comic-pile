#![allow(clippy::unwrap_used, clippy::expect_used)]
//! DB-backed HTTP regressions for Reading List replacement Undo availability.
//!
//! The Reading List editor must offer Undo after a reload, so availability is a
//! server read rather than a browser-cache token. These tests prove the endpoint
//! scopes to one owned list, matches the list's current version, and disappears
//! after Undo or any newer writer (#6333).

mod replacement_support;
use replacement_support::*;

use axum::http::StatusCode;
use comicpile_roll_service::test_support;
use serde_json::json;

/// The shared fixture seeds the canonical disposable schema for this module.
async fn setup() -> Fixture {
    fixture(test_support::database_url().await).await
}

#[tokio::test]
async fn availability_reports_only_the_owned_lists_current_snapshot() {
    let fixture = setup().await;
    let availability_uri =
        format!("/api/v2/reading-lists/{TARGET_LIST_ID}/replacements:undo/availability");

    // Nothing has been replaced yet, so there is no token to restore.
    let (status, body) = get(&fixture, &availability_uri).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{status} {body}");

    let token = updated_at(&fixture.state, TARGET_LIST_ID).await;
    let (status, commit) = post(
        &fixture,
        &format!("/api/v2/reading-lists/{TARGET_LIST_ID}/replacements"),
        json!({
            "source_list_id": SOURCE_LIST_ID,
            "content_hash": HASH,
            "revision_sha": REVISION,
            "expected_updated_at": token,
            "issue_ids": [ISSUE_A, ISSUE_B, ISSUE_MANUAL],
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{status} {commit}");

    // The token survives leaving and re-entering the editor because it is read
    // back from the server, not from an in-memory query cache.
    let (status, body) = get(&fixture, &availability_uri).await;
    assert_eq!(status, StatusCode::OK, "{status} {body}");
    assert_eq!(body["snapshot_id"], commit["snapshot_id"], "{body}");
    assert_eq!(body["expected_updated_at"], commit["updated_at"], "{body}");
    assert_eq!(body["source_list_id"], SOURCE_LIST_ID, "{body}");
    assert_eq!(body["source_label"], "Alpha Flight", "{body}");

    // A same-named sibling has no replacement of its own.
    let (status, body) = get(
        &fixture,
        &format!("/api/v2/reading-lists/{OTHER_LIST_ID}/replacements:undo/availability"),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{status} {body}");

    // Another account's list is not disclosed, even with an available snapshot shape.
    let (status, body) = get(
        &fixture,
        &format!("/api/v2/reading-lists/{OTHER_USER_LIST_ID}/replacements:undo/availability"),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{status} {body}");

    // Consuming the snapshot removes it from availability.
    let (status, body) = post(
        &fixture,
        &format!("/api/v2/reading-lists/{TARGET_LIST_ID}/replacements:undo"),
        json!({
            "expected_updated_at": commit["updated_at"],
            "snapshot_id": commit["snapshot_id"],
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{status} {body}");
    let (status, body) = get(&fixture, &availability_uri).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{status} {body}");
}

#[tokio::test]
async fn availability_clears_when_a_newer_save_advances_the_list_version() {
    let fixture = setup().await;
    let token = updated_at(&fixture.state, TARGET_LIST_ID).await;
    let (status, commit) = post(
        &fixture,
        &format!("/api/v2/reading-lists/{TARGET_LIST_ID}/replacements"),
        json!({
            "source_list_id": SOURCE_LIST_ID,
            "content_hash": HASH,
            "revision_sha": REVISION,
            "expected_updated_at": token,
            "issue_ids": [ISSUE_A, ISSUE_B, ISSUE_MANUAL],
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{status} {commit}");
    let availability_uri =
        format!("/api/v2/reading-lists/{TARGET_LIST_ID}/replacements:undo/availability");
    let (status, body) = get(&fixture, &availability_uri).await;
    assert_eq!(status, StatusCode::OK, "{status} {body}");

    // An ordinary save (or any newer writer) moves the list version, so the
    // retained snapshot is no longer the last applied replacement.
    let conn = fixture.state.pool.get().await.unwrap();
    conn.execute(
        "UPDATE custom_cbl_lists
         SET updated_at = updated_at + interval '1 second'
         WHERE id = $1",
        &[&TARGET_LIST_ID],
    )
    .await
    .unwrap();
    drop(conn);

    let (status, body) = get(&fixture, &availability_uri).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{status} {body}");
}
