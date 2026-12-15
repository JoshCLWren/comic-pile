#![allow(clippy::unwrap_used, clippy::expect_used)]
//! HTTP regressions for the retired destructive series delete (#6742).
//!
//! Deleting a series used to remove its issues together with every reading
//! event and rating. Neither `DELETE /api/v2/threads/{id}` nor the v1 path is
//! registered any more, so the router answers before any writer can run.
//! Remove from Queue stays the safe series-level operation that keeps all
//! history.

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

/// Bounded nanosecond suffix. The auth API caps usernames at 50 characters
/// (`RegisterRequest.username`), and the full username is
/// `{prefix}-{pid}-{suffix}`; a 19-digit suffix made longer prefixes (for
/// example `thread-delete-nocascade`) exceed that limit depending on the PID
/// width. Nine digits keep every username in this file well within the bound
/// while staying unique across sequential calls.
fn unique_suffix() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos()
        % 1_000_000_000
}

struct Reader {
    token: String,
    csrf: String,
    user_id: i32,
}

async fn setup(prefix: &str) -> (Arc<AppState>, Reader, tokio::sync::MutexGuard<'static, ()>) {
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
    let reader = add_reader(&state, prefix).await;
    (state, reader, guard)
}

async fn add_reader(state: &Arc<AppState>, prefix: &str) -> Reader {
    let username = format!("{prefix}-{}-{}", std::process::id(), unique_suffix());
    let (token, csrf, user_id) = register_user(state, &username).await;
    Reader {
        token,
        csrf,
        user_id,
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

async fn send(state: &Arc<AppState>, request: Request<Body>) -> (StatusCode, Value) {
    let response = router(state.clone()).oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

fn delete(path: &str, token: &str, csrf: &str) -> Request<Body> {
    Request::builder()
        .method("DELETE")
        .uri(path)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header("x-csrf-token", csrf)
        .header(header::COOKIE, format!("csrf_token={csrf}"))
        .body(Body::empty())
        .unwrap()
}

fn post_json(path: &str, reader: &Reader, body: &Value) -> Request<Body> {
    Request::builder()
        .method("POST")
        .uri(path)
        .header(header::AUTHORIZATION, format!("Bearer {}", reader.token))
        .header("x-csrf-token", &reader.csrf)
        .header(header::COOKIE, format!("csrf_token={}", reader.csrf))
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body.to_string()))
        .unwrap()
}

/// A synthetic 24-issue series like the reported Ultimate Black Panther row:
/// 12 read issues, each with a read event and a rating event, and 12 unread.
async fn seed_series(state: &Arc<AppState>, user_id: i32, title: &str, position: i32) -> i32 {
    let conn = state.pool.get().await.unwrap();
    let thread_id: i32 = conn
        .query_one(
            "INSERT INTO threads (title, issues_remaining, total_issues, queue_position, status, \
                                  user_id, created_at) \
             VALUES ($1, 12, 24, $3, 'active', $2, NOW()) RETURNING id",
            &[&title, &user_id, &position],
        )
        .await
        .unwrap()
        .get(0);
    for number in 1..=24_i32 {
        let read = number <= 12;
        let issue_id: i32 = conn
            .query_one(
                "INSERT INTO issues (thread_id, issue_number, status, read_at, created_at, position) \
                 VALUES ($1, $2, $3, CASE WHEN $4 THEN NOW() END, NOW(), $5) RETURNING id",
                &[
                    &thread_id,
                    &number.to_string(),
                    &if read { "read" } else { "unread" },
                    &read,
                    &number,
                ],
            )
            .await
            .unwrap()
            .get(0);
        if read {
            conn.execute(
                "INSERT INTO events (type, timestamp, user_id, thread_id, issue_id, issue_number) \
                 VALUES ('read', NOW(), $1, $2, $3, $4)",
                &[&user_id, &thread_id, &issue_id, &number.to_string()],
            )
            .await
            .unwrap();
            conn.execute(
                "INSERT INTO events (type, timestamp, user_id, thread_id, issue_id, issue_number, rating) \
                 VALUES ('rate', NOW(), $1, $2, $3, $4, $5)",
                &[
                    &user_id,
                    &thread_id,
                    &issue_id,
                    &number.to_string(),
                    &(f64::from(number % 5) + 1.0),
                ],
            )
            .await
            .unwrap();
        }
    }
    thread_id
}

/// Everything the series delete used to destroy, read as one comparable value.
async fn history(state: &Arc<AppState>, thread_id: i32) -> Value {
    let conn = state.pool.get().await.unwrap();
    let thread: i64 = conn
        .query_one("SELECT count(*) FROM threads WHERE id = $1", &[&thread_id])
        .await
        .unwrap()
        .get(0);
    let issues = conn
        .query(
            "SELECT id, issue_number, status FROM issues WHERE thread_id = $1 ORDER BY position",
            &[&thread_id],
        )
        .await
        .unwrap();
    let events = conn
        .query(
            "SELECT e.id, e.type, e.issue_id, e.rating FROM events e \
             WHERE e.thread_id = $1 OR e.issue_id IN (SELECT id FROM issues WHERE thread_id = $1) \
             ORDER BY e.id",
            &[&thread_id],
        )
        .await
        .unwrap();
    json!({
        "thread": thread,
        "issues": issues.iter().map(|row| json!([
            row.get::<_, i32>(0), row.get::<_, String>(1), row.get::<_, String>(2)
        ])).collect::<Vec<_>>(),
        "events": events.iter().map(|row| json!([
            row.get::<_, i32>(0), row.get::<_, String>(1),
            row.get::<_, Option<i32>>(2), row.get::<_, Option<f64>>(3)
        ])).collect::<Vec<_>>(),
    })
}

async fn delete_audit_events(state: &Arc<AppState>, user_id: i32) -> i64 {
    state
        .pool
        .get()
        .await
        .unwrap()
        .query_one(
            "SELECT count(*) FROM events WHERE user_id = $1 AND type = 'delete'",
            &[&user_id],
        )
        .await
        .unwrap()
        .get(0)
}

#[tokio::test]
async fn series_delete_is_refused_and_keeps_all_history() {
    let (state, reader, _guard) = setup("series-delete-retired").await;
    let thread_id = seed_series(&state, reader.user_id, "Ultimate Black Panther", 1).await;
    let other_id = seed_series(&state, reader.user_id, "Black Panther", 2).await;
    let before = history(&state, thread_id).await;
    let other_before = history(&state, other_id).await;
    assert_eq!(before["issues"].as_array().unwrap().len(), 24);
    assert_eq!(before["events"].as_array().unwrap().len(), 24);

    // PATCH and POST stay on the v2 resource path, so DELETE is 405.
    let path = format!("/api/v2/threads/{thread_id}");
    let (status, body) = send(&state, delete(&path, &reader.token, &reader.csrf)).await;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED, "{body:?}");

    // The old v1 path is not mounted, so it cannot reach a writer either.
    let path = format!("/api/v1/threads/{thread_id}");
    let (status, body) = send(&state, delete(&path, &reader.token, &reader.csrf)).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body:?}");

    assert_eq!(
        history(&state, thread_id).await,
        before,
        "no history may change"
    );
    assert_eq!(history(&state, other_id).await, other_before);
    assert_eq!(delete_audit_events(&state, reader.user_id).await, 0);
}

