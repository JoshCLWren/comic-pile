#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #6205 retirement contract for the standalone Identity Inbox.
//!
//! The router must no longer register any inbox route in either the mounted
//! Axum router or the Vercel ingress allowlist. Anonymous requests therefore
//! fall through to the normal 404 fallback instead of reaching an inbox
//! handler or returning an auth error that implies the route still exists.
//! AppState owns a lazy pool, so route matching needs no database connection.

use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use comicpile_roll_service::{config::Config, router, test_support, AppState};
use std::sync::Arc;
use tower::ServiceExt;

#[tokio::test]
async fn retired_identity_inbox_routes_return_not_found() {
    let config = Config::from_lookup(|key| match key {
        "RUST_ROLL_DATABASE_URL" => Some("postgres://unused:unused@127.0.0.1:1/unused".into()),
        "RUST_ROLL_JWT_SECRET" => Some(test_support::TEST_JWT_SECRET.into()),
        _ => None,
    })
    .expect("retired route test config");
    let app = router(Arc::new(
        AppState::new(config).expect("retired route test state"),
    ));

    for (method, path) in [
        ("GET", "/api/v2/identity-inbox"),
        ("GET", "/api/v2/identity-inbox/issue-matches?q=issue"),
        ("GET", "/api/v2/identity-inbox/1"),
        ("POST", "/api/v2/identity-inbox/1/confirmations"),
        ("POST", "/api/v2/identity-inbox/1/deferrals"),
        ("POST", "/api/v2/identity-inbox/1/rejections"),
        ("POST", "/api/v2/identity-inbox/1/skips"),
    ] {
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(method)
                    .uri(path)
                    .body(Body::empty())
                    .expect("retired route request"),
            )
            .await
            .expect("retired route response");
        assert_eq!(response.status(), StatusCode::NOT_FOUND, "{method} {path}");
    }
}
