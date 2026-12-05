#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Handler-level HTTP regressions for the retired `Thread.format` field
//! (#6087).
//!
//! `threads.format` was made inert by #6088 and is no longer read, written or
//! returned. An unmodelled body key stays ignored (Pydantic `extra="ignore"`
//! parity), so a stale client that still posts `format` keeps working, but the
//! AIP-134 `update_mask` and the stale-client `expected` precondition now
//! reject it instead of silently dropping it.
//!
//! Every test drives the mounted router against the canonical disposable
//! PostgreSQL schema and hard-fails without `RUST_ROLL_TEST_DATABASE_URL`.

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
            "RUST_ROLL_JWT_SECRET" => Some("synthetic-thread-format-secret".into()),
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
    let request = authed(method, path, &ctx.token, &ctx.csrf, body);
    let response = router(ctx.state.clone()).oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 256 * 1024).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

async fn seed_thread(ctx: &Ctx, user_id: i32, title: &str, status: &str) -> i32 {
    ctx.state
        .pool
        .get()
        .await
        .unwrap()
        .query_one(
            "INSERT INTO threads (user_id, title, issues_remaining, queue_position,
                                  status, manual_creator_credits, is_test, is_blocked,
                                  queue_position_is_manual, created_at)
             VALUES ($1, $2, 2, 1, $3, '[]'::json, false, false, false, NOW())
             RETURNING id",
            &[&user_id, &title, &status],
        )
        .await
        .unwrap()
        .get(0)
}

async fn stored_format(ctx: &Ctx, thread: i32) -> Option<String> {
    ctx.state
        .pool
        .get()
        .await
        .unwrap()
        .query_one("SELECT format FROM threads WHERE id = $1", &[&thread])
        .await
        .unwrap()
        .get(0)
}

/// A retired field in the AIP-134 mask or the precondition is a 422.
async fn rejected(ctx: &Ctx, path: &str, body: Value) -> Value {
    let (status, response) = call(ctx, "PATCH", path, Some(body)).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{response:?}");
    assert_eq!(response["detail"], "Validation failed");
    response["errors"].clone()
}

#[tokio::test]
async fn retired_format_is_ignored_in_bodies_but_rejected_by_mask_and_precondition() {
    let ctx = setup("lcfretire").await;

    // Create: an unmodelled body key is ignored, never stored or returned.
    let (status, body) = call(
        &ctx,
        "POST",
        "/api/v2/threads",
        Some(json!({"title": "Saga", "format": "Bogus", "issues_remaining": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body:?}");
    assert!(body.get("format").is_none(), "format must not be returned");
    let created = body["id"].as_i64().unwrap() as i32;
    assert_eq!(
        stored_format(&ctx, created).await.as_deref(),
        Some("Comic"),
        "an incoming format must not be stored; the column default applies"
    );

    let thread = seed_thread(&ctx, ctx.user_id, "Original", "active").await;
    let before = stored_format(&ctx, thread).await;
    let path = format!("/api/v2/threads/{thread}");

    // Patch: the same tolerance applies to an unmasked partial update.
    let (status, body) = call(
        &ctx,
        "PATCH",
        &path,
        Some(json!({"title": "Changed", "format": "Digital"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["title"], "Changed");
    assert!(body.get("format").is_none());

    // Mask: naming the retired field is an unsupported field mask.
    let errors = rejected(
        &ctx,
        &path,
        json!({"title": "Again", "update_mask": ["title", "format"]}),
    )
    .await;
    assert_eq!(
        errors,
        json!([{
            "field": "body.update_mask",
            "message": "Unsupported field mask: format",
            "type": "value_error"
        }])
    );

    // Precondition: naming it is an extra, forbidden field.
    let errors = rejected(
        &ctx,
        &path,
        json!({"title": "Again", "expected": {"format": "Comic"}}),
    )
    .await;
    assert_eq!(
        errors,
        json!([{
            "field": "body.expected.format",
            "message": "Extra inputs are not permitted",
            "type": "extra_forbidden"
        }])
    );

    // Both rejections happened before any write, including the stored column.
    let stored = ctx
        .state
        .pool
        .get()
        .await
        .unwrap()
        .query_one(
            "SELECT title, format FROM threads WHERE id = $1",
            &[&thread],
        )
        .await
        .unwrap();
    assert_eq!(
        (
            stored.get::<_, String>(0),
            stored.get::<_, Option<String>>(1)
        ),
        ("Changed".to_owned(), before),
        "rejected patches must not write"
    );

    // Duplicate check: an unmodelled body key is ignored there too.
    let (status, body) = call(
        &ctx,
        "POST",
        "/api/v2/threads:checkDuplicates",
        Some(json!({"title": "Again", "format": "Comic"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
}
<<<<<<< HEAD

#[tokio::test]
async fn create_merges_duplicate_submit_without_retired_format() {
    let ctx = setup("lcdupe").await;
    let payload = json!({"title": "Double Click", "issues_remaining": 3});
    let (first_status, first) = call(&ctx, "POST", "/api/v2/threads", Some(payload.clone())).await;
    let (second_status, second) = call(
        &ctx,
        "POST",
        "/api/v2/threads",
        Some(json!({"title": "double click", "issues_remaining": 3})),
    )
    .await;
    assert_eq!(first_status, StatusCode::CREATED);
    assert_eq!(second_status, StatusCode::CREATED);
    assert_eq!(first["id"], second["id"]);
    let count: i64 = ctx
        .state
        .pool
        .get()
        .await
        .unwrap()
        .query_one(
            "SELECT count(*) FROM threads WHERE user_id = $1",
            &[&ctx.user_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(count, 1);
}
=======
>>>>>>> origin/main
