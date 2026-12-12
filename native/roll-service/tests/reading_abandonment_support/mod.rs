#![allow(clippy::unwrap_used, clippy::expect_used, dead_code)]
//! Shared DB-backed HTTP helpers for reading-abandonment tests (#6746).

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

static NEXT: AtomicUsize = AtomicUsize::new(1);

fn unique_suffix() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos()
}

pub pub struct Ctx {
    pub state: Arc<AppState>,
    pub token: String,
    pub csrf: String,
    pub user_id: i32,
    _guard: tokio::sync::MutexGuard<'static, ()>,
}

pub async fn setup() -> Ctx {
    let url = test_support::database_url().await;
    let state = Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some("synthetic-abandonment-secret".into()),
            "RUST_ROLL_POOL_SIZE" => Some("4".into()),
            _ => None,
        })
        .unwrap(),
    ));
    let guard = test_support::reset_for_test(&state).await;
    let username = format!("abandon-{}-{}", std::process::id(), unique_suffix());
    let (token, csrf, user_id) = register(&state, &username).await;
    Ctx {
        state,
        token,
        csrf,
        user_id,
        _guard: guard,
    }
}

pub async fn register(state: &Arc<AppState>, username: &str) -> (String, String, i32) {
    let response = router(state.clone())
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v2/auth/register")
                .header(
                    "x-forwarded-for",
                    format!("2001:db8::{:x}", NEXT.fetch_add(1, Ordering::Relaxed)),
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
        .filter_map(|c| c.to_str().ok())
        .find_map(|c| c.strip_prefix("csrf_token="))
        .and_then(|c| c.split(';').next())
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

pub async fn send(state: &Arc<AppState>, request: Request<Body>) -> (StatusCode, Value) {
    let response = router(state.clone()).oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 128 * 1024).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

pub fn authed(method: &str, path: &str, ctx: &Ctx, body: Option<Value>) -> Request<Body> {
    let builder = Request::builder()
        .method(method)
        .uri(path)
        .header(header::AUTHORIZATION, format!("Bearer {}", ctx.token))
        .header("x-csrf-token", &ctx.csrf)
        .header(header::COOKIE, format!("csrf_token={}", ctx.csrf));
    if let Some(payload) = body {
        builder
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(payload.to_string()))
            .unwrap()
    } else {
        builder.body(Body::empty()).unwrap()
    }
}

pub async fn insert_thread(ctx: &Ctx, title: &str, position: i32) -> i32 {
    ctx.state.pool.get().await.unwrap().query_one(
        "INSERT INTO threads (user_id, title, issues_remaining, queue_position, status, created_at, reading_progress) \
         VALUES ($1, $2, 0, $3, 'active', NOW(), 'not_started') RETURNING id",
        &[&ctx.user_id, &title, &position],
    ).await.unwrap().get(0)
}

pub async fn insert_issue(ctx: &Ctx, thread_id: i32, number: i32, status: &str) -> i32 {
    ctx.state
        .pool
        .get()
        .await
        .unwrap()
        .query_one(
            "INSERT INTO issues (thread_id, issue_number, position, status, created_at) \
         VALUES ($1, $2, $3, $4, NOW()) RETURNING id",
            &[&thread_id, &number.to_string(), &number, &status],
        )
        .await
        .unwrap()
        .get(0)
}

pub async fn insert_list(ctx: &Ctx, name: &str, mode: &str) -> i32 {
    ctx.state
        .pool
        .get()
        .await
        .unwrap()
        .query_one(
            "INSERT INTO custom_cbl_lists (user_id, name, created_at, updated_at, mode) \
         VALUES ($1, $2, NOW(), NOW(), $3) RETURNING id",
            &[&ctx.user_id, &name, &mode],
        )
        .await
        .unwrap()
        .get(0)
}

pub async fn insert_entry(ctx: &Ctx, list_id: i32, issue_id: i32, position: i32) {
    ctx.state.pool.get().await.unwrap().execute(
        "INSERT INTO custom_cbl_entries (list_id, issue_id, position, created_at, gate, skipped) \
         VALUES ($1, $2, $3, NOW(), 'none', false)",
        &[&list_id, &issue_id, &position],
    ).await.unwrap();
}

pub async fn sql_one<T>(
    ctx: &Ctx,
    sql: &str,
    params: &[&(dyn tokio_postgres::types::ToSql + Sync)],
) -> T
where
    T: tokio_postgres::types::FromSqlOwned,
{
    ctx.state
        .pool
        .get()
        .await
        .unwrap()
        .query_one(sql, params)
        .await
        .unwrap()
        .get(0)
}

