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
    // Parallel test binaries churn their disposable databases (template
    // builds, clones and resets) while this fixture registers its reader.
    // A checkout refusal surfaces as a transient 503, and a statement the
    // server rejects mid-churn (for example a not-yet-present relation)
    // surfaces as a 500; registration is setup, not the recovery behavior
    // under test, so retry both before failing the test. A retry cannot
    // false-pass: if the first attempt already created the user, the retry
    // returns UsernameExists and the assertion below still fails.
    let mut response = None;
    for attempt in 0..3 {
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
        response = Some(candidate);
        if !transient || attempt == 2 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
    }
    let response = response.expect("registration always returns a response");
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
    let body = to_bytes(response.into_body(), 65536).await.unwrap();
    let value: Value = serde_json::from_slice(&body).unwrap();
    let token = value["access_token"]
        .as_str()
        .expect("register returns an access token")
        .to_string();
    (token, csrf, user_id(state, username).await)
}
