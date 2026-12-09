#![allow(clippy::unwrap_used, clippy::expect_used)]

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{db, router, test_support, AppState};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::Arc;
use tower::ServiceExt;

static NEXT_IP: AtomicU16 = AtomicU16::new(250);

async fn database() -> (Arc<AppState>, tokio::sync::MutexGuard<'static, ()>) {
    let state = test_support::test_state(4)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let guard = test_support::reset_for_test(&state).await;
    (state, guard)
}

async fn send(state: &Arc<AppState>, request: Request<Body>) -> (StatusCode, Value, Vec<String>) {
    let response = router(state.clone()).oneshot(request).await.unwrap();
    let status = response.status();
    let cookies = response
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok().map(str::to_owned))
        .collect::<Vec<_>>();
    let body = to_bytes(response.into_body(), 65536).await.unwrap();
    let body = serde_json::from_slice(&body).unwrap_or(Value::Null);
    (status, body, cookies)
}

fn cookie_value(cookies: &[String], name: &str) -> Option<String> {
    cookies.iter().find_map(|cookie| {
        cookie
            .strip_prefix(&format!("{name}="))
            .and_then(|rest| rest.split(';').next())
            .map(str::to_owned)
    })
}

async fn register_and_login(state: &Arc<AppState>, username: &str) -> (String, String) {
    let ip = NEXT_IP.fetch_add(1, Ordering::Relaxed);
    let (status, registered, cookies) = send(
        state,
        Request::builder()
            .method("POST")
            .uri("/api/v2/auth/register")
            .header(header::CONTENT_TYPE, "application/json")
            .header("x-forwarded-for", format!("198.51.100.{ip}"))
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
    .await;
    assert_eq!(status, StatusCode::OK, "{registered}");
    let csrf = cookie_value(&cookies, "csrf_token").expect("csrf cookie");
    let token = registered["access_token"]
        .as_str()
        .expect("access token")
        .to_string();
    (token, csrf)
}

async fn authed_json(
    state: &Arc<AppState>,
    method: &str,
    uri: &str,
    token: &str,
    csrf: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut builder = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header("x-csrf-token", csrf)
        .header(header::COOKIE, format!("csrf_token={csrf}"));
    if body.is_some() {
        builder = builder.header(header::CONTENT_TYPE, "application/json");
    }
    let request = builder
        .body(body.map_or_else(Body::empty, |value| Body::from(value.to_string())))
        .unwrap();
    let (status, value, _) = send(state, request).await;
    (status, value)
}

async fn count_dependencies(state: &Arc<AppState>) -> i64 {
    let conn = db::checkout(state).await.expect("conn");
    let row = conn
        .query_one("SELECT COUNT(*) FROM dependencies", &[])
        .await
        .expect("count");
    row.get(0)
}

#[tokio::test]
async fn plan_save_edit_delete_leaves_dependencies_unchanged_6508() {
    let (state, _db) = database().await;
    let (token, csrf) = register_and_login(&state, "cp-6508").await;
    let user_id = {
        let conn = db::checkout(&state).await.unwrap();
        let row = conn
            .query_one("SELECT id FROM users WHERE username = $1", &[&"cp-6508"])
            .await
            .unwrap();
        row.get::<_, i32>(0)
    };

    // seed issues
    let conn = db::checkout(&state).await.unwrap();
    conn.batch_execute(&format!(
        "INSERT INTO threads (id, user_id, title, issues_remaining, queue_position, status)
         VALUES (965081, {user_id}, 'T1', 2, 1, 'active'), (965082, {user_id}, 'T2', 2, 2, 'active');
         INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
         VALUES (9650811, 965081, '1', 'unread', NOW(), 1), (9650821, 965082, '1', 'unread', NOW(), 1);"
    ))
    .await
    .unwrap();

    let before = count_dependencies(&state).await;

    let body = json!({
        "name": "P",
        "ordering_mode": "strict_sequential",
        "lanes": [{"id": "main", "name": "Main", "order": 0}],
        "nodes": [
            {"id": "n0", "node_type": "issue", "ref_id": 9650811, "lane_id": "main", "position": 0},
            {"id": "n1", "node_type": "issue", "ref_id": 9650821, "lane_id": "main", "position": 1}
        ]
    });
    let (status, created) = authed_json(
        &state,
        "POST",
        "/api/v2/continuity-plans/",
        &token,
        &csrf,
        Some(body),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let plan_id = created["id"].as_i64().unwrap();

    let after_create = count_dependencies(&state).await;
    assert_eq!(before, after_create);

    // edit
    let update = json!({
        "name": "P2",
        "ordering_mode": "strict_sequential",
        "lanes": [{"id": "main", "name": "Main", "order": 0}],
        "nodes": [
            {"id": "n0", "node_type": "issue", "ref_id": 9650811, "lane_id": "main", "position": 0},
            {"id": "n1", "node_type": "issue", "ref_id": 9650821, "lane_id": "main", "position": 1}
        ],
        "expected_updated_at": created["updated_at"]
    });
    let (status, updated) = authed_json(
        &state,
        "PUT",
        &format!("/api/v2/continuity-plans/{plan_id}"),
        &token,
        &csrf,
        Some(update),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{updated}");
    let after_update = count_dependencies(&state).await;
    assert_eq!(before, after_update);

    // delete
    let (status, _) = authed_json(
        &state,
        "DELETE",
        &format!("/api/v2/continuity-plans/{plan_id}"),
        &token,
        &csrf,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let after_delete = count_dependencies(&state).await;
    assert_eq!(before, after_delete);
}
