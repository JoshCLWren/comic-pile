#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Shared harness for the PostgreSQL-backed reader statistics HTTP suites:
//! `reader_stats_http.rs` (semantics) and `reader_stats_query_http.rs`
//! (query-string errors). Each binary declares the module with
//! `#[allow(dead_code)]` because not every suite uses every helper.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};

use chrono::{DateTime, Utc};
use comicpile_roll_service::{config::Config, router, test_support, AppState};
use serde_json::Value;
use std::sync::Arc;
use tokio::sync::MutexGuard;
use tower::ServiceExt;

pub fn state(url: &str) -> Arc<AppState> {
    Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.into()),
            "RUST_ROLL_JWT_SECRET" => Some(test_support::TEST_JWT_SECRET.into()),
            "RUST_ROLL_POOL_SIZE" => Some("4".into()),
            // Fixture-only budget (cf. #7068): register runs a debug-build
            // bcrypt hash inside the request budget, which can exceed the
            // production timeouts under CI parallel load.
            "RUST_ROLL_POOL_TIMEOUT_MS" => Some("10000".into()),
            "RUST_ROLL_REQUEST_TIMEOUT_MS" => Some("30000".into()),
            _ => None,
        })
        .unwrap(),
    ))
}

pub async fn register(state: &Arc<AppState>, username: &str) -> (String, String, i32) {
    comicpile_roll_service::test_support::seeded_user::seed_user(state, username).await
}

pub async fn send(state: &Arc<AppState>, auth: (&str, &str), path: &str) -> (StatusCode, Value) {
    let (token, csrf) = auth;
    let response = router(state.clone())
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(path)
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .header(header::COOKIE, format!("csrf_token={csrf}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 1 << 20).await.unwrap();
    let value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, value)
}

/// Disposable canonical database, reset for this test.
pub async fn database() -> (Arc<AppState>, MutexGuard<'static, ()>) {
    let url = test_support::database_url().await;
    let state = state(&url);
    let guard = test_support::reset_for_test(&state).await;
    (state, guard)
}

/// Insert one owned thread for a reader.
pub async fn insert_thread(state: &Arc<AppState>, user_id: i32, title: &str) -> i32 {
    let conn = state.pool.get().await.unwrap();
    conn.query_one(
        "INSERT INTO threads (user_id, title, issues_remaining, status,
                              queue_position, total_issues, reading_progress)
         VALUES ($1, $2, 3, 'active', 1, 10, '0%') RETURNING id",
        &[&user_id, &title],
    )
    .await
    .unwrap()
    .get::<_, i32>(0)
}

/// Insert one owned issue on a thread.
pub async fn insert_issue(state: &Arc<AppState>, thread_id: i32, issue_id: i32) {
    let conn = state.pool.get().await.unwrap();
    conn.execute(
        "INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
         VALUES ($1, $2, $3::text, 'unread', now(), $1) ON CONFLICT (id) DO NOTHING",
        &[&issue_id, &thread_id, &issue_id.to_string()],
    )
    .await
    .unwrap();
}

/// Insert one event, dual-writing the queried context keys into the typed
/// event columns so the column-based reads are fed.
#[allow(clippy::too_many_arguments)]
pub async fn insert_event(
    state: &Arc<AppState>,
    user_id: i32,
    event_type: &str,
    at: &str,
    thread_id: i32,
    issue_id: i32,
    rating: Option<f64>,
    issues_read: Option<i32>,
    context: Option<Value>,
) {
    let timestamp: DateTime<Utc> = at.parse().unwrap();
    let conn = state.pool.get().await.unwrap();
    let dice_command_key = context
        .as_ref()
        .and_then(|c| c.get("dice_command_key").and_then(Value::as_str))
        .map(String::from);
    let issue_command_key = context
        .as_ref()
        .and_then(|c| c.get("issue_command_key").and_then(Value::as_str))
        .map(String::from);
    let undone_by_snapshot_id = context
        .as_ref()
        .and_then(|c| c.get("undone_by_snapshot_id").and_then(Value::as_i64))
        .and_then(|value| i32::try_from(value).ok());
    let undo_of_issue_read_operation = context.as_ref().and_then(|c| {
        c.get("undo_of_issue_read_operation")
            .and_then(Value::as_i64)
    });
    conn.execute(
        "INSERT INTO events (user_id, type, timestamp, thread_id, issue_id,
                             issue_number, rating, issues_read, context,
                             dice_command_key, issue_command_key,
                             undone_by_snapshot_id, undo_of_issue_read_operation)
         VALUES ($1, $2, $3, $4, $5, '1', $6, $7, $8::text::json, $9, $10, $11, $12)",
        &[
            &user_id,
            &event_type,
            &timestamp,
            &thread_id,
            &issue_id,
            &rating,
            &issues_read,
            &context.map(|value| value.to_string()),
            &dice_command_key,
            &issue_command_key,
            &undone_by_snapshot_id,
            &undo_of_issue_read_operation,
        ],
    )
    .await
    .unwrap();
}

/// Read the completed-read count for one calendar day from the stats body.
pub fn reads_on(body: &Value, date: &str) -> i32 {
    body["calendar"]
        .as_array()
        .unwrap()
        .iter()
        .find(|day| day["date"] == date)
        .unwrap_or_else(|| panic!("no calendar day {date}"))["reads"]
        .as_i64()
        .unwrap() as i32
}
