#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Shared helpers for the custom-CBL HTTP regression crates
//! (`custom_cbl.rs` and siblings).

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

static NEXT_CLIENT: AtomicUsize = AtomicUsize::new(1);

pub struct Fixture {
    pub state: Arc<AppState>,
    pub token: String,
    pub csrf: String,
    pub user_id: i32,
    pub _guard: tokio::sync::MutexGuard<'static, ()>,
}

pub async fn setup() -> Fixture {
    let url = comicpile_roll_service::test_support::database_url().await;
    let state = Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => {
                Some(comicpile_roll_service::test_support::TEST_JWT_SECRET.into())
            }
            "RUST_ROLL_POOL_SIZE" => Some("2".into()),
            _ => None,
        })
        .unwrap(),
    ));
    let guard = comicpile_roll_service::test_support::reset_for_test(&state).await;

    let suffix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let username = format!("issue-search-{suffix}");
    let register_request = Request::builder()
        .method("POST")
        .uri("/api/v2/auth/register")
        .header(
            "x-forwarded-for",
            format!(
                "2001:db8::{:x}",
                NEXT_CLIENT.fetch_add(1, Ordering::Relaxed)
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
        .unwrap();
    let response = router(state.clone())
        .oneshot(register_request)
        .await
        .unwrap();
    let status = response.status();
    let csrf = response
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .find_map(|value| value.strip_prefix("csrf_token="))
        .and_then(|value| value.split(';').next())
        .unwrap()
        .to_owned();
    let bytes = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    assert_eq!(status, StatusCode::OK, "{body}");
    let token = body["access_token"].as_str().unwrap().to_owned();

    let conn = state.pool.get().await.unwrap();
    let row = conn
        .query_one("SELECT id FROM users WHERE username = $1", &[&username])
        .await
        .expect("registered user row");
    let user_id: i32 = row.get(0);

    const OTHER_USER_ID: i32 = 910001;
    let own_thread_id: i32 = 910101;
    let other_thread_id: i32 = 910102;
    let own_issue_id: i32 = 910201;
    let other_issue_id: i32 = 910202;
    conn.batch_execute(&format!(
        "INSERT INTO users (id, username, is_admin, created_at)
         VALUES ({OTHER_USER_ID}, 'issue-search-other', false, NOW());
         INSERT INTO threads
           (id, user_id, title, issues_remaining, queue_position, status,
            manual_creator_credits, is_test, is_blocked, queue_position_is_manual, created_at)
         VALUES ({own_thread_id}, {user_id}, 'Saga', 1, 1, 'active',
                 '[]'::json, false, false, false, NOW()),
                ({other_thread_id}, {OTHER_USER_ID}, 'Saga', 1, 1, 'active',
                 '[]'::json, false, false, false, NOW());
         INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
         VALUES ({own_issue_id}, {own_thread_id}, '7', 'unread', NOW(), 1),
                ({other_issue_id}, {other_thread_id}, '7', 'unread', NOW(), 1);"
    ))
    .await
    .expect("seed issue-search fixture");
    drop(conn);

    Fixture {
        state,
        token,
        csrf,
        user_id,
        _guard: guard,
    }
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

pub async fn get(state: &Arc<AppState>, token: &str, uri: &str) -> (StatusCode, Value) {
    send(
        state,
        Request::builder()
            .method("GET")
            .uri(uri)
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .body(Body::empty())
            .unwrap(),
    )
    .await
}

pub async fn post(
    state: &Arc<AppState>,
    token: &str,
    csrf: &str,
    uri: &str,
    body: Value,
) -> (StatusCode, Value) {
    send(
        state,
        Request::builder()
            .method("POST")
            .uri(uri)
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .header("x-csrf-token", csrf)
            .header(header::COOKIE, format!("csrf_token={csrf}"))
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .unwrap(),
    )
    .await
}

pub fn two_hundred_char_q() -> String {
    "a".repeat(200)
}

pub fn two_hundred_and_one_char_q() -> String {
    "a".repeat(201)
}

pub async fn put(
    state: &Arc<AppState>,
    token: &str,
    csrf: &str,
    uri: &str,
    body: Value,
) -> (StatusCode, Value) {
    send(
        state,
        Request::builder()
            .method("PUT")
            .uri(uri)
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .header("x-csrf-token", csrf)
            .header(header::COOKIE, format!("csrf_token={csrf}"))
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .unwrap(),
    )
    .await
}

/// Issue nodes of the persisted Plan document (the apply/plan-editor write path
/// still owns `nodes_json`; only adoption and release sync stopped writing it).
pub async fn plan_issue_nodes(conn: &deadpool_postgres::Client, plan_id: i32) -> Vec<Value> {
    let nodes_json: Value = conn
        .query_one(
            "SELECT nodes_json FROM continuity_plans WHERE id = $1",
            &[&plan_id],
        )
        .await
        .unwrap()
        .get(0);
    nodes_json
        .as_array()
        .unwrap()
        .iter()
        .filter(|n| n["node_type"] == "issue")
        .cloned()
        .collect()
}

pub fn plan_ref_ids(issue_nodes: &[Value]) -> std::collections::HashSet<i64> {
    issue_nodes
        .iter()
        .filter_map(|n| n["ref_id"].as_i64())
        .collect()
}
