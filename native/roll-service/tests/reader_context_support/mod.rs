#![allow(clippy::unwrap_used, clippy::expect_used, dead_code)]
//! Shared harness for the PostgreSQL-backed reader-context HTTP suite
//! (`reader_context_http.rs`): a registered reader, authenticated requests and
//! seeded series, dependencies and ratings.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{config::Config, router, AppState};
use serde_json::{json, Value};
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};
use tower::ServiceExt;

static NEXT_TEST_CLIENT: AtomicUsize = AtomicUsize::new(1);

pub fn unique_suffix() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos()
}

pub async fn setup_user(
    prefix: &str,
) -> (
    Arc<AppState>,
    String,
    String,
    i32,
    tokio::sync::MutexGuard<'static, ()>,
) {
    let url = comicpile_roll_service::test_support::database_url().await;
    let state = Arc::new(
        AppState::new(
            Config::from_lookup(|key| match key {
                "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
                "RUST_ROLL_JWT_SECRET" => Some("synthetic-roll-routes-secret".into()),
                "RUST_ROLL_POOL_SIZE" => Some("2".into()),
                // Fixture-only budget (cf. #7068): register runs a debug-build
                // bcrypt hash inside the request budget, which can exceed the
                // production timeouts under CI parallel load.
                "RUST_ROLL_POOL_TIMEOUT_MS" => Some("10000".into()),
                "RUST_ROLL_REQUEST_TIMEOUT_MS" => Some("30000".into()),
                _ => None,
            })
            .unwrap(),
        )
        .unwrap(),
    );
    let guard = comicpile_roll_service::test_support::reset_for_test(&state).await;
    let username = format!("{prefix}-{}-{}", std::process::id(), unique_suffix());
    let (token, csrf, user_id) = register_user(&state, &username).await;
    (state, token, csrf, user_id, guard)
}

pub async fn register_user(state: &Arc<AppState>, username: &str) -> (String, String, i32) {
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
        .expect("csrf cookie")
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

pub async fn register_extra_user(state: &Arc<AppState>, prefix: &str) -> (String, String, i32) {
    let username = format!("{prefix}-{}-{}", std::process::id(), unique_suffix());
    register_user(state, &username).await
}

pub async fn send(state: &Arc<AppState>, request: Request<Body>) -> (StatusCode, Value) {
    let response = router(state.clone()).oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

pub fn authed(
    method: &str,
    path: &str,
    token: &str,
    csrf: &str,
    body: Option<Value>,
) -> Request<Body> {
    let builder = Request::builder()
        .method(method)
        .uri(path)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header("x-csrf-token", csrf)
        .header(header::COOKIE, format!("csrf_token={csrf}"));
    if let Some(body) = body {
        builder
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .unwrap()
    } else {
        builder.body(Body::empty()).unwrap()
    }
}

pub type Conn = deadpool_postgres::Object;

/// One seeded series: `(thread_id, issue_ids)` with consistent tracking counters.
pub async fn series(
    conn: &Conn,
    user_id: i32,
    title: &str,
    queue_position: i32,
    status: &str,
    issues: &[(&str, &str)],
) -> (i32, Vec<i32>) {
    let unread = issues.iter().filter(|(_, st)| *st == "unread").count() as i32;
    let thread_id: i32 = conn
        .query_one(
            "INSERT INTO threads (title, issues_remaining, queue_position, status, user_id,
                                  total_issues, reading_progress)
             VALUES ($1, $2, $3, $4, $5, $6, $7) RETURNING id",
            &[
                &title,
                &unread,
                &queue_position,
                &status,
                &user_id,
                &(issues.len() as i32),
                &if unread == 0 {
                    "completed"
                } else {
                    "in_progress"
                },
            ],
        )
        .await
        .unwrap()
        .get(0);
    let mut ids = vec![];
    for (index, (number, state)) in issues.iter().enumerate() {
        let id: i32 = conn
            .query_one(
                "INSERT INTO issues (thread_id, issue_number, status, created_at, position)
                 VALUES ($1, $2, $3, NOW(), $4) RETURNING id",
                &[&thread_id, number, state, &(index as i32 + 1)],
            )
            .await
            .unwrap()
            .get(0);
        ids.push(id);
    }
    let next: Option<i32> = issues
        .iter()
        .zip(&ids)
        .find(|((_, st), _)| *st == "unread")
        .map(|(_, id)| *id);
    conn.execute(
        "UPDATE threads SET next_unread_issue_id = $2 WHERE id = $1",
        &[&thread_id, &next],
    )
    .await
    .unwrap();
    (thread_id, ids)
}

pub async fn dependency(conn: &Conn, source: i32, target: i32, note: Option<&str>) -> i32 {
    conn.query_one(
        "INSERT INTO dependencies (created_at, source_issue_id, target_issue_id, note, origin) \
         VALUES (NOW(), $1, $2, $3, 'reader') RETURNING id",
        &[&source, &target, &note],
    )
    .await
    .unwrap()
    .get(0)
}

pub fn get(path: &str, token: &str, csrf: &str) -> Request<Body> {
    authed("GET", path, token, csrf, None)
}
