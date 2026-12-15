#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Regression coverage for #6587: a suppressed duplicate stays in `issues` with
//! `merged_into_issue_id` set, so the thread detail counters must be derived
//! from visible rows and must not surface the hidden issue.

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
            "RUST_ROLL_JWT_SECRET" => Some("synthetic-merged-counts-secret".into()),
            // Fixture-only budget (cf. #7068): register runs a debug-build
            // bcrypt hash inside the request budget, which can exceed the
            // production timeouts under CI parallel load.
            "RUST_ROLL_POOL_TIMEOUT_MS" => Some("10000".into()),
            "RUST_ROLL_REQUEST_TIMEOUT_MS" => Some("30000".into()),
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

async fn call(ctx: &Ctx, method: &str, uri: &str) -> (StatusCode, Value) {
    let request = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::AUTHORIZATION, format!("Bearer {}", ctx.token))
        .header("x-csrf-token", &ctx.csrf)
        .header(header::COOKIE, format!("csrf_token={}", ctx.csrf))
        .body(Body::empty())
        .unwrap();
    let response = router(ctx.state.clone()).oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 256 * 1024).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

async fn seed_thread(ctx: &Ctx, title: &str) -> i32 {
    ctx.state
        .pool
        .get()
        .await
        .unwrap()
        .query_one(
            "INSERT INTO threads (user_id, title, issues_remaining, queue_position,
                                  status, created_at)
             VALUES ($1, $2, 3, 1, 'active', NOW())
             RETURNING id",
            &[&ctx.user_id, &title],
        )
        .await
        .unwrap()
        .get(0)
}

#[tokio::test]
async fn thread_detail_counts_only_visible_issues_when_merged_rows_are_stale() {
    // The collapsed header read `total_issues = 3` while the expanded list
    // (which excludes merged rows) had two rows. Detail must derive the
    // counters and next issue from visible rows.
    let ctx = setup("v2mergedcount").await;
    let t = seed_thread(&ctx, "X-men unlimited").await;
    let c = ctx.state.pool.get().await.unwrap();
    let canonical: i32 = c
        .query_one(
            "INSERT INTO issues (thread_id, issue_number, status, read_at, created_at, position)
             VALUES ($1, '21', 'read', NOW(), NOW(), 2) RETURNING id",
            &[&t],
        )
        .await
        .unwrap()
        .get(0);
    let _hidden: i32 = c
        .query_one(
            "INSERT INTO issues
                (thread_id, issue_number, status, created_at, position, merged_into_issue_id)
             VALUES ($1, '1', 'unread', NOW(), 1, $2) RETURNING id",
            &[&t, &canonical],
        )
        .await
        .unwrap()
        .get(0);
    let visible_unread: i32 = c
        .query_one(
            "INSERT INTO issues (thread_id, issue_number, status, created_at, position)
             VALUES ($1, '45', 'unread', NOW(), 3) RETURNING id",
            &[&t],
        )
        .await
        .unwrap()
        .get(0);
    c.execute(
        "UPDATE threads SET total_issues = 3, issues_remaining = 2,
                            next_unread_issue_id = $2, reading_progress = 'in_progress'
         WHERE id = $1",
        &[&t, &visible_unread],
    )
    .await
    .unwrap();
    drop(c);

    let (status, body) = call(&ctx, "GET", &format!("/api/v2/threads/{t}")).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["total_issues"], 2, "{body:?}");
    assert_eq!(body["issues_remaining"], 1, "{body:?}");
    assert_eq!(body["next_unread_issue_id"], visible_unread, "{body:?}");
    assert_eq!(body["next_unread_issue_number"], "45", "{body:?}");
    assert_eq!(body["reading_progress"], "in_progress", "{body:?}");
}
