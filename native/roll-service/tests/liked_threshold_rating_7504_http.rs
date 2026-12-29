#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #7504: the per-reader liked threshold drives both Roll consumers through
//! the mounted router. One rating of 3.5 on a Roll offer steps the die down
//! and moves the series to the front for a reader whose threshold is 3.0. The
//! same rating steps the die up and seats the series beyond the roll pool for
//! a reader on the 4.0 default. The two readers never affect each other.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{config::Config, router, test_support, AppState};
use serde_json::{json, Value};
use std::sync::Arc;
use tower::ServiceExt;

struct Reader {
    user_id: i32,
    token: String,
    csrf: String,
}

const SERIES: i32 = 10;
/// The picked series starts at this queue position, inside the d6 pool.
const PICKED_POSITION: i32 = 5;

async fn database() -> (Arc<AppState>, tokio::sync::MutexGuard<'static, ()>) {
    let url = test_support::database_url().await;
    let state = Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some("synthetic-liked-threshold-secret".into()),
            "RUST_ROLL_POOL_SIZE" => Some("4".into()),
            // Fixture-only budget (cf. #7068): seeding runs a debug-build
            // bcrypt hash, which can exceed production timeouts under CI load.
            "RUST_ROLL_POOL_TIMEOUT_MS" => Some("10000".into()),
            "RUST_ROLL_REQUEST_TIMEOUT_MS" => Some("30000".into()),
            _ => None,
        })
        .unwrap(),
    ));
    let guard = test_support::reset_for_test(&state).await;
    (state, guard)
}

/// A reader with `SERIES` active series at queue positions 1..=SERIES, each
/// with three unread issues. Returns the reader and the series ids in order.
async fn reader(state: &Arc<AppState>, label: &str) -> (Reader, Vec<i32>) {
    let username = format!("{label}-{}", std::process::id());
    let (token, csrf, user_id) = test_support::seeded_user::seed_user(state, &username).await;
    let client = state.pool.get().await.unwrap();
    let mut series = Vec::new();
    for position in 1..=SERIES {
        let thread_id: i32 = client
            .query_one(
                "INSERT INTO threads
                    (user_id, title, issues_remaining, queue_position,
                     total_issues, reading_progress, status, is_blocked)
                 VALUES ($1, $2, 3, $3, 3, '0%', 'active', false)
                 RETURNING id",
                &[&user_id, &format!("{label} series {position}"), &position],
            )
            .await
            .unwrap()
            .get(0);
        client
            .execute(
                "INSERT INTO issues (thread_id, position, status, issue_number, created_at)
                 SELECT $1, k, 'unread', k::text, NOW() FROM generate_series(1, 3) AS g(k)",
                &[&thread_id],
            )
            .await
            .unwrap();
        let first: i32 = client
            .query_one(
                "SELECT id FROM issues WHERE thread_id = $1 AND position = 1",
                &[&thread_id],
            )
            .await
            .unwrap()
            .get(0);
        client
            .execute(
                "UPDATE threads SET next_unread_issue_id = $1 WHERE id = $2",
                &[&first, &thread_id],
            )
            .await
            .unwrap();
        series.push(thread_id);
    }
    (
        Reader {
            user_id,
            token,
            csrf,
        },
        series,
    )
}

