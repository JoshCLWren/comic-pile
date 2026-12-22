#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #7811: confirming or removing an imported identity refreshes the stored
//! `threads.is_blocked` flag in the same transaction.

#[allow(dead_code)]
mod comicvine_v2_support;

use axum::http::StatusCode;
use comicvine_v2_support::*;
use serde_json::json;

#[tokio::test]
async fn identity_changes_refresh_the_blocked_flags() {
    let (state, token, csrf, user_id, _guard) = setup_user("cvv2-flags").await;
    set_key(false);
    let conn = state.pool.get().await.unwrap();
    let source_thread = thread(&conn, user_id, "Blocking").await;
    let source_issue = issue(&conn, source_thread, "1", 1).await;
    let target_thread = thread(&conn, user_id, "Blocked").await;
    let target_issue = issue(&conn, target_thread, "1", 1).await;
    conn.batch_execute(&format!(
        "INSERT INTO dependencies (source_issue_id, target_issue_id, origin, created_at) \
         VALUES ({source_issue}, {target_issue}, 'reader', NOW());\
         INSERT INTO collection_exclusions (user_id, provider, external_volume_id, created_at) \
         VALUES ({user_id}, 'comicvine', '4050-8888', NOW());\
         INSERT INTO external_identities (provider, entity_type, external_id, metadata_json, created_at, updated_at) \
         VALUES ('comicvine', 'issue', '8888', '{{\"volume_id\": \"4050-8888\"}}'::json, NOW(), NOW());"
    ))
    .await
    .unwrap();
    // Before the confirm, the target series is blocked by the prerequisite.
    conn.execute(
        "UPDATE threads SET is_blocked = (id = $2) WHERE user_id = $1",
        &[&user_id, &target_thread],
    )
    .await
    .unwrap();
    // A wrong flag on the blocking series proves the refresh runs.
    conn.execute(
        "UPDATE threads SET is_blocked = true WHERE id = $1",
        &[&source_thread],
    )
    .await
    .unwrap();

    let base = format!("/api/v2/comicvine/issues/{target_issue}");
    let (status, body) = send(
        &state,
        call(
            "POST",
            &format!("{base}/identity:confirm"),
            &token,
            &csrf,
            Some(json!({"comicvine_issue_id": 8888})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let flags: Vec<(i32, bool)> = conn
        .query(
            "SELECT id, is_blocked FROM threads WHERE user_id = $1 ORDER BY id",
            &[&user_id],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| (row.get(0), row.get(1)))
        .collect();
    assert_eq!(
        flags,
        vec![(source_thread, false), (target_thread, false)],
        "confirming the excluded volume unblocks the series and clears stale flags"
    );

    // Removing the identity restores the prerequisite block. Both flags are
    // wrong before the removal.
    conn.execute(
        "UPDATE threads SET is_blocked = true WHERE user_id = $1",
        &[&user_id],
    )
    .await
    .unwrap();
    let (status, body) = send(
        &state,
        call("DELETE", &format!("{base}/identity"), &token, &csrf, None),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let flags: Vec<(i32, bool)> = conn
        .query(
            "SELECT id, is_blocked FROM threads WHERE user_id = $1 ORDER BY id",
            &[&user_id],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| (row.get(0), row.get(1)))
        .collect();
    assert_eq!(
        flags,
        vec![(source_thread, false), (target_thread, true)],
        "removing the identity re-blocks the series and refreshes the flags"
    );
}
