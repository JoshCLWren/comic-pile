#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Handler-level HTTP regressions for the canonical v2 thread eligibility
//! surface (#5976): the singleton eligibility read and the batch
//! `threads:explainEligibility` action.
//!
//! Exercises auth, ownership scoping, request ordering, de-duplication and
//! cycle handling through the mounted router against the canonical disposable
//! PostgreSQL schema. Requires `RUST_ROLL_TEST_DATABASE_URL` and hard-fails
//! without it.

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

async fn setup_user(
    prefix: &str,
) -> (
    Arc<AppState>,
    String,
    String,
    i32,
    tokio::sync::MutexGuard<'static, ()>,
) {
    let url = comicpile_roll_service::test_support::database_url().await;
    let state = Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some("synthetic-thread-eligibility-secret".into()),
            "RUST_ROLL_POOL_SIZE" => Some("2".into()),
            _ => None,
        })
        .unwrap(),
    ));
    let guard = comicpile_roll_service::test_support::reset_for_test(&state).await;
    let username = format!("{prefix}-{}-{}", std::process::id(), unique_suffix());
    let (token, csrf, user_id) = register_user(&state, &username).await;
    (state, token, csrf, user_id, guard)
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

async fn register_extra_user(state: &Arc<AppState>, prefix: &str) -> (String, String, i32) {
    let username = format!("{prefix}-{}-{}", std::process::id(), unique_suffix());
    register_user(state, &username).await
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

fn authed(method: &str, path: &str, token: &str, csrf: &str, body: Option<Value>) -> Request<Body> {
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

type Conn = deadpool_postgres::Object;

async fn thread(conn: &Conn, user_id: i32, title: &str) -> i32 {
    conn.query_one(
        "INSERT INTO threads (title, issues_remaining, queue_position, status, user_id) \
         VALUES ($1, 0, 1, 'active', $2) RETURNING id",
        &[&title, &user_id],
    )
    .await
    .unwrap()
    .get(0)
}

async fn issue(conn: &Conn, thread_id: i32, number: &str, position: i32, status: &str) -> i32 {
    conn.query_one(
        "INSERT INTO issues (thread_id, issue_number, status, created_at, position) \
         VALUES ($1, $2, $3, NOW(), $4) RETURNING id",
        &[&thread_id, &number, &status, &position],
    )
    .await
    .unwrap()
    .get(0)
}

async fn frontier(conn: &Conn, thread_id: i32, issue_id: i32) {
    conn.execute(
        "UPDATE threads SET next_unread_issue_id = $2 WHERE id = $1",
        &[&thread_id, &issue_id],
    )
    .await
    .unwrap();
}

async fn dependency(conn: &Conn, source: i32, target: i32, note: Option<&str>) -> i32 {
    conn.query_one(
        "INSERT INTO dependencies (created_at, source_issue_id, target_issue_id, note, origin) \
         VALUES (NOW(), $1, $2, $3, 'reader') RETURNING id",
        &[&source, &target, &note],
    )
    .await
    .unwrap()
    .get(0)
}

fn get(path: &str, token: &str, csrf: &str) -> Request<Body> {
    authed("GET", path, token, csrf, None)
}

fn post(path: &str, token: &str, csrf: &str, body: Option<Value>) -> Request<Body> {
    authed("POST", path, token, csrf, body)
}

#[tokio::test]
async fn v2_eligibility_operations_require_authentication() {
    let (state, _token, _csrf, _user_id, _guard) = setup_user("tord-elig-auth").await;
    for (method, path) in [
        ("GET", "/api/v2/threads/1/eligibility"),
        ("POST", "/api/v2/threads:explainEligibility"),
    ] {
        let (status, body) = send(
            &state,
            Request::builder()
                .method(method)
                .uri(path)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(json!({"thread_ids": [1]}).to_string()))
                .unwrap(),
        )
        .await;
        assert_eq!(
            status,
            StatusCode::UNAUTHORIZED,
            "{method} {path}: {body:?}"
        );
    }
}

#[tokio::test]
async fn v2_eligibility_returns_canonical_blocked_state_for_owned_thread() {
    let (state, token, csrf, user_id, _guard) = setup_user("tord-v2-elig").await;
    let (token2, csrf2, user2) = register_extra_user(&state, "tord-v2-elig2").await;
    let conn = state.pool.get().await.unwrap();
    let blocked = thread(&conn, user_id, "Blocked Series").await;
    let blocker = thread(&conn, user_id, "Blocker Series").await;
    let blocked_issue = issue(&conn, blocked, "5", 1, "unread").await;
    let blocker_issue = issue(&conn, blocker, "12", 1, "unread").await;
    frontier(&conn, blocked, blocked_issue).await;
    frontier(&conn, blocker, blocker_issue).await;
    dependency(&conn, blocker_issue, blocked_issue, None).await;
    let foreign = thread(&conn, user2, "Foreign Series").await;

    let (status, body) = send(
        &state,
        get(
            &format!("/api/v2/threads/{blocked}/eligibility"),
            &token,
            &csrf,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(
        body,
        json!({
            "is_blocked": true,
            "blocking_reasons": ["Reader prerequisite: waiting on Blocker Series #12"],
            "blocking_dependencies": [{
                "thread_id": blocker,
                "thread_title": "Blocker Series",
                "issue_number": "12",
                "label": "Reader prerequisite: waiting on Blocker Series #12",
                "issue_id": blocker_issue
            }]
        })
    );

    for id in [999_999, foreign] {
        let (status, body) = send(
            &state,
            get(&format!("/api/v2/threads/{id}/eligibility"), &token, &csrf),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{body:?}");
        assert_eq!(body["detail"], format!("Thread {id} not found"));
    }

    let (status, _) = send(
        &state,
        get(
            &format!("/api/v2/threads/{blocked}/eligibility"),
            &token2,
            &csrf2,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn v2_eligibility_treats_historical_cbl_order_rows_as_inert() {
    // Ported from the retired v1 `:getBlockingInfo` transport when #5979
    // removed it: the canonical v2 eligibility read must keep the same
    // reading-graph semantics, not just the same DTO.
    let (state, token, csrf, user_id, _guard) = setup_user("tord-v2-inert").await;
    let conn = state.pool.get().await.unwrap();
    let blocked = thread(&conn, user_id, "Blocked Series").await;
    let blocker = thread(&conn, user_id, "Blocker Series").await;
    let free = thread(&conn, user_id, "Free Series").await;
    let blocked_issue = issue(&conn, blocked, "5", 1, "unread").await;
    let blocker_issue = issue(&conn, blocker, "12", 1, "unread").await;
    let free_issue = issue(&conn, free, "1", 1, "unread").await;
    frontier(&conn, blocked, blocked_issue).await;
    frontier(&conn, blocker, blocker_issue).await;
    frontier(&conn, free, free_issue).await;
    dependency(&conn, blocker_issue, blocked_issue, None).await;
    // Historical converted cbl-order rows are inert and a read source is
    // satisfied.
    let inert_source = issue(&conn, free, "2", 2, "unread").await;
    let inert = dependency(&conn, inert_source, blocked_issue, Some("cbl-order:legacy")).await;
    conn.execute(
        "UPDATE dependencies SET origin = NULL WHERE id = $1",
        &[&inert],
    )
    .await
    .unwrap();

    let (status, body) = send(
        &state,
        get(
            &format!("/api/v2/threads/{blocked}/eligibility"),
            &token,
            &csrf,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(
        body,
        json!({
            "is_blocked": true,
            "blocking_reasons": ["Reader prerequisite: waiting on Blocker Series #12"],
            "blocking_dependencies": [{
                "thread_id": blocker,
                "thread_title": "Blocker Series",
                "issue_number": "12",
                "label": "Reader prerequisite: waiting on Blocker Series #12",
                "issue_id": blocker_issue
            }]
        })
    );

    let (status, body) = send(
        &state,
        get(
            &format!("/api/v2/threads/{free}/eligibility"),
            &token,
            &csrf,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(
        body,
        json!({"is_blocked": false, "blocking_reasons": [], "blocking_dependencies": []})
    );
}

#[tokio::test]
async fn v2_explain_eligibility_preserves_order_handles_ownership_and_cycles() {
    let (state, token, csrf, user_id, _guard) = setup_user("tord-v2-batch").await;
    let (_token2, _csrf2, user2) = register_extra_user(&state, "tord-v2-batch2").await;
    let conn = state.pool.get().await.unwrap();
    let a = thread(&conn, user_id, "Alpha").await;
    let b = thread(&conn, user_id, "Beta").await;
    let healthy = thread(&conn, user_id, "Healthy").await;
    let a1 = issue(&conn, a, "1", 1, "unread").await;
    let a2 = issue(&conn, a, "2", 2, "unread").await;
    let b1 = issue(&conn, b, "1", 1, "unread").await;
    let h1 = issue(&conn, healthy, "1", 1, "unread").await;
    frontier(&conn, a, a1).await;
    frontier(&conn, b, b1).await;
    frontier(&conn, healthy, h1).await;
    dependency(&conn, a2, b1, None).await;
    dependency(&conn, b1, a1, None).await;
    let foreign = thread(&conn, user2, "Foreign").await;

    let path = "/api/v2/threads:explainEligibility";
    let request = json!({"thread_ids": [b, a, b, foreign, 999_999]});
    let response = router(state.clone())
        .oneshot(post(path, &token, &csrf, Some(request.clone())))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let bytes = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
    let text = String::from_utf8(bytes.to_vec()).unwrap();
    let body: Value = serde_json::from_str(&text).unwrap();
    let threads = body["threads"].as_object().unwrap();
    assert!(threads.contains_key(&b.to_string()));
    assert!(threads.contains_key(&a.to_string()));
    assert!(!threads.contains_key(&foreign.to_string()));
    assert!(!threads.contains_key("999999"));
    assert_eq!(threads.len(), 2, "{text}");
    // `serde_json::Value` sorts object keys, so assert the serialized order on
    // the wire instead: request order is `[b, a, b, ...]`.
    let b_key = format!("\"{b}\":");
    let a_key = format!("\"{a}\":");
    let b_at = text.find(&b_key).expect("first requested thread present");
    let a_at = text.find(&a_key).expect("second requested thread present");
    assert!(b_at < a_at, "request order not preserved: {text}");
    assert_eq!(body["threads"][a.to_string()]["is_blocked"], true, "{text}");
    assert_eq!(
        body["threads"][a.to_string()]["blocking_reasons"],
        json!([
            "Reading constraint cycle: waiting on Alpha #1",
            "Reading constraint cycle: waiting on Alpha #2"
        ]),
        "{text}"
    );
    assert_eq!(body["threads"][b.to_string()]["is_blocked"], true, "{text}");

    let (status, body) = send(
        &state,
        post(path, &token, &csrf, Some(json!({"thread_ids": [healthy]}))),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["threads"][healthy.to_string()]["is_blocked"], false);

    for payload in [
        json!({"thread_ids": []}),
        json!({}),
        json!({"thread_ids": ["x"]}),
        json!({"thread_ids": (1..=501).collect::<Vec<i32>>()}),
    ] {
        let (status, body) = send(&state, post(path, &token, &csrf, Some(payload))).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body:?}");
    }
}
