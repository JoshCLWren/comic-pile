#![allow(clippy::unwrap_used, clippy::expect_used, dead_code)]
//! Shared HTTP harness for the DB-backed `/api/v2/comicvine/*` regressions.
//! Each integration-test binary that declares `mod common;` compiles its own
//! copy, so no state leaks between binaries.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use bytes::Bytes;
use comicpile_roll_service::{
    config::Config,
    outbound::{OutboundHttp, RecordingFakeOutbound},
    router, test_support, AppState,
};
use serde_json::{json, Value};
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};
use tower::ServiceExt;

static NEXT_TEST_CLIENT: AtomicUsize = AtomicUsize::new(1);

/// `(state, bearer token, csrf token, user id, reset guard)`.
pub type Session = (
    Arc<AppState>,
    String,
    String,
    i32,
    tokio::sync::MutexGuard<'static, ()>,
);

pub fn unique_suffix() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos()
}

pub async fn setup_user(prefix: &str) -> Session {
    setup_user_with(prefix, 2, None).await
}

/// Every test holds the `reset_for_test` guard for its whole body, which
/// also serializes the process-wide `COMICVINE_API_KEY` toggled by `set_key`.
/// `pool_size` above 2 lets lock tests overlap real transactions (a 2-slot
/// pool serialized them, #4631578582).
pub async fn setup_user_with(
    prefix: &str,
    pool_size: usize,
    outbound: Option<Arc<dyn OutboundHttp>>,
) -> Session {
    let url = test_support::database_url().await;
    let mut app = test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some("synthetic-roll-routes-secret".into()),
            "RUST_ROLL_POOL_SIZE" => Some(pool_size.to_string()),
            _ => None,
        })
        .unwrap(),
    );
    if let Some(outbound) = outbound {
        app.outbound = outbound;
    }
    let state = Arc::new(app);
    let guard = test_support::reset_for_test(&state).await;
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
    let bytes = to_bytes(response.into_body(), 4 * 1024 * 1024)
        .await
        .unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

pub fn get(path: &str, token: &str, csrf: &str) -> Request<Body> {
    Request::builder()
        .method("GET")
        .uri(path)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header("x-csrf-token", csrf)
        .header(header::COOKIE, format!("csrf_token={csrf}"))
        .body(Body::empty())
        .unwrap()
}

pub fn fake(state: &Arc<AppState>) -> &RecordingFakeOutbound {
    state
        .outbound
        .as_any()
        .downcast_ref::<RecordingFakeOutbound>()
        .expect("test state uses the recording fake outbound client")
}

/// Queue one canned ComicVine envelope (`status_code: 1`) for the next call.
pub fn provider_ok(state: &Arc<AppState>, mut payload: Value) {
    payload["status_code"] = json!(1);
    payload["error"] = json!("OK");
    fake(state).push_ok(
        http::StatusCode::OK,
        http::HeaderMap::new(),
        Bytes::from(payload.to_string()),
    );
}

pub fn provider_throttled(state: &Arc<AppState>, retry_after: &str) {
    let mut headers = http::HeaderMap::new();
    headers.insert("retry-after", retry_after.parse().unwrap());
    fake(state).push_ok(http::StatusCode::TOO_MANY_REQUESTS, headers, Bytes::new());
}

pub fn set_key(present: bool) {
    if present {
        std::env::set_var("COMICVINE_API_KEY", "TESTKEY123");
    } else {
        std::env::remove_var("COMICVINE_API_KEY");
    }
}

pub type Conn = deadpool_postgres::Object;

pub async fn thread(conn: &Conn, user_id: i32, title: &str) -> i32 {
    conn.query_one(
        "INSERT INTO threads (title, issues_remaining, total_issues, queue_position, \
         status, user_id) VALUES ($1, 1, 1, 1, 'active', $2) RETURNING id",
        &[&title, &user_id],
    )
    .await
    .unwrap()
    .get(0)
}

pub async fn issue(conn: &Conn, thread_id: i32, number: &str, position: i32) -> i32 {
    conn.query_one(
        "INSERT INTO issues (thread_id, issue_number, status, created_at, position) \
         VALUES ($1, $2, 'unread', NOW(), $3) RETURNING id",
        &[&thread_id, &number, &position],
    )
    .await
    .unwrap()
    .get(0)
}

