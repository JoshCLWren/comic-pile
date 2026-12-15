#![allow(clippy::unwrap_used, clippy::expect_used)]
//! DB-backed HTTP regressions for the v2 thread dependency reads (#5978).
//!
//! The mounted router serves `GET /api/v2/threads/{id}/dependencies` and
//! `GET /api/v2/threads/{id}/issueDependencies` scoped to the owning reader.
//! #5979 retired the v1 aliases; they now terminate at the native JSON 404.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{config::Config, router, test_support, AppState};
use serde_json::{json, Value};
use std::sync::Arc;
use tower::ServiceExt;

const PASSWORD: &str = "correct-horse-battery";

fn state(url: &str) -> Arc<AppState> {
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

async fn database() -> (Arc<AppState>, tokio::sync::MutexGuard<'static, ()>) {
    let url = test_support::database_url().await;
    let state = state(&url);
    let guard = test_support::reset_for_test(&state).await;
    (state, guard)
}

async fn register(state: &Arc<AppState>, username: &str) -> (String, String, i32) {
    use std::sync::atomic::{AtomicU16, Ordering};
    static NEXT_IP: AtomicU16 = AtomicU16::new(1);
    let ip = NEXT_IP.fetch_add(1, Ordering::Relaxed);
    let response = router(state.clone())
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v2/auth/register")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-forwarded-for", format!("198.51.100.{ip}"))
                .body(Body::from(
                    json!({
                        "username": username,
                        "email": format!("{username}@example.com"),
                        "password": PASSWORD,
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let csrf = response
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .find_map(|cookie| cookie.strip_prefix("csrf_token="))
        .and_then(|rest| rest.split(';').next())
        .expect("register sets a CSRF cookie")
        .to_string();
    let bytes = to_bytes(response.into_body(), 1 << 20).await.unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap();
    let token = body["access_token"].as_str().unwrap().to_string();
    let conn = state.pool.get().await.unwrap();
    let id = conn
        .query_one("SELECT id FROM users WHERE username=$1", &[&username])
        .await
        .unwrap()
        .get::<_, i32>(0);
    (token, csrf, id)
}

async fn send(state: &Arc<AppState>, auth: (&str, &str), path: &str) -> (StatusCode, Value) {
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

async fn seed(state: &Arc<AppState>, owner: i32) -> (i32, i32) {
    let conn = state.pool.get().await.unwrap();
    let mut ids = Vec::new();
    for (title, pos) in [("Alpha", 1), ("Beta", 2)] {
        let id: i32 = conn
            .query_one(
                "INSERT INTO threads (user_id, title, issues_remaining, status,
                                      queue_position, total_issues, reading_progress)
                 VALUES ($1, $2, 1, 'active', $3, 1, '0%') RETURNING id",
                &[&owner, &title, &pos],
            )
            .await
            .unwrap()
            .get(0);
        ids.push(id);
    }
    let mut issue_ids = Vec::new();
    for thread_id in &ids {
        let id: i32 = conn
            .query_one(
                "INSERT INTO issues (thread_id, issue_number, status, created_at, position)
                 VALUES ($1, '1', 'unread', now(), 1) RETURNING id",
                &[thread_id],
            )
            .await
            .unwrap()
            .get(0);
        issue_ids.push(id);
    }
    conn.execute(
        "INSERT INTO dependencies (source_issue_id, target_issue_id, origin, classification, created_at)
         VALUES ($1, $2, 'reader', 'A', now())",
        &[&issue_ids[0], &issue_ids[1]],
    )
    .await
    .unwrap();
    (ids[0], ids[1])
}

#[tokio::test]
async fn v2_thread_dependency_reads_replace_retired_v1_aliases_and_stay_owner_scoped() {
    let (state, _guard) = database().await;
    let owner = register(&state, "dep-reads-owner").await;
    let other = register(&state, "dep-reads-other").await;
    let (alpha, beta) = seed(&state, owner.2).await;
    let auth = (owner.0.as_str(), owner.1.as_str());

    let (status, v2) = send(
        &state,
        auth,
        &format!("/api/v2/threads/{alpha}/dependencies"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(v2["blocking"].as_array().unwrap().len(), 1);
    assert_eq!(v2["blocked_by"].as_array().unwrap().len(), 0);
    assert_eq!(v2["blocking"][0]["target_label"], "Beta #1");
    let (status, v1) = send(
        &state,
        auth,
        &format!("/api/v1/threads/{alpha}/dependencies"),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(v1["detail"], "Not Found");
    let (_, beta_deps) = send(
        &state,
        auth,
        &format!("/api/v2/threads/{beta}/dependencies"),
    )
    .await;
    assert_eq!(beta_deps["blocked_by"][0]["source_label"], "Alpha #1");

    let (status, issues_v2) = send(
        &state,
        auth,
        &format!("/api/v2/threads/{alpha}/issueDependencies"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(issues_v2["issues"].as_array().map(Vec::len), Some(1));
    let (status, issues_v1) = send(
        &state,
        auth,
        &format!("/api/v1/threads/{alpha}/issue-dependencies"),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(issues_v1["detail"], "Not Found");

    let foreign = (other.0.as_str(), other.1.as_str());
    for path in [
        format!("/api/v2/threads/{alpha}/dependencies"),
        format!("/api/v2/threads/{alpha}/issueDependencies"),
    ] {
        let (status, _) = send(&state, foreign, &path).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
    }
}
