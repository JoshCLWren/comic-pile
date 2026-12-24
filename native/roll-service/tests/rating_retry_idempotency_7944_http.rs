#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #7944: rating persistence under transient failure — idempotent retry.
//!
//! A rating PATCH that times out before commit, or loses its response after
//! commit, must on retry with the same idempotency key produce exactly one
//! rating event, correct die/queue effects for Roll, a correct receipt, and no
//! lost pending selection or double step.
//!
//! Requires `RUST_ROLL_TEST_DATABASE_URL` and hard-fails without it.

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

async fn database() -> (Arc<AppState>, tokio::sync::MutexGuard<'static, ()>) {
    let url = test_support::database_url().await;
    let state = Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some("synthetic-rating-retry-7944-secret".into()),
            "RUST_ROLL_POOL_SIZE" => Some("4".into()),
            "RUST_ROLL_POOL_TIMEOUT_MS" => Some("10000".into()),
            "RUST_ROLL_REQUEST_TIMEOUT_MS" => Some("30000".into()),
            _ => None,
        })
        .unwrap(),
    ));
    let guard = test_support::reset_for_test(&state).await;
    (state, guard)
}

/// One active thread with three unread issues at positions 1..=3.
async fn reader(state: &Arc<AppState>, label: &str) -> (Reader, i32) {
    let username = format!("{label}-{}", std::process::id());
    let (token, csrf, user_id) = test_support::seeded_user::seed_user(state, &username).await;
    let client = state.pool.get().await.unwrap();
    let thread_id: i32 = client
        .query_one(
            "INSERT INTO threads
                (user_id, title, issues_remaining, queue_position,
                 total_issues, reading_progress, status, is_blocked)
             VALUES ($1, $2, 3, 1, 3, '0%', 'active', false)
             RETURNING id",
            &[&user_id, &format!("{label} thread")],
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
    (
        Reader {
            user_id,
            token,
            csrf,
        },
        thread_id,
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

/// Pick issue number 1 as the Roll offer, then return its issue id.
async fn pick_offer_issue(state: &Arc<AppState>, reader: &Reader, thread_id: i32) -> i32 {
    let (status, _) = send(
        state,
        reader,
        "POST",
        &format!("/api/v1/threads/{thread_id}:setCurrentIssue"),
        Some(json!({"issue_number": "1"})),
    )
    .await;
    assert!(status.is_success(), "pick offer: {status}");
    state
        .pool
        .get()
        .await
        .unwrap()
        .query_one(
            "SELECT next_unread_issue_id FROM threads WHERE id = $1",
            &[&thread_id],
        )
        .await
        .unwrap()
        .get(0)
}

/// Rate an issue through the mounted router.
async fn rate(
    state: &Arc<AppState>,
    reader: &Reader,
    issue_id: i32,
    key: &str,
    rating: f64,
    source: Option<&str>,
) -> Value {
    let mut payload = json!({
        "status": "read",
        "rating": rating,
        "idempotency_key": key,
    });
    if let Some(s) = source {
        payload.as_object_mut().unwrap().insert("source".to_string(), json!(s));
    }
    let (status, body) = send(
        state,
        reader,
        "PATCH",
        &format!("/api/v2/issues/{issue_id}"),
        Some(payload),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "rate {key}: {status} {body}");
    body
}

/// Count `rate` events for this user and issue.
async fn rate_event_count(state: &Arc<AppState>, user_id: i32, issue_id: i32) -> i64 {
    let conn = state.pool.get().await.unwrap();
    conn.query_one(
        "SELECT count(*)::bigint FROM events
         WHERE user_id=$1 AND issue_id=$2 AND type='rate'",
        &[&user_id, &issue_id],
    )
    .await
    .unwrap()
    .get(0)
}

#[tokio::test]
async fn direct_rating_creates_exactly_one_event() {
    let (state, _guard) = database().await;
    let (reader, thread_id) = reader(&state, "direct-one-event").await;
    let issue_id = pick_offer_issue(&state, &reader, thread_id).await;

    let rated = rate(&state, &reader, issue_id, "direct-7944-one-event", 4.0, None).await;
    assert_eq!(rated["final_rating"], 4.0, "{rated}");
    assert_eq!(rated["rating_event_created"], true, "{rated}");
    assert_eq!(rated["replayed"], false, "{rated}");
    assert_eq!(rated["die_after"], Value::Null, "{rated}");

    let count = rate_event_count(&state, reader.user_id, issue_id).await;
    assert_eq!(count, 1, "exactly one rate event");
}

#[tokio::test]
async fn retry_same_idempotency_key_replays_receipt_no_duplicate_event() {
    let (state, _guard) = database().await;
    let (reader, thread_id) = reader(&state, "retry-no-dup").await;
    let issue_id = pick_offer_issue(&state, &reader, thread_id).await;

    // First attempt commits: one event created.
    let first = rate(&state, &reader, issue_id, "retry-7944-key", 4.0, None).await;
    assert_eq!(first["replayed"], false, "{first}");
    assert_eq!(first["rating_event_created"], true, "{first}");

    // Second attempt with the same key: response was lost after commit, so the
    // receipt is replayed and no new event is written. `rating_event_created`
    // reflects the original call's value because the replay returns the stored
    // receipt verbatim.
    let replay = rate(&state, &reader, issue_id, "retry-7944-key", 4.0, None).await;
    assert_eq!(replay["replayed"], true, "{replay}");
    assert_eq!(replay["final_rating"], 4.0, "{replay}");

    let count = rate_event_count(&state, reader.user_id, issue_id).await;
    assert_eq!(count, 1, "still exactly one rate event after replay");
}

#[tokio::test]
async fn roll_offer_rating_then_retry_does_not_double_step_die() {
    let (state, _guard) = database().await;
    let (reader, thread_id) = reader(&state, "roll-offer-no-double-step").await;
    let issue_id = pick_offer_issue(&state, &reader, thread_id).await;

    // First attempt: Roll offer completion steps the die once.
    let first = rate(
        &state,
        &reader,
        issue_id,
        "roll-retry-7944-key",
        3.5,
        Some("roll_offer"),
    )
    .await;
    assert_eq!(first["replayed"], false, "{first}");
    assert_eq!(first["rating_event_created"], true, "{first}");
    let first_die = first["die_after"].as_i64().unwrap();
    assert!(first_die > 0, "die_after must be set for roll_offer: {first}");

    // Second attempt with the same key: replayed, die is not stepped again.
    // `rating_event_created` reflects the original call's stored receipt.
    let replay = rate(
        &state,
        &reader,
        issue_id,
        "roll-retry-7944-key",
        3.5,
        Some("roll_offer"),
    )
    .await;
    assert_eq!(replay["replayed"], true, "{replay}");
    assert_eq!(replay["die_after"], first["die_after"], "{replay}");

    let count = rate_event_count(&state, reader.user_id, issue_id).await;
    let conn = state.pool.get().await.unwrap();
    let rows = conn.query("SELECT id, type, rating, context FROM events WHERE user_id=$1 ORDER BY id", &[&reader.user_id]).await.unwrap();
    let desc: Vec<String> = rows.iter().map(|r| format!("id={} type={} rating={:?} ctx={:?}", r.get::<_, i32>(0), r.get::<_, String>(1), r.get::<_, Option<f64>>(2), r.get::<_, Option<serde_json::Value>>(3))).collect();
    eprintln!("DEBUG roll_offer user_id={} issue_id={} rate_event_count={} events={:?}", reader.user_id, issue_id, count, desc);
    assert_eq!(count, 1, "exactly one rate event for roll offer retry");
}

#[tokio::test]
async fn retry_with_different_key_is_a_new_intent_second_event() {
    let (state, _guard) = database().await;
    let (reader, thread_id) = reader(&state, "different-key-new-intent").await;
    let issue_id = pick_offer_issue(&state, &reader, thread_id).await;

    let first = rate(&state, &reader, issue_id, "diff-key-first", 4.0, None).await;
    assert_eq!(first["replayed"], false, "{first}");

    // Same issue, different key: a distinct client intent, not a replay of the
    // first. A different rating produces a new rate event.
    let second = rate(&state, &reader, issue_id, "diff-key-second", 3.0, None).await;
    assert_eq!(second["replayed"], false, "{second}");
    assert_eq!(second["rating_event_created"], true, "{second}");
    assert_eq!(second["final_rating"], 3.0, "{second}");

    let count = rate_event_count(&state, reader.user_id, issue_id).await;
    assert_eq!(count, 2, "two distinct intents produce two events");
}
