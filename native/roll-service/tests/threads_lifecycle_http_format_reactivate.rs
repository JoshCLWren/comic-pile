#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Handler-level HTTP regressions for the same-path native Thread lifecycle
//! routes (#4832 part A).
//!
//! Every test drives the mounted router against the canonical disposable
//! PostgreSQL schema and hard-fails without `RUST_ROLL_TEST_DATABASE_URL`.
//! The frozen Python handlers (`app/api/thread.py`,
//! `app/services/thread_service.py`) are the behavioral oracle.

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

/// Queue advisory-lock namespace mirrored from `queue::QUEUE_LOCK_NAMESPACE`.
const QUEUE_LOCK_NAMESPACE: i32 = 699001;
type Conn = deadpool_postgres::Object;

/// Number of sessions currently waiting on this reader's queue advisory lock.
async fn queue_lock_waiters(conn: &Conn, user_id: i32) -> i64 {
    conn.query_one(
        "SELECT count(*) FROM pg_locks
         WHERE locktype = 'advisory' AND NOT granted
           AND classid::int = $1 AND objid::int = $2",
        &[&QUEUE_LOCK_NAMESPACE, &user_id],
    )
    .await
    .unwrap()
    .get(0)
}

/// Block until at least `expected` sessions wait on the queue lock. This spins
/// on `yield_now` rather than sleeping: PostgreSQL records a lock wait the
/// moment the request issues its lock statement, so the condition is
/// guaranteed to become true and no elapsed-time window is involved. The bound
/// only fails a hung run. Matches the sibling lock-order tests in
/// `thread_issues_v1_http.rs`.
async fn wait_for_queue_lock_waiters(conn: &Conn, user_id: i32, expected: i64) {
    for _ in 0..1_000_000 {
        if queue_lock_waiters(conn, user_id).await >= expected {
            return;
        }
        tokio::task::yield_now().await;
    }
    panic!("expected {expected} queue-lock waiters");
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

/// Make a seeded thread an issue-tracked thread with `unread` issues.
async fn track(ctx: &Ctx, thread_id: i32, statuses: &[&str]) -> Vec<i32> {
    let mut ids = Vec::new();
    for (index, status) in statuses.iter().enumerate() {
        ids.push(
            seed_issue(
                ctx,
                thread_id,
                &(index + 1).to_string(),
                index as i32 + 1,
                status,
            )
            .await,
        );
    }
    let unread: Vec<i32> = statuses
        .iter()
        .zip(&ids)
        .filter(|(status, _)| **status == "unread")
        .map(|(_, id)| *id)
        .collect();
    let total = statuses.len() as i32;
    let remaining = unread.len() as i32;
    let next = unread.first().copied();
    ctx.state
        .pool
        .get()
        .await
        .unwrap()
        .execute(
            "UPDATE threads SET total_issues = $2, issues_remaining = $3,
                    next_unread_issue_id = $4, reading_progress = 'in_progress'
             WHERE id = $1",
            &[&thread_id, &total, &remaining, &next],
        )
        .await
        .unwrap();
    ids
}

async fn thread_row(ctx: &Ctx, thread_id: i32) -> Option<(String, i32, bool)> {
    ctx.state
        .pool
        .get()
        .await
        .unwrap()
        .query_opt(
            "SELECT status, queue_position, queue_position_is_manual FROM threads WHERE id = $1",
            &[&thread_id],
        )
        .await
        .unwrap()
        .map(|row| (row.get(0), row.get(1), row.get(2)))
}

async fn active_positions(ctx: &Ctx, user_id: i32) -> Vec<(i32, i32)> {
    ctx.state
        .pool
        .get()
        .await
        .unwrap()
        .query(
            "SELECT id, queue_position FROM threads
             WHERE user_id = $1 AND status = 'active' AND queue_position >= 1
             ORDER BY queue_position, id",
            &[&user_id],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| (row.get(0), row.get(1)))
        .collect()
}

fn keys(value: &Value) -> Vec<&str> {
    value
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect()
}

// ---------------------------------------------------------------------------
// auth / CSRF
// ---------------------------------------------------------------------------


async fn stored_format(ctx: &Ctx, thread: i32) -> Option<String> {
    ctx.state
        .pool
        .get()
        .await
        .unwrap()
        .query_one("SELECT format FROM threads WHERE id = $1", &[&thread])
        .await
        .unwrap()
        .get(0)
}


#[tokio::test]
async fn deprecated_format_is_accepted_and_ignored_by_create_patch_and_duplicate_check() {
    let ctx = setup("lcretired").await;
    let (status, body) = call(
        &ctx,
        "POST",
        "/api/v2/threads",
        Some(json!({"title": "Saga", "format": "Bogus", "issues_remaining": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body:?}");
    assert!(body.get("format").is_none(), "format must not be returned");
    let created = body["id"].as_i64().unwrap() as i32;
    assert_eq!(
        stored_format(&ctx, created).await.as_deref(),
        Some("Comic"),
        "an incoming format must not be stored; the column default applies"
    );

    let (status, body) = call(
        &ctx,
        "POST",
        "/api/v2/threads",
        Some(json!({"title": "Maus", "issues_remaining": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body:?}");
    assert!(body.get("format").is_none());

    let thread = seed_thread(&ctx, ctx.user_id, "Original", "active", 1, 2).await;
    let before = stored_format(&ctx, thread).await;
    let path = format!("/api/v2/threads/{thread}");
    let (status, body) = call(
        &ctx,
        "PATCH",
        &path,
        Some(json!({"title": "Changed", "format": "Digital"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["title"], "Changed");
    assert!(body.get("format").is_none());
    assert_eq!(
        stored_format(&ctx, thread).await,
        before,
        "an incoming format must leave the stored column unchanged"
    );

    let (status, body) = call(
        &ctx,
        "PATCH",
        &path,
        Some(json!({"title": "Again", "format": "Digital", "update_mask": ["title", "format"]})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["title"], "Again");
    assert_eq!(stored_format(&ctx, thread).await, before);

    let (status, body) = call(
        &ctx,
        "POST",
        "/api/v2/threads:checkDuplicates",
        Some(json!({"title": "Again", "format": "Comic"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let (status, body) = call(
        &ctx,
        "POST",
        "/api/v2/threads:checkDuplicates",
        Some(json!({"title": "Again"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
}

// ---------------------------------------------------------------------------
// POST /api/v2/threads — AIP-133 standard Create (#5702)
// ---------------------------------------------------------------------------

#[tokio::test]
async fn reactivate_rejects_bad_requests_and_foreign_threads() {
    let ctx = setup("lcreactbad").await;
    let active = seed_thread(&ctx, ctx.user_id, "Active", "active", 1, 2).await;
    let (status, body) = call(
        &ctx,
        "POST",
        "/api/v1/threads/reactivate",
        Some(json!({"thread_id": active, "issues_to_add": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body:?}");
    assert_eq!(body["detail"], format!("Thread {active} is not completed"));

    let (status, body) = call(
        &ctx,
        "POST",
        "/api/v1/threads/reactivate",
        Some(json!({"thread_id": active, "issues_to_add": 0})),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        body["errors"][0]["message"],
        "Input should be greater than 0"
    );

    let (_, _, other_id) = second_user(&ctx).await;
    let theirs = seed_thread(&ctx, other_id, "Theirs", "completed", 0, 0).await;
    let (status, _) = call(
        &ctx,
        "POST",
        "/api/v1/threads/reactivate",
        Some(json!({"thread_id": theirs, "issues_to_add": 2})),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(thread_row(&ctx, theirs).await.unwrap().0, "completed");
}

/// `generate_series` must produce exactly the requested rows, numbered and
/// positioned from 1 when the tracked thread has no prior issues.
#[tokio::test]
async fn reactivate_generates_exactly_three_numbered_rows_in_sql() {
    let ctx = setup("lcreactseries").await;
    let tracked = seed_thread(&ctx, ctx.user_id, "Tracked", "completed", 0, 0).await;
    ctx.state
        .pool
        .get()
        .await
        .unwrap()
        .execute(
            "UPDATE threads SET total_issues = 0, issues_remaining = 0,
                    next_unread_issue_id = NULL, reading_progress = 'completed'
             WHERE id = $1",
            &[&tracked],
        )
        .await
        .unwrap();

    let (status, body) = call(
        &ctx,
        "POST",
        "/api/v1/threads/reactivate",
        Some(json!({"thread_id": tracked, "issues_to_add": 3})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["total_issues"], 3);
    assert_eq!(body["issues_remaining"], 3);
    assert_eq!(body["next_unread_issue_number"], "1");

    let rows: Vec<(String, i32, String)> = ctx
        .state
        .pool
        .get()
        .await
        .unwrap()
        .query(
            "SELECT issue_number, position, status FROM issues
             WHERE thread_id = $1 ORDER BY position",
            &[&tracked],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| (row.get(0), row.get(1), row.get(2)))
        .collect();
    assert_eq!(
        rows,
        vec![
            ("1".into(), 1, "unread".into()),
            ("2".into(), 2, "unread".into()),
            ("3".into(), 3, "unread".into()),
        ],
        "generate_series must materialize exactly three correctly numbered rows"
    );
}

/// Counts above the coordinator-approved 10_000 cap are rejected by validation
/// before the handler runs: no issue rows, no queue bump, no thread mutation.
#[tokio::test]
async fn reactivate_rejects_issue_count_above_cap_without_side_effects() {
    let ctx = setup("lcreactcap").await;
    let active = seed_thread(&ctx, ctx.user_id, "Active", "active", 1, 2).await;
    let tracked = seed_thread(&ctx, ctx.user_id, "Tracked", "completed", 0, 0).await;
    track(&ctx, tracked, &["read", "unread"]).await;
    ctx.state
        .pool
        .get()
        .await
        .unwrap()
        .execute(
            "UPDATE threads SET status = 'completed', queue_position = 0, issues_remaining = 0,
                    next_unread_issue_id = NULL, reading_progress = 'completed' WHERE id = $1",
            &[&tracked],
        )
        .await
        .unwrap();

    let tracked_before = thread_row(&ctx, tracked).await.unwrap();
    let active_before = thread_row(&ctx, active).await.unwrap();
    let positions_before = active_positions(&ctx, ctx.user_id).await;
    let issues_before: Vec<(String, i32, String)> = ctx
        .state
        .pool
        .get()
        .await
        .unwrap()
        .query(
            "SELECT issue_number, position, status FROM issues
             WHERE thread_id = $1 ORDER BY position",
            &[&tracked],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| (row.get(0), row.get(1), row.get(2)))
        .collect();

    let (status, body) = call(
        &ctx,
        "POST",
        "/api/v1/threads/reactivate",
        Some(json!({"thread_id": tracked, "issues_to_add": 10001})),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body:?}");
    assert_eq!(body["detail"], "Validation failed");

    assert_eq!(thread_row(&ctx, tracked).await.unwrap(), tracked_before);
    assert_eq!(thread_row(&ctx, active).await.unwrap(), active_before);
    assert_eq!(active_positions(&ctx, ctx.user_id).await, positions_before);
    let issues_after: Vec<(String, i32, String)> = ctx
        .state
        .pool
        .get()
        .await
        .unwrap()
        .query(
            "SELECT issue_number, position, status FROM issues
             WHERE thread_id = $1 ORDER BY position",
            &[&tracked],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| (row.get(0), row.get(1), row.get(2)))
        .collect();
    assert_eq!(
        issues_after, issues_before,
        "capped request must not insert rows"
    );
}

// ---------------------------------------------------------------------------
// set-pending
// ---------------------------------------------------------------------------

