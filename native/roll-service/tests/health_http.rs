#![allow(clippy::unwrap_used, clippy::expect_used)]
//! DB-backed HTTP coverage for the public health/liveness endpoint (#6765).
//!
//! The endpoint itself is database-free, but the guard requires every routed
//! native module to have a PostgreSQL-backed HTTP test so router wiring and
//! request handling stay covered by the disposable-schema harness.

use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
};
use comicpile_roll_service::{config::Config, router, test_support, AppState};
use serde_json::Value;
use std::sync::Arc;
use tower::ServiceExt;

async fn database() -> (Arc<AppState>, tokio::sync::MutexGuard<'static, ()>) {
    let url = test_support::database_url().await;
    let state = Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some(test_support::TEST_JWT_SECRET.into()),
            "RUST_ROLL_POOL_SIZE" => Some("4".into()),
            _ => None,
        })
        .unwrap(),
    ));
    let guard = test_support::reset_for_test(&state).await;
    (state, guard)
}

#[tokio::test]
async fn health_endpoint_returns_public_liveness_payload() {
    let (state, _guard) = database().await;

    let response = router(state)
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/api/v2/health")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(response.status(), StatusCode::OK);
    let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    let payload: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(payload["status"], "ok");
    assert_eq!(payload["runtime"], "rust");
    assert_eq!(payload["service"], "roll");
    assert!(payload["build"]["revision"].is_string());
    assert!(payload["process"]["os"].is_string());
}