async fn send(
    state: &Arc<AppState>,
    reader: &Reader,
    method: &str,
    path: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let builder = Request::builder()
        .method(method)
        .uri(path)
        .header(header::AUTHORIZATION, format!("Bearer {}", reader.token))
        .header("x-csrf-token", &reader.csrf)
        .header(header::COOKIE, format!("csrf_token={}", reader.csrf));
    let request = match body {
        Some(body) => builder
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .unwrap(),
        None => builder.body(Body::empty()).unwrap(),
    };
    let response = router(state.clone()).oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

/// Pick `thread_id` as the Roll offer, then finish its offered issue at 3.5.
async fn rate_picked_offer(state: &Arc<AppState>, reader: &Reader, thread_id: i32) -> Value {
    let client = state.pool.get().await.unwrap();
    let issue_id: i32 = client
        .query_one(
            "SELECT next_unread_issue_id FROM threads WHERE id = $1",
            &[&thread_id],
        )
        .await
        .unwrap()
        .get(0);
    let die: i32 = client
        .query_one(
            "SELECT COALESCE((SELECT die_after FROM events WHERE user_id = $1 \
             AND type IN ('rate', 'snooze', 'undo', 'unsnooze', 'manual_die', 'reset_dice') \
             AND die_after IN (2, 4, 6, 8, 10, 12, 20, 30, 50, 100) \
             ORDER BY timestamp DESC, id DESC LIMIT 1), 6)",
            &[&reader.user_id],
        )
        .await
        .unwrap()
        .get(0);
    client
        .execute(
            "INSERT INTO events (type, user_id, selected_thread_id, die, result, \
             selection_method, issue_id, issue_number, timestamp) \
             VALUES ('roll', $1, $2, $3, 0, 'manual', $4, '1', NOW())",
            &[&reader.user_id, &thread_id, &die, &issue_id],
        )
        .await
        .unwrap();
    let (status, rated) = send(
        state,
        reader,
        "PATCH",
        &format!("/api/v2/issues/{issue_id}"),
        Some(json!({
            "status": "read",
            "rating": 3.5,
            "idempotency_key": format!("liked-threshold-{}-{thread_id}", reader.user_id),
            "source": "roll_offer"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "rate: {rated}");
    rated
}

async fn die(state: &Arc<AppState>, reader: &Reader) -> i64 {
    let (status, body) = send(state, reader, "GET", "/api/v2/roll/die-state", None).await;
    assert_eq!(status, StatusCode::OK, "die-state: {body}");
    body["die"].as_i64().unwrap()
}

async fn position(state: &Arc<AppState>, thread_id: i32) -> i32 {
    state
        .pool
        .get()
        .await
        .unwrap()
        .query_one(
            "SELECT queue_position FROM threads WHERE id = $1",
            &[&thread_id],
        )
        .await
        .unwrap()
        .get(0)
}

#[tokio::test]
async fn one_rating_follows_each_readers_own_liked_threshold() {
    let (state, _guard) = database().await;
    let (lenient, lenient_series) = reader(&state, "liked-lenient").await;
    let (default, default_series) = reader(&state, "liked-default").await;

    let (status, patched) = send(
        &state,
        &lenient,
        "PATCH",
        "/api/v2/users/me/preferences",
        Some(json!({"liked_threshold": 3.0})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{patched}");
    assert_eq!(patched["liked_threshold"], 3.0);
    let (status, unset) = send(
        &state,
        &default,
        "GET",
        "/api/v2/users/me/preferences",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{unset}");
    assert_eq!(
        unset["liked_threshold"], 4.0,
        "the other reader keeps the default"
    );

    assert_eq!(die(&state, &lenient).await, 6);
    assert_eq!(die(&state, &default).await, 6);
    let lenient_pick = lenient_series[(PICKED_POSITION - 1) as usize];
    let default_pick = default_series[(PICKED_POSITION - 1) as usize];
    assert_eq!(position(&state, lenient_pick).await, PICKED_POSITION);
    assert_eq!(position(&state, default_pick).await, PICKED_POSITION);

    // Threshold 3.0: 3.5 is liked. The die steps down and the series leads.
    let rated = rate_picked_offer(&state, &lenient, lenient_pick).await;
    assert_eq!(rated["die_after"], 4, "{rated}");
    assert_eq!(die(&state, &lenient).await, 4);
    assert_eq!(position(&state, lenient_pick).await, 1);

    // Default 4.0: the same 3.5 is not liked. The die steps up and the series
    // seats beyond the d8 roll pool, as before #7504.
    let rated = rate_picked_offer(&state, &default, default_pick).await;
    assert_eq!(rated["die_after"], 8, "{rated}");
    assert_eq!(die(&state, &default).await, 8);
    assert!(
        position(&state, default_pick).await > 8,
        "a below-threshold rating seats the series beyond the d8 pool"
    );

    // Neither rating moved the other reader's die.
    assert_eq!(die(&state, &lenient).await, 4);
}