#[tokio::test]
async fn series_delete_of_missing_or_foreign_series_changes_nothing() {
    let (state, owner, _guard) = setup("series-delete-owner").await;
    let intruder = add_reader(&state, "series-delete-intruder").await;
    let thread_id = seed_series(&state, owner.user_id, "Owner series", 1).await;
    let before = history(&state, thread_id).await;

    for path in [
        format!("/api/v2/threads/{thread_id}"),
        "/api/v2/threads/999999".to_owned(),
    ] {
        let (status, body) = send(&state, delete(&path, &intruder.token, &intruder.csrf)).await;
        assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED, "{path}: {body:?}");
    }
    assert_eq!(history(&state, thread_id).await, before);
}

#[tokio::test]
async fn remove_from_queue_keeps_issues_reads_and_ratings() {
    let (state, reader, _guard) = setup("series-remove-from-queue").await;
    let thread_id = seed_series(&state, reader.user_id, "Ultimate Black Panther", 1).await;
    let before = history(&state, thread_id).await;

    let (status, body) = send(
        &state,
        post_json(
            "/api/v2/queue-exclusions",
            &reader,
            &json!({ "thread_ids": [thread_id] }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");

    let after = history(&state, thread_id).await;
    assert_eq!(after["thread"], 1);
    assert_eq!(after["issues"], before["issues"]);
    assert_eq!(after["events"], before["events"]);
}
