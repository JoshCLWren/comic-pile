#![allow(clippy::unwrap_used, clippy::expect_used, dead_code)]
//! Shared HTTP harness for the series-mapping integration tests.
//!
//! Keeps the registration, preview and commit helpers in one place so the
//! adoption-title tests and the #6342 fraction tests each stay under the
//! 500-line source cap without duplicating the mounted-router setup.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{router, AppState};
use serde_json::{json, Value};
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};
use tower::ServiceExt;

static NEXT_TEST_CLIENT: AtomicUsize = AtomicUsize::new(1);

pub fn unique_suffix() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos()
}

/// Register through the mounted route so the reader, token and CSRF cookie are
/// the real ones the preview handler validates.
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

/// Posts a Queue bootstrap preview through the mounted router, mirroring
/// `useQueueSeriesMapping`.
pub async fn preview_full(
    state: &Arc<AppState>,
    token: &str,
    csrf: &str,
    external_id: &str,
    origin_issue_id: i32,
) -> Value {
    let response = router(state.clone())
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v2/seriesMappings:preview")
                .header(header::AUTHORIZATION, format!("Bearer {}", token))
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-csrf-token", csrf)
                .header(header::COOKIE, format!("csrf_token={}", csrf))
                .body(Body::from(
                    json!({
                        "origin_issue_id": origin_issue_id,
                        "provider": "comicvine",
                        "provider_series_external_id": external_id,
                        "scope_mode": "queue_thread_bootstrap",
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    assert_eq!(status, StatusCode::OK, "{body}");
    body
}

/// Commits a preview through the mounted commit handler.
pub async fn commit_preview(
    state: &Arc<AppState>,
    token: &str,
    csrf: &str,
    preview_token: &str,
    idempotency_key: &str,
    approved_row_ids: Vec<String>,
) {
    let response = router(state.clone())
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v2/series-mapping-commits")
                .header(header::AUTHORIZATION, format!("Bearer {}", token))
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-csrf-token", csrf)
                .header(header::COOKIE, format!("csrf_token={}", csrf))
                .body(Body::from(
                    json!({
                        "preview_token": preview_token,
                        "idempotency_key": idempotency_key,
                        "approved_row_ids": approved_row_ids,
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    assert_eq!(status, StatusCode::OK, "commit must succeed: {body}");
    assert_eq!(body["series_mapping"]["status"], "confirmed", "{body}");
}
