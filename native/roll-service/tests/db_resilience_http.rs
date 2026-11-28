#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Focused HTTP regressions for issue #6039: transient database failures must
//! be recovered within the existing request budget without duplicating writes.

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
use std::time::Duration;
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

async fn setup(
    prefix: &str,
    pool_size: usize,
    pool_timeout_ms: u64,
    request_timeout_ms: u64,
) -> Ctx {
    let url = test_support::database_url().await;
    let state = Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some("synthetic-db-resilience-secret".into()),
            "RUST_ROLL_POOL_SIZE" => Some(pool_size.to_string()),
            "RUST_ROLL_POOL_TIMEOUT_MS" => Some(pool_timeout_ms.to_string()),
            "RUST_ROLL_REQUEST_TIMEOUT_MS" => Some(request_timeout_ms.to_string()),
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

fn authed(method: &str, uri: &str, token: &str, csrf: &str, body: Option<Value>) -> Request<Body> {
    let builder = Request::builder()
        .method(method)
        .uri(uri)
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

async fn send(state: &Arc<AppState>, request: Request<Body>) -> (StatusCode, Value) {
    let response = router(state.clone()).oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 256 * 1024).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

async fn seed_thread_issue(ctx: &Ctx) -> (i32, i32) {
    let client = ctx.state.pool.get().await.unwrap();
    let thread_id: i32 = client
        .query_one(
            "INSERT INTO threads (user_id, title, format, issues_remaining, queue_position,
                                  status, is_test, is_blocked, queue_position_is_manual, created_at)
             VALUES ($1, 'Resilience Thread', 'Comic', 1, 1, 'active', false, false, true, NOW())
             RETURNING id",
            &[&ctx.user_id],
        )
        .await
        .unwrap()
        .get(0);
    let issue_id: i32 = client
        .query_one(
            "INSERT INTO issues (thread_id, position, status, issue_number, created_at)
             VALUES ($1, 1, 'unread', '1', NOW()) RETURNING id",
            &[&thread_id],
        )
        .await
        .unwrap()
        .get(0);
    client
        .execute(
            "UPDATE threads SET next_unread_issue_id = $1 WHERE id = $2",
            &[&issue_id, &thread_id],
        )
        .await
        .unwrap();
    (thread_id, issue_id)
}

#[tokio::test]
async fn rating_recovers_from_transient_acquire_timeout_in_original_request() {
    let ctx = setup("db-resilience-rating", 1, 150, 3000).await;
    let (_thread_id, issue_id) = seed_thread_issue(&ctx).await;

    let held = ctx.state.pool.get().await.expect("hold sole connection");
    let request_state = ctx.state.clone();
    let token = ctx.token.clone();
    let csrf = ctx.csrf.clone();
    let handle = tokio::spawn(async move {
        send(
            &request_state,
            authed(
                "PATCH",
                &format!("/api/v2/issues/{issue_id}"),
                &token,
                &csrf,
                Some(json!({
                    "status": "read",
                    "rating": 4.0,
                    "source": "direct",
                    "idempotency_key": "6039-transient-acquire"
                })),
            ),
        )
        .await
    });

    tokio::time::sleep(Duration::from_millis(220)).await;
    drop(held);

    let (status, body) = handle.await.unwrap();
    assert_eq!(status, StatusCode::OK, "{body}");

    let client = ctx.state.pool.get().await.unwrap();
    let row = client
        .query_one(
            "SELECT status, read_at IS NOT NULL FROM issues WHERE id = $1",
            &[&issue_id],
        )
        .await
        .unwrap();
    let status: String = row.get(0);
    let has_read_at: bool = row.get(1);
    assert_eq!(status, "read");
    assert!(has_read_at);
}

#[tokio::test]
async fn sustained_acquire_failure_returns_bounded_503() {
    let ctx = setup("db-resilience-sustained", 1, 80, 500).await;
    let (_thread_id, issue_id) = seed_thread_issue(&ctx).await;
    let _held = ctx.state.pool.get().await.expect("hold sole connection");

    let started = std::time::Instant::now();
    let (status, body) = send(
        &ctx.state,
        authed(
            "PATCH",
            &format!("/api/v2/issues/{issue_id}"),
            &ctx.token,
            &ctx.csrf,
            Some(json!({
                "status": "read",
                "rating": 3.0,
                "source": "direct",
                "idempotency_key": "6039-sustained"
            })),
        ),
    )
    .await;
    let elapsed = started.elapsed();
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
    assert!(elapsed < Duration::from_millis(2000), "elapsed={elapsed:?}");
}
