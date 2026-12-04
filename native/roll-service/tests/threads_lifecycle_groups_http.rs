#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Handler-level HTTP regression for the same-path native
//! `POST /api/v2/reading-order-groups:resolveMemberships` batch route.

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
    setup_with_pool(prefix, "2").await
}

/// Same fixture as `setup`, with a larger pool for deterministic multi-writer
/// lock tests (a lock holder plus two in-flight requests need three sockets).
async fn setup_with_pool(prefix: &str, pool_size: &str) -> Ctx {
    let url = comicpile_roll_service::test_support::database_url().await;
    let state = Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some("synthetic-thread-lifecycle-secret".into()),
            "RUST_ROLL_POOL_SIZE" => Some(pool_size.to_owned()),
            _ => None,
        })
        .unwrap(),
    ));
    let guard = comicpile_roll_service::test_support::reset_for_test(&state).await;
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

async fn second_user(ctx: &Ctx) -> (String, String, i32) {
    register_user(
        &ctx.state,
        &format!("other-{}-{}", std::process::id(), unique_suffix()),
    )
    .await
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

/// Same as `send`, but keeps the response headers so the AIP-133 `Location`
/// contract of `POST /api/v2/threads` can be asserted (#5702).
async fn send_with_headers(
    state: &Arc<AppState>,
    request: Request<Body>,
) -> (StatusCode, axum::http::HeaderMap, Value) {
    let response = router(state.clone()).oneshot(request).await.unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = to_bytes(response.into_body(), 256 * 1024).await.unwrap();
    (
        status,
        headers,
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

async fn seed_thread(
    ctx: &Ctx,
    user_id: i32,
    title: &str,
    status: &str,
    queue_position: i32,
    remaining: i32,
) -> i32 {
    ctx.state
        .pool
        .get()
        .await
        .unwrap()
        .query_one(
            "INSERT INTO threads (user_id, title, issues_remaining, queue_position,
                                  status, manual_creator_credits, is_test, is_blocked,
                                  queue_position_is_manual, created_at)
             VALUES ($1, $2, $3, $4, $5, '[]'::json, false, false, false, NOW())
             RETURNING id",
            &[&user_id, &title, &remaining, &queue_position, &status],
        )
        .await
        .unwrap()
        .get(0)
}

async fn seed_issue(ctx: &Ctx, thread_id: i32, number: &str, position: i32, status: &str) -> i32 {
    ctx.state
        .pool
        .get()
        .await
        .unwrap()
        .query_one(
            "INSERT INTO issues (thread_id, issue_number, status, position, created_at)
             VALUES ($1, $2, $3, $4, NOW()) RETURNING id",
            &[&thread_id, &number, &status, &position],
        )
        .await
        .unwrap()
        .get(0)
}

// ---------------------------------------------------------------------------
// groups:batch
// ---------------------------------------------------------------------------

#[tokio::test]
async fn groups_batch_maps_threads_to_groups_in_request_order() {
    let ctx = setup("lcgroups").await;
    let (_, _, other_id) = second_user(&ctx).await;
    let first = seed_thread(&ctx, ctx.user_id, "First", "active", 1, 2).await;
    let second = seed_thread(&ctx, ctx.user_id, "Second", "active", 2, 2).await;
    let lonely = seed_thread(&ctx, ctx.user_id, "Lonely", "active", 3, 2).await;
    let issue = seed_issue(&ctx, second, "1", 1, "unread").await;
    let theirs = seed_thread(&ctx, other_id, "Theirs", "active", 1, 2).await;
    let pool = ctx.state.pool.get().await.unwrap();
    let zeta: i32 = pool
        .query_one(
            "INSERT INTO dependency_groups (user_id, name, created_at)
             VALUES ($1, 'Zeta Crossover', NOW()) RETURNING id",
            &[&ctx.user_id],
        )
        .await
        .unwrap()
        .get(0);
    let alpha: i32 = pool
        .query_one(
            "INSERT INTO dependency_groups (user_id, name, created_at)
             VALUES ($1, 'Alpha Crossover', NOW()) RETURNING id",
            &[&ctx.user_id],
        )
        .await
        .unwrap()
        .get(0);
    let foreign: i32 = pool
        .query_one(
            "INSERT INTO dependency_groups (user_id, name, created_at)
             VALUES ($1, 'Foreign', NOW()) RETURNING id",
            &[&other_id],
        )
        .await
        .unwrap()
        .get(0);
    for (group, thread, issue_id) in [
        (zeta, Some(first), None),
        (alpha, Some(first), None),
        (alpha, None, Some(issue)),
        (foreign, Some(first), None),
    ] {
        pool.execute(
            "INSERT INTO dependency_group_memberships (group_id, thread_id, issue_id)
             VALUES ($1, $2, $3)",
            &[&group, &thread, &issue_id],
        )
        .await
        .unwrap();
    }
    drop(pool);

    let (status, body) = call(
        &ctx,
        "POST",
        "/api/v2/reading-order-groups:resolveMemberships",
        Some(json!({"thread_ids": [second, first, first, lonely]})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(
        serde_json::to_string(&body).unwrap(),
        // `serde_json::Value` objects sort keys; assert content instead of order.
        serde_json::to_string(&json!({
            first.to_string(): [
                {"id": alpha, "name": "Alpha Crossover"},
                {"id": zeta, "name": "Zeta Crossover"}
            ],
            lonely.to_string(): [],
            second.to_string(): [{"id": alpha, "name": "Alpha Crossover"}],
        }))
        .unwrap()
    );

    // Raw wire order is the (deduplicated) request order.
    let response = router(ctx.state.clone())
        .oneshot(authed(
            "POST",
            "/api/v2/reading-order-groups:resolveMemberships",
            &ctx.token,
            &ctx.csrf,
            Some(json!({"thread_ids": [second, first, first, lonely]})),
        ))
        .await
        .unwrap();
    let raw = String::from_utf8(
        to_bytes(response.into_body(), 64 * 1024)
            .await
            .unwrap()
            .to_vec(),
    )
    .unwrap();
    let positions: Vec<usize> = [second, first, lonely]
        .iter()
        .map(|id| raw.find(&format!("\"{id}\":")).unwrap())
        .collect();
    assert!(positions.windows(2).all(|pair| pair[0] < pair[1]), "{raw}");

    let (status, body) = call(
        &ctx,
        "POST",
        "/api/v2/reading-order-groups:resolveMemberships",
        Some(json!({"thread_ids": [first, theirs]})),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body:?}");
    assert_eq!(body["detail"], format!("Thread {theirs} not found"));

    let (status, body) = call(
        &ctx,
        "POST",
        "/api/v2/reading-order-groups:resolveMemberships",
        Some(json!({"thread_ids": []})),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body:?}");
    assert_eq!(body["errors"][0]["type"], "too_short");
    let (status, _) = call(
        &ctx,
        "POST",
        "/api/v2/reading-order-groups:resolveMemberships",
        Some(json!({"thread_ids": (1..=201).collect::<Vec<i32>>()})),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
}
