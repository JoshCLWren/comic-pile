#![allow(clippy::unwrap_used, clippy::expect_used)]
//! A series removed from the queue must stop blocking the series that stay in
//! it, on every surface that shares the canonical evaluator (#7755).
//!
//! Removal is `POST /api/v2/queue-exclusions` (status only, no collection row).
//! The same evaluator feeds the Queue list, Reading Boundaries and Roll, and the
//! denormalized `threads.is_blocked` refresh must agree with it. Stored
//! dependency rows are never deleted, so restoring the series restores the
//! original block.

mod reading_abandonment_support;

use axum::http::StatusCode;
use reading_abandonment_support::*;
use serde_json::{json, Value};

async fn set_next_unread(ctx: &Ctx, thread_id: i32, issue_id: i32) {
    ctx.state
        .pool
        .get()
        .await
        .unwrap()
        .execute(
            "UPDATE threads SET next_unread_issue_id = $2 WHERE id = $1",
            &[&thread_id, &issue_id],
        )
        .await
        .unwrap();
}

async fn stored_blocked(ctx: &Ctx, thread_id: i32) -> bool {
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

async fn set_stored_blocked(ctx: &Ctx, thread_id: i32, blocked: bool) {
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

fn queue_row(body: &Value, thread_id: i32) -> Value {
    body["threads"]
        .as_array()
        .unwrap()
        .iter()
        .find(|thread| thread["id"].as_i64() == Some(i64::from(thread_id)))
        .unwrap_or_else(|| panic!("thread {thread_id} missing from {body:?}"))
        .clone()
}

async fn boundary_state(ctx: &Ctx, thread_id: i32) -> String {
    let (status, body) = send(
        &ctx.state,
        authed(
            "POST",
            "/api/v2/reading-boundaries",
            &ctx.token,
            &ctx.csrf,
            Some(json!({"thread_ids": [thread_id]})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    body["threads"][thread_id.to_string()]["state"]
        .as_str()
        .unwrap_or_else(|| panic!("thread {thread_id} missing from {body:?}"))
        .to_string()
}

async fn roll_thread_ids(ctx: &Ctx) -> Vec<i32> {
    let (status, body) = send(
        &ctx.state,
        authed(
            "GET",
            "/api/v2/roll/eligible-issue-ids",
            &ctx.token,
            &ctx.csrf,
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    body["thread_ids"]
        .as_array()
        .unwrap()
        .iter()
        .map(|id| id.as_i64().unwrap() as i32)
        .collect()
}

async fn queue_blocked(ctx: &Ctx, thread_id: i32) -> bool {
    let (status, body) = send(
        &ctx.state,
        authed(
            "GET",
            "/api/v2/threads?page_size=50",
            &ctx.token,
            &ctx.csrf,
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    queue_row(&body, thread_id)["is_blocked"].as_bool().unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn queue_removal_releases_and_restore_reblocks_queue_boundaries_and_roll() {
    let ctx = setup_with_url(
        "qexblock",
        comicpile_roll_service::test_support::database_url().await,
    )
    .await;
    let removed = insert_thread(&ctx, ctx.user_id, "Removed series", "active", 2).await;
    let waiting = insert_thread(&ctx, ctx.user_id, "Waiting series", "active", 1).await;
    let removed_issue = insert_issue(&ctx, removed, 1, "unread").await;
    let waiting_issue = insert_issue(&ctx, waiting, 1, "unread").await;
    set_next_unread(&ctx, removed, removed_issue).await;
    set_next_unread(&ctx, waiting, waiting_issue).await;
    insert_prerequisite(&ctx, removed_issue, waiting_issue).await;

    assert!(queue_blocked(&ctx, waiting).await);
    assert_eq!(boundary_state(&ctx, waiting).await, "blocked");
    assert!(!roll_thread_ids(&ctx).await.contains(&waiting));

    let (status, body) = send(
        &ctx.state,
        authed(
            "POST",
            "/api/v2/queue-exclusions",
            &ctx.token,
            &ctx.csrf,
            Some(json!({"thread_ids": [removed]})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");

    assert!(!stored_blocked(&ctx, waiting).await);
    assert!(!queue_blocked(&ctx, waiting).await);
    assert_eq!(boundary_state(&ctx, waiting).await, "available");
    assert!(roll_thread_ids(&ctx).await.contains(&waiting));

    let (status, body) = send(
        &ctx.state,
        authed(
            "POST",
            "/api/v2/queue-exclusions/restore",
            &ctx.token,
            &ctx.csrf,
            Some(json!({"thread_ids": [removed]})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");

    assert!(stored_blocked(&ctx, waiting).await);
    assert!(queue_blocked(&ctx, waiting).await);
    assert_eq!(boundary_state(&ctx, waiting).await, "blocked");
    assert!(!roll_thread_ids(&ctx).await.contains(&waiting));
}

#[tokio::test(flavor = "multi_thread")]
async fn removal_contracts_the_series_but_keeps_upstream_order() {
    let ctx = setup_with_url(
        "qexbypass",
        comicpile_roll_service::test_support::database_url().await,
    )
    .await;
    let upstream = insert_thread(&ctx, ctx.user_id, "Upstream A", "active", 1).await;
    let removed = insert_thread(&ctx, ctx.user_id, "Removed X", "active", 2).await;
    let waiting = insert_thread(&ctx, ctx.user_id, "Waiting B", "active", 3).await;
    let a = insert_issue(&ctx, upstream, 1, "unread").await;
    let x = insert_issue(&ctx, removed, 1, "unread").await;
    let b = insert_issue(&ctx, waiting, 1, "unread").await;
    for (thread, issue) in [(upstream, a), (removed, x), (waiting, b)] {
        set_next_unread(&ctx, thread, issue).await;
    }
    insert_prerequisite(&ctx, a, x).await;
    insert_prerequisite(&ctx, x, b).await;

    let (status, body) = send(
        &ctx.state,
        authed(
            "POST",
            "/api/v2/queue-exclusions",
            &ctx.token,
            &ctx.csrf,
            Some(json!({"thread_ids": [removed]})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");

    // X is gone from the graph, but A -> X -> B must stay A before B.
    assert!(queue_blocked(&ctx, waiting).await);
    assert_eq!(boundary_state(&ctx, waiting).await, "blocked");
    assert!(!roll_thread_ids(&ctx).await.contains(&waiting));
    assert!(stored_blocked(&ctx, waiting).await);
    let dependency_rows = scalar_i64(
        &ctx,
        "SELECT count(*) FROM dependencies \
         WHERE source_issue_id IN ($1,$2,$3) OR target_issue_id IN ($1,$2,$3)",
        &[&a, &x, &b],
    )
    .await;
    assert_eq!(dependency_rows, 2, "removal never deletes stored rules");
}

#[tokio::test(flavor = "multi_thread")]
async fn pre_change_status_only_removal_unblocks_and_unrelated_writes_do_not_reblock() {
    let ctx = setup_with_url(
        "qexlegacy",
        comicpile_roll_service::test_support::database_url().await,
    )
    .await;
    // Removed before this change: status only, no collection_exclusions row.
    let removed = insert_thread(&ctx, ctx.user_id, "Legacy removed", "excluded", 0).await;
    let waiting = insert_thread(&ctx, ctx.user_id, "Waiting", "active", 1).await;
    let removed_issue = insert_issue(&ctx, removed, 1, "unread").await;
    let waiting_issue = insert_issue(&ctx, waiting, 1, "unread").await;
    set_next_unread(&ctx, removed, removed_issue).await;
    set_next_unread(&ctx, waiting, waiting_issue).await;
    insert_prerequisite(&ctx, removed_issue, waiting_issue).await;
    // Stale stored flag from the old flat SQL.
    set_stored_blocked(&ctx, waiting, true).await;

    // The read surfaces already derive from the evaluator.
    assert!(!queue_blocked(&ctx, waiting).await);
    assert_eq!(boundary_state(&ctx, waiting).await, "available");
    assert!(roll_thread_ids(&ctx).await.contains(&waiting));

    // An unrelated rule edit refreshes the stored flag without re-blocking B.
    let other_source = insert_thread(&ctx, ctx.user_id, "Other source", "active", 2).await;
    let other_target = insert_thread(&ctx, ctx.user_id, "Other target", "active", 3).await;
    let other_source_issue = insert_issue(&ctx, other_source, 1, "unread").await;
    let other_target_issue = insert_issue(&ctx, other_target, 1, "unread").await;
    set_next_unread(&ctx, other_source, other_source_issue).await;
    set_next_unread(&ctx, other_target, other_target_issue).await;
    let (status, body) = send(
        &ctx.state,
        authed(
            "POST",
            "/api/v2/dependencies/",
            &ctx.token,
            &ctx.csrf,
            Some(json!({
                "source_type": "issue",
                "source_id": other_source_issue,
                "target_type": "issue",
                "target_id": other_target_issue
            })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body:?}");
    assert!(!stored_blocked(&ctx, waiting).await);

    // An unrelated mark-read also refreshes without re-blocking B.
    let (status, body) = send(
        &ctx.state,
        authed(
            "PATCH",
            &format!("/api/v2/issues/{other_source_issue}"),
            &ctx.token,
            &ctx.csrf,
            Some(json!({
                "status": "read",
                "idempotency_key": "qex-unrelated-read-01"
            })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert!(!stored_blocked(&ctx, waiting).await);
}

#[tokio::test(flavor = "multi_thread")]
async fn refresh_is_owner_scoped() {
    let ctx = setup_with_url(
        "qexowner",
        comicpile_roll_service::test_support::database_url().await,
    )
    .await;
    let (_, _, foreign_user_id) = foreign_user(&ctx).await;
    let foreign_thread = insert_thread(&ctx, foreign_user_id, "Foreign blocked", "active", 1).await;
    set_stored_blocked(&ctx, foreign_thread, true).await;

    let removed = insert_thread(&ctx, ctx.user_id, "Removed", "active", 2).await;
    let waiting = insert_thread(&ctx, ctx.user_id, "Waiting", "active", 1).await;
    let removed_issue = insert_issue(&ctx, removed, 1, "unread").await;
    let waiting_issue = insert_issue(&ctx, waiting, 1, "unread").await;
    set_next_unread(&ctx, removed, removed_issue).await;
    set_next_unread(&ctx, waiting, waiting_issue).await;
    insert_prerequisite(&ctx, removed_issue, waiting_issue).await;

    let (status, body) = send(
        &ctx.state,
        authed(
            "POST",
            "/api/v2/queue-exclusions",
            &ctx.token,
            &ctx.csrf,
            Some(json!({"thread_ids": [removed]})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");

    assert!(!stored_blocked(&ctx, waiting).await);
    assert!(
        stored_blocked(&ctx, foreign_thread).await,
        "another reader's denormalized rows must not be rewritten"
    );
}
