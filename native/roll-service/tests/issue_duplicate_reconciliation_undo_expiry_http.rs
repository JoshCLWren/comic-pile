#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Handler-level expiry pin for duplicate-reconciliation undo (#3230).
//!
//! `issue_duplicate_reconciliation_http.rs` is at its file-size ratchet
//! cap, so the expired-and-undone ordering pin lives in this file instead
//! of growing that one. Mirrors the bulk pin
//! `expired_and_undone_bulk_read_operation_answers_not_found` in
//! `issue_read_state_v2_http.rs`.
//!
//! Hard-fails without `RUST_ROLL_TEST_DATABASE_URL`.

#[path = "support/reader_history.rs"]
mod reader_history;

use axum::http::StatusCode;
use reader_history::{authed, send, setup, Ctx};
use serde_json::json;

/// Canonical story issue plus a synthetic overall duplicate mapped to the
/// same Comic Vine identity, as in `issue_duplicate_reconciliation_http.rs`.
async fn seed_pair(ctx: &Ctx) -> (i32, i32) {
    let conn = ctx.state.pool.get().await.unwrap();
    let canonical_thread: i32 = conn
        .query_one(
            "INSERT INTO threads (user_id, title, issues_remaining, queue_position, status, created_at) \
             VALUES ($1, 'Story', 1, 1, 'active', NOW()) RETURNING id",
            &[&ctx.user_id],
        )
        .await
        .unwrap()
        .get(0);
    let duplicate_thread: i32 = conn
        .query_one(
            "INSERT INTO threads (user_id, title, issues_remaining, queue_position, status, created_at) \
             VALUES ($1, 'Overall', 1, 2, 'active', NOW()) RETURNING id",
            &[&ctx.user_id],
        )
        .await
        .unwrap()
        .get(0);
    let canonical: i32 = conn
        .query_one(
            "INSERT INTO issues (thread_id, issue_number, position, status, created_at) \
             VALUES ($1, '3', 0, 'unread', $2::text::timestamptz) RETURNING id",
            &[&canonical_thread, &"2026-01-01T00:00:00Z"],
        )
        .await
        .unwrap()
        .get(0);
    let duplicate: i32 = conn
        .query_one(
            "INSERT INTO issues (thread_id, issue_number, position, status, created_at) \
             VALUES ($1, '100', 0, 'unread', $2::text::timestamptz) RETURNING id",
            &[&duplicate_thread, &"2026-11-05T05:11:33Z"],
        )
        .await
        .unwrap()
        .get(0);
    let identity_id: i32 = conn
        .query_one(
            "INSERT INTO external_identities (provider, entity_type, external_id, metadata_json, created_at, updated_at) \
             VALUES ('comicvine', 'issue', '777001', \
                     '{\"volume_id\":4050,\"issue_number\":\"100\",\"story_arc_number\":\"3\"}'::json, \
                     NOW(), NOW()) RETURNING id",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    conn.execute(
        "INSERT INTO issue_external_identity_mappings \
         (issue_id, external_identity_id, status, evidence_source, evidence_json, created_at, updated_at) \
         VALUES ($1, $2, 'confirmed', 'test', '{}'::json, NOW(), NOW())",
        &[&duplicate, &identity_id],
    )
    .await
    .unwrap();
    (canonical, duplicate)
}

/// #3230: expiry is checked before already-undone state, so an
/// expired-and-undone reconciliation answers 404 like a missing one, not
/// the idempotent 200. In-window undo succeeds and live already-undone
/// still answers the idempotent 200.
#[tokio::test(flavor = "multi_thread")]
async fn expired_and_undone_reconciliation_undo_answers_not_found() {
    let ctx = setup("dupr3230expundone").await;
    let (canonical, duplicate) = seed_pair(&ctx).await;

    let (status, preview) = send(
        &ctx.state,
        authed(
            "POST",
            "/api/v2/issue-duplicate-reconciliation/preview",
            &ctx.token,
            &ctx.csrf,
            Some(json!({
                "canonical_issue_id": canonical,
                "duplicate_issue_ids": [duplicate],
            })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{preview:?}");
    assert_eq!(preview["can_apply"], true, "{preview:?}");
    let token = preview["preview_token"].as_str().unwrap().to_owned();

    let (status, applied) = send(
        &ctx.state,
        authed(
            "POST",
            "/api/v2/issue-duplicate-reconciliation/apply",
            &ctx.token,
            &ctx.csrf,
            Some(json!({
                "canonical_issue_id": canonical,
                "duplicate_issue_ids": [duplicate],
                "preview_token": token,
            })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{applied:?}");
    let reconciliation_id: i64 = applied["undo_snapshot_id"].as_i64().unwrap();
    let undo_body = json!({"reconciliation_id": reconciliation_id});

    // In-window undo still succeeds.
    let (status, undone) = send(
        &ctx.state,
        authed(
            "POST",
            "/api/v2/issue-duplicate-reconciliation/undo",
            &ctx.token,
            &ctx.csrf,
            Some(undo_body.clone()),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{undone:?}");
    assert_eq!(undone["undone"], true);

    // Live already-undone still answers the idempotent 200.
    let (status, undone) = send(
        &ctx.state,
        authed(
            "POST",
            "/api/v2/issue-duplicate-reconciliation/undo",
            &ctx.token,
            &ctx.csrf,
            Some(undo_body.clone()),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{undone:?}");
    assert_eq!(undone["undone"], true);

    // Once expired, the same already-undone reconciliation answers 404.
    let conn = ctx.state.pool.get().await.unwrap();
    conn.execute(
        "UPDATE issue_duplicate_reconciliations \
         SET expires_at = NOW() - interval '1 day' WHERE id = $1",
        &[&reconciliation_id],
    )
    .await
    .unwrap();
    let (status, body) = send(
        &ctx.state,
        authed(
            "POST",
            "/api/v2/issue-duplicate-reconciliation/undo",
            &ctx.token,
            &ctx.csrf,
            Some(undo_body),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body:?}");
    assert_eq!(body["detail"], "Reconciliation not found");

    // The stored record is retained; only its undo evidence expired.
    let retained: i64 = conn
        .query_one(
            "SELECT count(*) FROM issue_duplicate_reconciliations \
             WHERE id = $1 AND undone_at IS NOT NULL",
            &[&reconciliation_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(retained, 1);
}
