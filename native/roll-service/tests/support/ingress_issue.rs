//! Shared issue fixtures for the consolidated ingress regressions, on the
//! migrated test database.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::ingress_support::{app, TEST_ROLL_STATE};
use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{config::Config, AppState};
use serde_json::Value;
use std::sync::Arc;
use tower::Service;

const JWT_SECRET: &str = "synthetic-ingress-issue-secret";

/// A migrated, emptied test database. Hold the guard for the whole test: it
/// keeps sibling tests in the same process off the shared rows.
pub async fn issue_test_state() -> (Arc<AppState>, tokio::sync::MutexGuard<'static, ()>) {
    let state = test_state(&comicpile_roll_service::test_support::database_url().await);
    let guard = comicpile_roll_service::test_support::reset_for_test(&state).await;
    (state, guard)
}

fn test_state(url: &str) -> Arc<AppState> {
    Arc::new(
        AppState::new(
            Config::from_lookup(|key| match key {
                "RUST_ROLL_DATABASE_URL" => Some(url.into()),
                "RUST_ROLL_JWT_SECRET" => Some(JWT_SECRET.into()),
                "RUST_ROLL_POOL_SIZE" => Some("2".into()),
                // Fixture-only budget (cf. #7068): register runs a debug-build
                // bcrypt hash inside the request budget, which can exceed the
                // production timeouts under CI parallel load.
                "RUST_ROLL_POOL_TIMEOUT_MS" => Some("10000".into()),
                "RUST_ROLL_REQUEST_TIMEOUT_MS" => Some("30000".into()),
                _ => None,
            })
            .expect("ingress test config"),
        )
        .expect("ingress test state"),
    )
}

pub async fn call_app(request: Request<Body>) -> (StatusCode, Value, Vec<String>, String) {
    let mut router = app();
    let response = router.call(request).await.expect("native response");
    let status = response.status();
    let cookies = response
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok().map(str::to_owned))
        .collect::<Vec<_>>();
    let body = to_bytes(response.into_body(), 1024 * 1024)
        .await
        .expect("response body");
    let text = String::from_utf8_lossy(&body).into_owned();
    let json = serde_json::from_slice(&body).unwrap_or(Value::Null);
    (status, json, cookies, text)
}

pub fn csrf_from(cookies: &[String]) -> String {
    cookies
        .iter()
        .find_map(|cookie| {
            cookie
                .split(';')
                .next()
                .and_then(|part| part.strip_prefix("csrf_token="))
                .map(str::to_owned)
        })
        .expect("csrf cookie")
}

pub fn assert_not_path_extraction_500(status: StatusCode, body: &str) {
    assert!(
        !(status == StatusCode::INTERNAL_SERVER_ERROR
            && body.contains("Wrong number of path arguments")),
        "numeric queue-entry ids must not fail Path extraction: {body}"
    );
}

/// Register through the consolidated ingress and seed one owned issue.
pub async fn registered_session(
    username: &str,
    ip: &str,
    thread: i32,
    issue: i32,
) -> (String, String) {
    let (status, body, cookies, text) = call_app(
        Request::builder()
            .method("POST")
            .uri("/api/v2/auth/register")
            .header(header::CONTENT_TYPE, "application/json")
            .header("x-forwarded-for", ip)
            .body(Body::from(
                serde_json::json!({
                    "username": username,
                    "email": format!("{username}@example.com"),
                    "password": "correct-horse-battery"
                })
                .to_string(),
            ))
            .expect("register request"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{text}");
    let access = body["access_token"]
        .as_str()
        .expect("access token")
        .to_owned();
    let csrf = csrf_from(&cookies);
    let connection = TEST_ROLL_STATE
        .try_with(Clone::clone)
        .expect("test state")
        .pool
        .get()
        .await
        .expect("seed connection");
    let user_id: i32 = connection
        .query_one("SELECT id FROM users WHERE username = $1", &[&username])
        .await
        .expect("registered user")
        .get(0);
    connection
        .execute(
            "INSERT INTO threads (
                 id, user_id, title, status, issues_remaining, total_issues,
                 next_unread_issue_id, reading_progress, last_rating,
                 queue_position, queue_position_is_manual, is_blocked
             ) VALUES ($1, $2, 'Ingress run', 'active', 1, 1, NULL, 'in_progress',
                       NULL, 1, false, false)",
            &[&thread, &user_id],
        )
        .await
        .expect("seed thread");
    connection
        .execute(
            "INSERT INTO issues (id, thread_id, issue_number, status, position, created_at)
             VALUES ($1, $2, '1', 'unread', 1, NOW())",
            &[&issue, &thread],
        )
        .await
        .expect("seed issue");
    connection
        .execute(
            "UPDATE threads SET next_unread_issue_id = $1 WHERE id = $2",
            &[&issue, &thread],
        )
        .await
        .expect("point thread at its next issue");
    (access, csrf)
}

pub fn authed(method: &str, uri: &str, access: &str, csrf: &str, body: &str) -> Request<Body> {
    Request::builder()
        .method(method)
        .uri(uri)
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::AUTHORIZATION, format!("Bearer {access}"))
        .header(header::COOKIE, format!("csrf_token={csrf}"))
        .header("x-csrf-token", csrf)
        .body(Body::from(body.to_owned()))
        .expect("authed request")
}
