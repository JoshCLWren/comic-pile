#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Whole-list End hides the Following summary, not history or the Undo route.

mod reading_abandonment_support;

use axum::http::StatusCode;
use reading_abandonment_support::*;
use serde_json::{json, Value};

async fn request(ctx: &Ctx, method: &str, path: &str, body: Option<Value>) -> Value {
    let (status, data) = send(
        &ctx.state,
        authed(method, path, &ctx.token, &ctx.csrf, body),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{method} {path}: {data}");
    data
}

async fn end(ctx: &Ctx, list: i32, payload: Value) -> i32 {
    let root = format!("/api/v2/reading-lists/{list}");
    let preview = request(
        ctx,
        "POST",
        &format!("{root}/abandonment-previews"),
        Some(payload.clone()),
    )
    .await;
    let mut commit = payload;
    commit["expected_scope_hash"] = preview["scope_hash"].clone();
    let completed = request(ctx, "POST", &format!("{root}/abandonments"), Some(commit)).await;
    i32::try_from(completed["id"].as_i64().unwrap()).unwrap()
}

async fn following(ctx: &Ctx) -> Vec<i32> {
    request(ctx, "GET", "/api/v2/reading-lists", None)
        .await
        .as_array()
        .unwrap()
        .iter()
        .map(|row| i32::try_from(row["id"].as_i64().unwrap()).unwrap())
        .collect()
}

#[tokio::test]
async fn following_hides_only_committed_whole_ends_and_reappears_on_undo() {
    let ctx = setup_with_url(
        "rabfollowing",
        comicpile_roll_service::test_support::database_url().await,
    )
    .await;
    let whole = seed_small(&ctx).await;
    let prior_read = insert_issue(&ctx, whole.thread_a, 2, "read").await;
    insert_entry(&ctx, whole.list_id, prior_read, 3, false, "none").await;
    ctx.state
        .pool
        .get()
        .await
        .unwrap()
        .execute(
            "INSERT INTO events (user_id, type, thread_id, issue_id, rating)
             VALUES ($1, 'rate', $2, $3, 8.5)",
            &[&ctx.user_id, &whole.thread_a, &prior_read],
        )
        .await
        .unwrap();
    let history = event_rows(&ctx).await;

    let branch = insert_list(&ctx, ctx.user_id, "Branch only", "strict").await;
    let branch_thread = insert_thread(&ctx, ctx.user_id, "Branch only series", "active", 3).await;
    let branch_issue = insert_issue(&ctx, branch_thread, 1, "unread").await;
    let branch_entry = insert_entry(&ctx, branch, branch_issue, 1, false, "none").await;
    let skipped = insert_list(&ctx, ctx.user_id, "Manual skip", "loose").await;
    insert_entry(&ctx, skipped, prior_read, 1, true, "none").await;

    let before = following(&ctx).await;
    assert_eq!(before, vec![branch, skipped, whole.list_id]);
    end(
        &ctx,
        branch,
        json!({"mode":"branch","anchor_issue_id":branch_issue}),
    )
    .await;
    assert!(entry_skipped(&ctx, branch_entry).await);
    assert_eq!(following(&ctx).await, before);

    let operation = end(&ctx, whole.list_id, json!({"mode":"whole_list"})).await;
    assert_eq!(following(&ctx).await, vec![branch, skipped]);
    assert_eq!(issue_status(&ctx, prior_read).await, "read");
    assert_eq!(event_rows(&ctx).await, history);

    let detail = format!("/api/v2/reading-lists/{}", whole.list_id);
    assert_eq!(
        request(&ctx, "GET", &detail, None).await["id"],
        whole.list_id
    );
    let operations = request(&ctx, "GET", &format!("{detail}/abandonments"), None).await;
    assert_eq!(operations["operations"][0]["id"], operation);
    let undo_path = format!("{detail}/abandonments/{operation}");
    let restored = request(&ctx, "DELETE", &undo_path, None).await;
    assert_eq!(restored["status"], "restored");
    assert_eq!(following(&ctx).await, before);
    assert_eq!(event_rows(&ctx).await, history);
    assert!(entry_skipped(&ctx, branch_entry).await);
    let retried = request(&ctx, "DELETE", &undo_path, None).await;
    assert_eq!(retried["idempotent"], true);
    assert_eq!(following(&ctx).await, before);
}
