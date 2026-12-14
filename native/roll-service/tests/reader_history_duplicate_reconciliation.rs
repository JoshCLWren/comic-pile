#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Duplicate reconciliation and its undo retain exact historical identity
//! (#6743) on top of the existing merge behavior (#4653).
//!
//! Exercises the mounted router against the canonical disposable PostgreSQL
//! schema. Hard-fails without `RUST_ROLL_TEST_DATABASE_URL`.

#[path = "support/reader_history.rs"]
mod reader_history;

use axum::http::StatusCode;
use reader_history::{authed, send, setup, Ctx};
use serde_json::json;

/// Story issue #3 and overall issue #100 linked by one confirmed provider
/// identity, with a real rating event on the duplicate.
async fn seed_pair(ctx: &Ctx) -> (i32, i32, i32) {
    let conn = ctx.state.pool.get().await.unwrap();
    let story_thread: i32 = conn
        .query_one(
            "INSERT INTO threads (user_id, title, issues_remaining, queue_position, status, created_at) \
             VALUES ($1, 'Story', 1, 1, 'active', NOW()) RETURNING id",
            &[&ctx.user_id],
        )
        .await
        .unwrap()
        .get(0);
    let overall_thread: i32 = conn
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
             VALUES ($1, '3', 0, 'read', '2026-01-01T00:00:00Z') RETURNING id",
            &[&story_thread],
        )
        .await
        .unwrap()
        .get(0);
    let duplicate: i32 = conn
        .query_one(
            "INSERT INTO issues (thread_id, issue_number, position, status, created_at) \
             VALUES ($1, '100', 0, 'unread', '2026-02-01T00:00:00Z') RETURNING id",
            &[&overall_thread],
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
    let rating_event: i32 = conn
        .query_one(
            "INSERT INTO events (type, timestamp, user_id, issue_id, rating) \
             VALUES ('rate', '2026-02-02T00:00:00Z', $1, $2, 4.0) RETURNING id",
            &[&ctx.user_id, &duplicate],
        )
        .await
        .unwrap()
        .get(0);
    (canonical, duplicate, rating_event)
}

#[tokio::test(flavor = "multi_thread")]
async fn apply_and_undo_keep_the_original_issue_association() {
    let ctx = setup("hist-dup").await;
    let (canonical, duplicate, rating_event) = seed_pair(&ctx).await;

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

    let conn = ctx.state.pool.get().await.unwrap();
    let moved_to: i32 = conn
        .query_one(
            "SELECT issue_id FROM events WHERE id = $1",
            &[&rating_event],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(moved_to, canonical, "the live reference stays valid");
    let archived_origin: i32 = conn
        .query_one(
            "SELECT issue_id FROM reader_history_events \
             WHERE event_id = $1::int AND reason = 'event_issue_reassociated' \
             ORDER BY history_id LIMIT 1",
            &[&rating_event],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        archived_origin, duplicate,
        "the exact pre-merge association is retained"
    );
    let archived_mapping_origin: i32 = conn
        .query_one(
            "SELECT issue_id FROM reader_history_records \
             WHERE source_table = 'issue_external_identity_mappings' \
               AND reason = 'issue_identity_mapping_reassociated' \
             ORDER BY id LIMIT 1",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        archived_mapping_origin, duplicate,
        "the mapping's prior owner is retained as provenance"
    );

    let reconciliation_id: i32 = applied["undo_snapshot_id"].as_i64().unwrap() as i32;
    let (status, undone) = send(
        &ctx.state,
        authed(
            "POST",
            "/api/v2/issue-duplicate-reconciliation/undo",
            &ctx.token,
            &ctx.csrf,
            Some(json!({"reconciliation_id": reconciliation_id})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{undone:?}");
    let restored_to: i32 = conn
        .query_one(
            "SELECT issue_id FROM events WHERE id = $1",
            &[&rating_event],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        restored_to, duplicate,
        "undo restores the original reference"
    );
    let history_rows: i64 = conn
        .query_one(
            "SELECT count(*) FROM reader_history_events WHERE event_id = $1::int",
            &[&rating_event],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        history_rows, 2,
        "both the merge and its undo are auditable, with neither origin erased"
    );
}

/// #3230 round-4: expiry is checked before already-undone state, so an
/// expired-and-undone reconciliation answers 404 like a missing one, not
/// the idempotent 200. In-window undo still succeeds.
#[tokio::test(flavor = "multi_thread")]
async fn expired_and_undone_reconciliation_undo_answers_not_found() {
    let ctx = setup("hist-dup-exp-undone").await;
    let (canonical, duplicate, _rating_event) = seed_pair(&ctx).await;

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
