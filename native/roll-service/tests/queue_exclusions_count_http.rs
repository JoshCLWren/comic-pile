#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Active Queue response `excluded_count` regressions (#7726).
//!
//! The Queue header reads the removed count from the active `GET /api/v2/threads`
//! response so opening Queue stays one read (#7620). This suite proves the count
//! is owner-scoped, matches the `collection=excluded` list, and moves with
//! exclusion and restore.
//!
//! Exercises the mounted router against the canonical disposable PostgreSQL
//! schema and hard-fails without `RUST_ROLL_TEST_DATABASE_URL`.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{config::Config, router, test_support, AppState};
use serde_json::{json, Value};
use std::sync::Arc;
use tower::ServiceExt;

fn unique_suffix() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos()
}

struct Ctx {
    state: Arc<AppState>,
    token: String,
    csrf: String,
    user_id: i32,
    _guard: tokio::sync::MutexGuard<'static, ()>,
}

#[path = "queue_exclusions_http/support.rs"]
mod support;

use support::{register_user, setup};

async fn send(state: &Arc<AppState>, request: Request<Body>) -> (StatusCode, Value) {
    let response = router(state.clone()).oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 128 * 1024).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

fn authed(method: &str, path: &str, token: &str, csrf: &str, body: Option<Value>) -> Request<Body> {
    let builder = Request::builder()
        .method(method)
        .uri(path)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header("x-csrf-token", csrf)
        .header(header::COOKIE, format!("csrf_token={csrf}"));
    if let Some(payload) = body {
        builder
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(payload.to_string()))
            .unwrap()
    } else {
        builder.body(Body::empty()).unwrap()
    }
}

async fn insert_thread(ctx: &Ctx, title: &str, position: i32, status: &str) -> i32 {
    insert_thread_for_user(&ctx.state, ctx.user_id, title, position, status).await
}

async fn insert_thread_for_user(
    state: &Arc<AppState>,
    user_id: i32,
    title: &str,
    position: i32,
    status: &str,
) -> i32 {
    let client = state.pool.get().await.unwrap();
    client
        .query_one(
            "INSERT INTO threads (user_id, title, issues_remaining, queue_position, status, created_at) \
             VALUES ($1, $2, 3, $3, $4, NOW()) RETURNING id",
            &[&user_id, &title, &position, &status],
        )
        .await
        .unwrap()
        .get(0)
}

async fn active_page(state: &Arc<AppState>, token: &str, csrf: &str) -> (StatusCode, Value) {
    send(
        state,
        authed("GET", "/api/v2/threads?page_size=50", token, csrf, None),
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn active_thread_list_reports_excluded_count_matching_the_excluded_collection() {
    let ctx = setup("qexcnt").await;
    let alpha = insert_thread(&ctx, "Alpha", 1, "active").await;
    insert_thread(&ctx, "Bravo Removed", 0, "excluded").await;
    insert_thread(&ctx, "Charlie Removed", 0, "excluded").await;
    let other_username = format!("qexcnt-other-{}-{}", std::process::id(), unique_suffix());
    let (other_token, other_csrf, other_user_id) = register_user(&ctx.state, &other_username).await;
    insert_thread_for_user(&ctx.state, other_user_id, "Theirs Removed", 0, "excluded").await;

    let (status, active) = active_page(&ctx.state, &ctx.token, &ctx.csrf).await;
    assert_eq!(status, StatusCode::OK, "{active:?}");
    assert_eq!(active["excluded_count"].as_i64(), Some(2), "{active:?}");

    let (status, excluded) = send(
        &ctx.state,
        authed(
            "GET",
            "/api/v2/threads?collection=excluded",
            &ctx.token,
            &ctx.csrf,
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{excluded:?}");
    let excluded_threads = excluded["threads"].as_array().unwrap();
    assert_eq!(
        excluded_threads.len() as i64,
        active["excluded_count"].as_i64().unwrap(),
        "{excluded:?}"
    );
    assert!(
        excluded_threads
            .iter()
            .all(|thread| thread["title"] != "Theirs Removed"),
        "{excluded:?}"
    );

    // The count is owner-scoped, like the excluded collection it mirrors.
    let (status, other_active) = active_page(&ctx.state, &other_token, &other_csrf).await;
    assert_eq!(status, StatusCode::OK, "{other_active:?}");
    assert_eq!(
        other_active["excluded_count"].as_i64(),
        Some(1),
        "{other_active:?}"
    );

    // Excluding and restoring move the count in the same active response.
    let (status, body) = send(
        &ctx.state,
        authed(
            "POST",
            "/api/v2/queue-exclusions",
            &ctx.token,
            &ctx.csrf,
            Some(json!({ "thread_ids": [alpha] })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let (_, after_exclude) = active_page(&ctx.state, &ctx.token, &ctx.csrf).await;
    assert_eq!(
        after_exclude["excluded_count"].as_i64(),
        Some(3),
        "{after_exclude:?}"
    );

    let (status, body) = send(
        &ctx.state,
        authed(
            "POST",
            "/api/v2/queue-exclusions/restore",
            &ctx.token,
            &ctx.csrf,
            Some(json!({ "thread_ids": [alpha] })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let (_, after_restore) = active_page(&ctx.state, &ctx.token, &ctx.csrf).await;
    assert_eq!(
        after_restore["excluded_count"].as_i64(),
        Some(2),
        "{after_restore:?}"
    );
}
