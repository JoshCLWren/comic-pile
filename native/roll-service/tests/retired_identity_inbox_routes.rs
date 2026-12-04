#![allow(clippy::unwrap_used)]
//! #6205 retires the standalone Identity Inbox. Every former `/api/v2/identity-inbox`
//! endpoint must fall through the inner router to the ordinary Rust JSON
//! not-found instead of resurfacing as an inbox surface.

use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
};
use comicpile_roll_service::{config::Config, router, AppState};
use std::sync::Arc;
use tower::ServiceExt;

#[tokio::test]
async fn retired_identity_inbox_routes_return_404_in_inner_router() {
    let config = Config::from_lookup(|name| match name {
        "RUST_ROLL_DATABASE_URL" => Some("postgresql://localhost/unused".into()),
        "RUST_ROLL_JWT_SECRET" => Some("synthetic-secret".into()),
        _ => None,
    })
    .unwrap();
    let state = Arc::new(AppState::new(config).unwrap());
    for (method, uri) in [
        ("GET", "/api/v2/identity-inbox"),
        ("GET", "/api/v2/identity-inbox/issue-matches"),
        ("GET", "/api/v2/identity-inbox/1"),
        ("POST", "/api/v2/identity-inbox/1/confirmations"),
        ("POST", "/api/v2/identity-inbox/1/deferrals"),
        ("POST", "/api/v2/identity-inbox/1/rejections"),
        ("POST", "/api/v2/identity-inbox/1/skips"),
    ] {
        let response = router(Arc::clone(&state))
            .oneshot(
                Request::builder()
                    .method(method)
                    .uri(uri)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::NOT_FOUND, "{method} {uri}");
        let bytes = to_bytes(response.into_body(), 1024).await.unwrap();
        assert_eq!(
            String::from_utf8_lossy(&bytes),
            r#"{"detail":"Not Found"}"#,
            "{method} {uri}",
        );
    }
}
