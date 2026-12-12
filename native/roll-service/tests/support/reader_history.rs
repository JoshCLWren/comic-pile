//! Shared fixtures for the durable reader-history regressions (#6743).
//!
//! Test scaffolding only: unwraps may panic loudly in tests, never in handlers.

#![allow(clippy::unwrap_used, clippy::expect_used)]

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

pub fn unique_suffix() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos()
}

pub struct Ctx {
    pub state: Arc<AppState>,
    pub token: String,
    pub csrf: String,
    pub user_id: i32,
    pub _guard: tokio::sync::MutexGuard<'static, ()>,
}

pub async fn setup(prefix: &str) -> Ctx {
    let url = comicpile_roll_service::test_support::database_url().await;
    let state = Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some("synthetic-reader-history-secret".into()),
            "RUST_ROLL_POOL_SIZE" => Some("2".into()),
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
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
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
    match body {
        Some(payload) => builder
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(payload.to_string()))
            .unwrap(),
        None => builder.body(Body::empty()).unwrap(),
    }
}

pub struct SeededSeries {
    pub thread_id: i32,
    pub read_issue_ids: Vec<i32>,
    pub rating_event_ids: Vec<i32>,
}

/// A Black Panther-style synthetic series: 24 issues, 12 read with ratings and
/// 12 unread, plus one read and one rating event for every read issue.
pub async fn seed_series(
    conn: &deadpool_postgres::Object,
    user_id: i32,
    title: &str,
) -> SeededSeries {
    let thread_id: i32 = conn
        .query_one(
            "INSERT INTO threads (title, format, issues_remaining, queue_position, status, \
                 user_id, created_at, total_issues, reading_progress, is_blocked) \
             VALUES ($1, 'comic', 12, 1, 'active', $2, NOW() - interval '60 days', 24, \
                 'in_progress', false) RETURNING id",
            &[&title, &user_id],
        )
        .await
        .unwrap()
        .get(0);
    conn.execute(
        "INSERT INTO issues (thread_id, issue_number, status, read_at, created_at, position) \
         SELECT $1, n::text, \
                CASE WHEN n <= 12 THEN 'read' ELSE 'unread' END, \
                CASE WHEN n <= 12 THEN NOW() - interval '30 days' + n * interval '1 day' END, \
                NOW() - interval '60 days' + n * interval '1 day', n \
         FROM generate_series(1, 24) n",
        &[&thread_id],
    )
    .await
    .unwrap();
    conn.execute(
        "INSERT INTO events (type, timestamp, user_id, thread_id, issue_id, issue_number, issues_read) \
         SELECT 'read', i.read_at, $2, i.thread_id, i.id, i.issue_number, 1 \
         FROM issues i WHERE i.thread_id = $1 AND i.status = 'read'",
        &[&thread_id, &user_id],
    )
    .await
    .unwrap();
    conn.execute(
        "INSERT INTO events (type, timestamp, user_id, thread_id, issue_id, issue_number, rating) \
         SELECT 'rate', i.read_at + interval '1 minute', $2, i.thread_id, i.id, \
                i.issue_number, 4.0 + (i.position % 5) \
         FROM issues i WHERE i.thread_id = $1 AND i.status = 'read'",
        &[&thread_id, &user_id],
    )
    .await
    .unwrap();
    let read_issue_ids: Vec<i32> = conn
        .query(
            "SELECT id FROM issues WHERE thread_id = $1 AND status = 'read' ORDER BY id",
            &[&thread_id],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| row.get(0))
        .collect();
    let rating_event_ids: Vec<i32> = conn
        .query(
            "SELECT id FROM events WHERE thread_id = $1 AND type = 'rate' ORDER BY id",
            &[&thread_id],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| row.get(0))
        .collect();
    SeededSeries {
        thread_id,
        read_issue_ids,
        rating_event_ids,
    }
}