/// Seed one ComicVine identity mapping with a fixed `created_at`.
pub async fn mapping(
    conn: &Conn,
    issue_id: i32,
    comicvine_id: &str,
    status: &str,
    confidence: Option<f64>,
    created_at: &str,
) -> i32 {
    let identity: i32 = conn
        .query_one(
            "INSERT INTO external_identities \
                (provider, entity_type, external_id, external_url, metadata_json, created_at, updated_at) \
             VALUES ('comicvine', 'issue', $1, NULL, '{}'::json, now(), now()) \
             ON CONFLICT ON CONSTRAINT uq_external_identity_provider_entity \
             DO UPDATE SET updated_at = now() RETURNING id",
            &[&comicvine_id],
        )
        .await
        .unwrap()
        .get(0);
    conn.execute(
        "INSERT INTO issue_external_identity_mappings \
            (issue_id, external_identity_id, status, evidence_source, evidence_json, confidence, \
             created_at, updated_at) \
         VALUES ($1, $2, $3, 'seed', '{}'::json, $4, $5::text::timestamptz, now())",
        &[&issue_id, &identity, &status, &confidence, &created_at],
    )
    .await
    .unwrap();
    identity
}

pub async fn correction(
    conn: &Conn,
    issue_id: i32,
    user_id: i32,
    field: &str,
    created_at: &str,
    reverted: bool,
) -> i32 {
    // `name` rows carry no provider value; others echo the field name.
    let provider_value = (field != "name").then_some(field);
    let canonical = field.to_uppercase();
    conn.query_one(
        "INSERT INTO issue_metadata_corrections \
            (issue_id, field_name, provider_value, canonical_value, provenance, created_by, \
             reverted_at, created_at, updated_at) \
         VALUES ($1, $2, $3, $4, 'user_correction', $5, \
                 CASE WHEN $6 THEN now() END, $7::text::timestamptz, now()) RETURNING id",
        &[
            &issue_id,
            &field,
            &provider_value,
            &canonical,
            &user_id,
            &reverted,
            &created_at,
        ],
    )
    .await
    .unwrap()
    .get(0)
}

pub fn call(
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
        Some(body) => builder
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .unwrap(),
        None => builder.body(Body::empty()).unwrap(),
    }
}

pub type Pending = tokio::task::JoinHandle<(StatusCode, Value)>;

/// Deterministic signal that `expected` requests are blocked on the reader's
/// queue advisory lock: poll `pg_locks` for ungranted waiters on that exact
/// key. No sleeps or deadlines. A writer that skips the queue lock never
/// becomes a waiter and instead runs to completion, which fails the test
/// immediately instead of hanging it.
pub async fn wait_for_queue_lock_waiters(
    tx: &deadpool_postgres::Transaction<'_>,
    user_id: i32,
    expected: i64,
    pending: &[&Pending],
) {
    loop {
        let waiting: i64 = tx
            .query_one(
                "SELECT count(*) FROM pg_locks WHERE locktype = 'advisory' AND NOT granted \
                 AND classid = 699001 AND objid = $1::int4::oid \
                 AND database = (SELECT oid FROM pg_database WHERE datname = current_database())",
                &[&user_id],
            )
            .await
            .unwrap()
            .get(0);
        if waiting >= expected {
            return;
        }
        assert!(
            pending.iter().all(|handle| !handle.is_finished()),
            "a writer finished while the reader's queue lock was held: it never took the queue lock"
        );
        tokio::task::yield_now().await;
    }
}

pub async fn hold_queue_lock(
    conn: &mut deadpool_postgres::Object,
    user_id: i32,
) -> deadpool_postgres::Transaction<'_> {
    let tx = conn.transaction().await.unwrap();
    tx.execute(
        "SELECT pg_advisory_xact_lock($1, $2)",
        &[&699001_i32, &user_id],
    )
    .await
    .unwrap();
    tx
}

pub fn spawn_send(state: &Arc<AppState>, request: Request<Body>) -> Pending {
    let state = state.clone();
    tokio::spawn(async move { send(&state, request).await })
}

/// Holds the reader's queue advisory lock in one session and proves a request
/// is blocked on it BEFORE it takes any thread/issue row lock (lock order:
/// queue lock first, then row locks; #5398/#5419). While the request waits, a
/// second session must still be able to `FOR UPDATE NOWAIT` the issue row.
pub async fn assert_queue_lock_precedes_row_locks(
    state: &Arc<AppState>,
    user_id: i32,
    issue_id: i32,
    request: Request<Body>,
) -> (StatusCode, Value) {
    let mut holder = state.pool.get().await.unwrap();
    let tx = hold_queue_lock(&mut holder, user_id).await;
    let pending = spawn_send(state, request);
    wait_for_queue_lock_waiters(&tx, user_id, 1, &[&pending]).await;
    tx.query_one(
        "SELECT id FROM issues WHERE id = $1 FOR UPDATE NOWAIT",
        &[&issue_id],
    )
    .await
    .expect("writer took an issue row lock before the queue lock");
    tx.commit().await.unwrap();
    drop(holder);
    pending.await.unwrap()
}
