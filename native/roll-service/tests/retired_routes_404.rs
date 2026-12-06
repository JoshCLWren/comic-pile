#![allow(clippy::unwrap_used, clippy::expect_used)]
<<<<<<< HEAD
//! Retirement contracts for removed route families.
//!
//! The router must no longer register any retired route in either the mounted
//! Axum router or the Vercel ingress allowlist. Anonymous requests therefore
//! fall through to the normal 404 fallback instead of reaching a handler or
//! returning an auth error that implies the route still exists.
//!
=======
//! #6205 retirement contract for the standalone Identity Inbox.
//!
//! The router must no longer register any inbox route in either the mounted
//! Axum router or the Vercel ingress allowlist. Anonymous requests therefore
//! fall through to the normal 404 fallback instead of reaching an inbox
//! handler or returning an auth error that implies the route still exists.
>>>>>>> origin/main
//! AppState owns a lazy pool, so route matching needs no database connection.

use axum::{
    body::Body,
    http::{Request, StatusCode},
<<<<<<< HEAD
    Router,
=======
>>>>>>> origin/main
};
use comicpile_roll_service::{config::Config, router, test_support, AppState};
use std::sync::Arc;
use tower::ServiceExt;

<<<<<<< HEAD
fn retired_route_app() -> Router {
=======
#[tokio::test]
async fn retired_identity_inbox_routes_return_not_found() {
>>>>>>> origin/main
    let config = Config::from_lookup(|key| match key {
        "RUST_ROLL_DATABASE_URL" => Some("postgres://unused:unused@127.0.0.1:1/unused".into()),
        "RUST_ROLL_JWT_SECRET" => Some(test_support::TEST_JWT_SECRET.into()),
        _ => None,
    })
    .expect("retired route test config");
<<<<<<< HEAD
    router(Arc::new(
        AppState::new(config).expect("retired route test state"),
    ))
}

async fn assert_retired(app: Router, routes: &[(&str, &str)]) {
    for (method, path) in routes {
=======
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
>>>>>>> origin/main
        let response = app
            .clone()
            .oneshot(
                Request::builder()
<<<<<<< HEAD
                    .method(*method)
                    .uri(*path)
=======
                    .method(method)
                    .uri(path)
>>>>>>> origin/main
                    .body(Body::empty())
                    .expect("retired route request"),
            )
            .await
            .expect("retired route response");
        assert_eq!(response.status(), StatusCode::NOT_FOUND, "{method} {path}");
    }
}
<<<<<<< HEAD

#[tokio::test]
async fn retired_identity_inbox_routes_return_not_found() {
    assert_retired(
        retired_route_app(),
        &[
            ("GET", "/api/v2/identity-inbox"),
            ("GET", "/api/v2/identity-inbox/issue-matches?q=issue"),
            ("GET", "/api/v2/identity-inbox/1"),
            ("POST", "/api/v2/identity-inbox/1/confirmations"),
            ("POST", "/api/v2/identity-inbox/1/deferrals"),
            ("POST", "/api/v2/identity-inbox/1/rejections"),
            ("POST", "/api/v2/identity-inbox/1/skips"),
        ],
    )
    .await;
}

/// #6284: the Roll taste surface had no live inference path, so its read,
/// dismiss and verdict operations were removed rather than re-wired. None of
/// them may reappear in the mounted router or the ingress allowlist.
#[tokio::test]
async fn retired_taste_routes_return_not_found() {
    assert_retired(
        retired_route_app(),
        &[
            ("GET", "/api/v1/taste/discoveries"),
            ("POST", "/api/v1/taste/discoveries/7/dismiss"),
            ("GET", "/api/v2/users/me/tasteDiscoveries"),
            ("POST", "/api/v2/users/me/tasteDiscoveries/7:dismiss"),
            ("GET", "/api/v1/users/me/taste-signals"),
            (
                "PUT",
                "/api/v1/users/me/taste-signals/creator/jim-lee/verdict",
            ),
            ("PATCH", "/api/v2/users/me/tasteSignals/1"),
        ],
    )
    .await;
}
=======
>>>>>>> origin/main
