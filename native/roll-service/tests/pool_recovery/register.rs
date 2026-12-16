//! Retrying registration helper for the pool-recovery fixtures.
//!
//! Split out of `pool_recovery.rs`, which is under a file-size ratchet.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{router, AppState};
use serde_json::{json, Value};
use std::sync::{
    atomic::{AtomicU16, Ordering},
    Arc,
};
use tower::ServiceExt;

use super::{user_id, PASSWORD};

/// Fail-fast bound for retrying transient registration setup failures.
const REGISTER_RETRY_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

/// Register through the real mounted router and return the bearer token, the
/// double-submit CSRF token and the database identity.
pub(super) async fn register(state: &Arc<AppState>, username: &str) -> (String, String, i32) {
    static NEXT_IP: AtomicU16 = AtomicU16::new(1);
    let ip = NEXT_IP.fetch_add(1, Ordering::Relaxed);
    let payload = json!({
        "username": username,
        "email": format!("{username}@example.com"),
        "password": PASSWORD
    })
    .to_string();
    // Registration is setup, not the recovery behavior under test, but it
    // runs a debug-build bcrypt hash (cost 12) inside the request budget.
    // Under cargo-nextest's parallel load (CI shard: --test-threads 8 on a
    // small runner) that hash plus the database phases exceeded this
    // fixture's original 5s request budget and register failed with
    // 503 "Request timed out" before the terminated-backend flow even
    // started (PR #7054 shard 3; same family as #7068). The fixture's
    // direct state now carries a 30s request budget, and a transient
    // failure (503 checkout refusal / request timeout, or a 500 from a
    // statement rejected mid-churn) is retried until the
    // REGISTER_RETRY_TIMEOUT deadline instead of a fixed three attempts.
    // A retry cannot false-pass: if the first attempt already created the
    // user, the retry returns UsernameExists and the assertion below
    // still fails.
    let deadline = std::time::Instant::now() + REGISTER_RETRY_TIMEOUT;
    let response = loop {
        let candidate = router(state.clone())
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v2/auth/register")
                    .header(header::CONTENT_TYPE, "application/json")
                    .header("x-forwarded-for", format!("198.51.100.{ip}"))
                    .body(Body::from(payload.clone()))
                    .unwrap(),
            )
            .await
            .unwrap();
        let transient = matches!(
            candidate.status(),
            StatusCode::SERVICE_UNAVAILABLE | StatusCode::INTERNAL_SERVER_ERROR
        );
        if !transient || std::time::Instant::now() >= deadline {
            break candidate;
        }
        // The next attempt re-observes the register outcome; yield only
        // between attempts (each attempt already runs the request budget
        // and its bcrypt hash before touching the pool).
        tokio::task::yield_now().await;
    };
    let (parts, body) = response.into_parts();
    let status = parts.status;
    let body = to_bytes(body, 65536).await.unwrap();
    assert_eq!(
        status,
        StatusCode::OK,
        "register failed: {}",
        String::from_utf8_lossy(&body)
    );
    let csrf = parts
        .headers
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .find_map(|cookie| cookie.strip_prefix("csrf_token="))
        .and_then(|rest| rest.split(';').next())
        .expect("register sets a CSRF cookie")
        .to_string();
    let value: Value = serde_json::from_slice(&body).unwrap();
    let token = value["access_token"]
        .as_str()
        .expect("register returns an access token")
        .to_string();
    (token, csrf, user_id(state, username).await)
}
