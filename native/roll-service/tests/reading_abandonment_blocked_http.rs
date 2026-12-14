#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Blocked-state refresh regression for Reading List abandonment (#6745).
//!
//! Commit and restore change list participation and queue status, so the
//! denormalized `threads.is_blocked` flag must be refreshed through the one
//! canonical evaluator in the same transaction.

mod reading_abandonment_support;

use reading_abandonment_support::*;
use serde_json::json;

async fn setup(prefix: &str) -> Ctx {
    let url = comicpile_roll_service::test_support::database_url().await;
    setup_with_url(prefix, url).await
}

async fn set_thread_blocked(ctx: &Ctx, thread_id: i32, blocked: bool) {
    ctx.state
        .pool
        .get()
        .await
        .unwrap()
        .execute(
            "UPDATE threads SET is_blocked = $2 WHERE id = $1",
            &[&thread_id, &blocked],
        )
        .await
        .unwrap();
}

async fn thread_is_blocked(ctx: &Ctx, thread_id: i32) -> bool {
    ctx.state
        .pool
        .get()
        .await
        .unwrap()
        .query_one(
            "SELECT is_blocked FROM threads WHERE id = $1",
            &[&thread_id],
        )
        .await
        .unwrap()
        .get(0)
}

#[tokio::test(flavor = "multi_thread")]
async fn abandonment_refreshes_canonical_blocked_state_on_commit_and_restore() {
    let ctx = setup("rabblocked").await;
    let fx = seed_small(&ctx).await;
    // Loose list: the branch anchor selects only entry A, so thread B keeps
    // participating in the active queue throughout the operation.
    ctx.state
        .pool
        .get()
        .await
        .unwrap()
        .execute(
            "UPDATE custom_cbl_lists SET mode = 'loose' WHERE id = $1",
            &[&fx.list_id],
        )
        .await
        .unwrap();
    // A is a prerequisite of B: while A's issue is live, B's frontier is blocked.
    insert_prerequisite(&ctx, fx.issue_a, fx.issue_b).await;

    let commit_path = format!("/api/v2/reading-lists/{}/abandonments", fx.list_id);
    // Seed a stale blocked flag: the evaluator says B is blocked while A is live.
    set_thread_blocked(&ctx, fx.thread_b, true).await;
    let (status, operation) = send(
        &ctx.state,
        authed(
            "POST",
            &commit_path,
            &ctx.token,
            &ctx.csrf,
            Some(json!({"mode": "branch", "anchor_issue_id": fx.issue_a})),
        ),
    )
    .await;
    assert_eq!(status, axum::http::StatusCode::OK, "{operation:?}");
    // A's issue is durably excluded, so it no longer blocks B. The commit must
    // refresh the denormalized flag through the canonical evaluator.
    assert_eq!(issue_status(&ctx, fx.issue_a).await, "unread");
    assert!(
        !thread_is_blocked(&ctx, fx.thread_b).await,
        "commit left a stale blocked flag"
    );

    // Make the flag stale in the other direction, then restore: A is a live
    // prerequisite again and B must be blocked again.
    set_thread_blocked(&ctx, fx.thread_b, false).await;
    let operation_id = operation["id"].as_i64().unwrap();
    let restore_path = format!(
        "/api/v2/reading-lists/{}/abandonments/{operation_id}",
        fx.list_id
    );
    let (status, restored) = send(
        &ctx.state,
        authed("DELETE", &restore_path, &ctx.token, &ctx.csrf, None),
    )
    .await;
    assert_eq!(status, axum::http::StatusCode::OK, "{restored:?}");
    assert!(
        thread_is_blocked(&ctx, fx.thread_b).await,
        "restore left a stale unblocked flag"
    );
}
