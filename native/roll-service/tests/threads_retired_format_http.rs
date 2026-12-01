#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Handler-level regression for retired `Thread.format` writes (#6087).
//!
//! The inert column stays in storage, but no write may supply or accept it.
//! Every test drives the mounted router against the disposable PostgreSQL
//! schema and hard-fails without `RUST_ROLL_TEST_DATABASE_URL`.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{config::Config, router, test_support, AppState};
use serde_json::{json, Value};
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};
use tower::ServiceExt;

static NEXT_TEST_CLIENT: AtomicUsize = AtomicUsize::new(1);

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

async fn setup(prefix: &str) -> Ctx {
    let url = test_support::database_url().await;
    let state = Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some("synthetic-thread-lifecycle-secret".into()),
            "RUST_ROLL_POOL_SIZE" => Some("2".to_owned()),
            _ => None,
        })
        .unwrap(),
    ));
    let guard = test_support::reset_for_test(&state).await;
    let username = format!("{prefix}-{}-{}", std::process::id(), unique_suffix());
    let (token, csrf, user_id) = register_user(&state, &username).await;
    Ctx {
        state,
        token,
        csrf,
        user_id,
        _guard: guard,
    }
}

async fn register_user(state: &Arc<AppState>, username: &str) -> (String, String, i32) {
    let response = router(state.clone())
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v2/auth/register")
                .header(
                    "x-forwarded-for",
                    format!(
                        "2001:db8::{:x}",
                        NEXT_TEST_CLIENT.fetch_add(1, Ordering::Relaxed)
                    ),
                )
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "username": username,
                        "email": format!("{username}@example.com"),
                        "password": "correct-horse-battery"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let csrf = response
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|cookie| cookie.to_str().ok())
        .find_map(|cookie| cookie.strip_prefix("csrf_token="))
        .and_then(|cookie| cookie.split(';').next())
        .unwrap_or_else(|| panic!("csrf cookie missing (status {status})"))
        .to_owned();
    let bytes = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let token = body["access_token"].as_str().unwrap().to_owned();
    let user_id: i32 = state
        .pool
        .get()
        .await
        .unwrap()
        .query_one("SELECT id FROM users WHERE username = $1", &[&username])
        .await
        .unwrap()
        .get(0);
    (token, csrf, user_id)
}

async fn send(state: &Arc<AppState>, request: Request<Body>) -> (StatusCode, Value) {
    let response = router(state.clone()).oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 256 * 1024).await.unwrap();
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
    match body {
        Some(body) => builder
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .unwrap(),
        None => builder.body(Body::empty()).unwrap(),
    }
}

async fn call(ctx: &Ctx, method: &str, path: &str, body: Option<Value>) -> (StatusCode, Value) {
    send(
        &ctx.state,
        authed(method, path, &ctx.token, &ctx.csrf, body),
    )
    .await
}

async fn seed_thread(ctx: &Ctx, user_id: i32, title: &str, remaining: i32) -> i32 {
    ctx.state
        .pool
        .get()
        .await
        .unwrap()
        .query_one(
            "INSERT INTO threads (user_id, title, issues_remaining, queue_position,
                                  status, manual_creator_credits, is_test, is_blocked,
                                  queue_position_is_manual, created_at)
             VALUES ($1, $2, $3, 1, 'active', '[]'::json, false, false, false, NOW())
             RETURNING id",
            &[&user_id, &title, &remaining],
        )
        .await
        .unwrap()
        .get(0)
}

async fn assert_retired_format_422(ctx: &Ctx, method: &str, path: &str, body: Value, field: &str) {
    let (status, response) = call(ctx, method, path, Some(body)).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{response:?}");
    assert!(
        response["errors"]
            .as_array()
            .unwrap()
            .iter()
            .any(|error| { error["field"] == field && error["type"] == "extra_forbidden" }),
        "expected extra_forbidden at {field}: {response:?}"
    );
}

#[tokio::test]
async fn retired_format_is_rejected_by_create_patch_and_duplicate_check() {
    let ctx = setup("lcretiredformat").await;
    assert_retired_format_422(
        &ctx,
        "POST",
        "/api/v2/threads",
        json!({"title": "Saga", "format": "Bogus", "issues_remaining": 1}),
        "body.format",
    )
    .await;
    let count: i64 = ctx
        .state
        .pool
        .get()
        .await
        .unwrap()
        .query_one("SELECT count(*) FROM threads", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(count, 0, "rejected create must not write");

    // A well-formed create still succeeds and never projects the retired field.
    let (status, body) = call(
        &ctx,
        "POST",
        "/api/v2/threads",
        Some(json!({"title": "Saga", "issues_remaining": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body:?}");
    assert!(
        body.get("format").is_none(),
        "retired format must not be returned"
    );

    let thread = seed_thread(&ctx, ctx.user_id, "Original", 2).await;
    let path = format!("/api/v2/threads/{thread}");
    assert_retired_format_422(
        &ctx,
        "PATCH",
        &path,
        json!({"title": "Changed", "format": "Digital"}),
        "body.format",
    )
    .await;

    // A mask that does not name `format` must not smuggle it past the retired
    // write contract: the raw body is validated before the update mask is applied.
    assert_retired_format_422(
        &ctx,
        "PATCH",
        &path,
        json!({"title": "Ignored mask", "format": "Digital", "update_mask": ["title"]}),
        "body.format",
    )
    .await;

    let (status, body) = call(
        &ctx,
        "PATCH",
        &path,
        Some(json!({"title": "Masked", "update_mask": ["title", "format"]})),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body:?}");
    assert!(
        body["errors"].as_array().unwrap().iter().any(|error| {
            error["field"] == "body.update_mask"
                && error["message"] == "Unsupported field mask: format"
        }),
        "{body:?}"
    );

    assert_retired_format_422(
        &ctx,
        "PATCH",
        &path,
        json!({"title": "Precondition", "expected": {"format": "Comic"}}),
        "body.expected.format",
    )
    .await;
    assert_retired_format_422(
        &ctx,
        "POST",
        "/api/v2/threads:checkDuplicates",
        json!({"title": "Original", "format": "Comic"}),
        "body.format",
    )
    .await;

    let title: String = ctx
        .state
        .pool
        .get()
        .await
        .unwrap()
        .query_one("SELECT title FROM threads WHERE id = $1", &[&thread])
        .await
        .unwrap()
        .get(0);
    assert_eq!(title, "Original", "rejected patches must not write");
}
