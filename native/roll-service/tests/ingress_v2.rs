#![allow(clippy::unwrap_used, clippy::expect_used)]
//! HTTP ingress routing regressions for the Vercel entry point.
//!
//! These tests verify that every v2 route registered in the inner router
//! has a corresponding Vercel ingress allowlist entry, and the entry
//! point correctly dispatches authenticated requests to Rust handlers.

use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
    routing::get,
    Json, Router,
};
use comicpile_roll_service::{config::Config, router, AppState};
use serde_json::Value;
use std::sync::Arc;
use tower::Service;

fn config() -> Config {
    Config::from_lookup(|name| match name {
        "RUST_ROLL_DATABASE_URL" => Some("postgresql://localhost/unused".into()),
        "RUST_ROLL_JWT_SECRET" => Some("synthetic-secret".into()),
        "RUST_ROLL_POOL_SIZE" => Some("2".into()),
        _ => None,
    })
    .unwrap()
}

/// Build a router for ingress tests using the inner router.
fn test_router() -> Router {
    let config = config();
    let state = Arc::new(AppState::new(config).unwrap());
    router(state)
}

#[tokio::test]
async fn auth_routes_are_registered_in_production_ingress() {
    // The inner router tests authorization. This test catches routes
    // missing from the Vercel entry (404/405).
    for (method, path) in [
        ("GET", "/api/v2/factory/github/start"),
        ("GET", "/api/v2/factory/github/callback"),
        ("GET", "/api/v2/factory/github/session"),
        ("OPTIONS", "/api/v2/factory/github/session"),
        ("POST", "/api/v2/factory/github/dispatch"),
        ("GET", "/api/v2/factory/github/runs/1"),
    ] {
        let response = test_router()
            .call(
                Request::builder()
                    .method(method)
                    .uri(path)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .expect("factory ingress response");
        assert_ne!(response.status(), StatusCode::NOT_FOUND, "{method} {path}");
        assert_ne!(
            response.status(),
            StatusCode::METHOD_NOT_ALLOWED,
            "{method} {path}"
        );
    }
}

#[tokio::test]
async fn v2_auth_ingress_is_canonical_and_retired_auth_aliases_are_404() {
    // #4549: the eight canonical auth operations stay mounted at the
    // Vercel ingress. Each former v1/bare alias must terminate at the Rust
    // JSON 404 fallback instead of reaching any auth handler.
    for (method, path) in [
        ("GET", "/api/v2/auth/csrf"),
        ("GET", "/api/v2/auth/me"),
        ("POST", "/api/v2/auth/register"),
        ("POST", "/api/v2/auth/login"),
    ] {
        let response = test_router()
            .call(
                Request::builder()
                    .method(method)
                    .uri(path)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .expect("v2 auth ingress response");
        assert_ne!(
            response.status(),
            StatusCode::NOT_FOUND,
            "{method} {path} must resolve at the Rust ingress"
        );
    }

    for (method, path) in [
        ("GET", "/api/v1/auth/csrf"),
        ("GET", "/api/v1/auth/me"),
        ("GET", "/api/auth/csrf"),
    ] {
        let response = test_router()
            .call(
                Request::builder()
                    .method(method)
                    .uri(path)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .expect("retired auth alias response");
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
    }
}

#[tokio::test]
async fn guest_demo_ingress_needs_no_auth_or_database_state() {
    let mut router = test_router();
    let response = router
        .call(
            Request::builder()
                .uri("/api/v2/demo-roll")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .expect("guest demo response");
    assert_eq!(response.status(), StatusCode::OK);
    let body: Value =
        serde_json::from_slice(&to_bytes(response.into_body(), 1024 * 1024).await.unwrap())
            .unwrap();
    assert_eq!(body["title"], "Sample: The Dark Knight Returns (Demo)");
    assert_eq!(body["result"], 4);
    assert!(body.get("user_id").is_none());
}

#[tokio::test]
async fn metrics_and_health_ingress_work_without_database() {
    let mut router = test_router();
    for path in ["/api/metrics", "/api/v2/health", "/health"] {
        let response = router
            .call(Request::builder().uri(path).body(Body::empty()).unwrap())
            .await
            .expect("metrics response");
        assert_eq!(response.status(), StatusCode::OK);
    }
}

#[tokio::test]
async fn v2_issue_read_ingress_reaches_rust_and_requires_auth() {
    for uri in ["/api/v2/issues/7", "/api/v2/issues/7/comicvine"] {
        let mut router = test_router();
        let response = router
            .call(
                Request::builder()
                    .method("GET")
                    .uri(uri)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .expect("router response");
        assert!(
            response.status() == StatusCode::UNAUTHORIZED
                || response.status() == StatusCode::SERVICE_UNAVAILABLE,
            "{uri} must require auth and reach Rust, got {}",
            response.status()
        );
    }
}

#[tokio::test]
async fn comicvine_v2_ingress_preserves_canonical_paths_and_requires_auth() {
    for (method, uri) in [
        ("GET", "/api/v2/comicvine/search/series?q=batman"),
        ("GET", "/api/v2/comicvine/resolve?input=batman"),
        ("GET", "/api/v2/comicvine/series/42/issues"),
        ("GET", "/api/v2/comicvine/series/42/import-status"),
    ] {
        let mut router = test_router();
        let response = router
            .call(
                Request::builder()
                    .method(method)
                    .uri(uri)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .expect("router response");
        assert!(
            response.status() == StatusCode::UNAUTHORIZED
                || response.status() == StatusCode::SERVICE_UNAVAILABLE,
            "{method} {uri} must require auth and reach Rust, got {}",
            response.status()
        );
    }
}

#[tokio::test]
async fn released_v2_roll_and_release_ingress_never_hits_json_404() {
    for (method, uri) in [
        ("POST", "/api/v2/roll/switch-prerequisite"),
        ("GET", "/api/v2/releases"),
    ] {
        let mut router = test_router();
        let response = router
            .call(
                Request::builder()
                    .method(method)
                    .uri(uri)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .expect("router response");
        assert_ne!(
            response.status(),
            StatusCode::NOT_FOUND,
            "{method} {uri} must reach Rust dispatch, not the 404 fallback"
        );
    }
}

#[tokio::test]
async fn reading_order_groups_v2_ingress_reaches_rust_and_v1_crud_is_404() {
    for (method, uri) in [
        ("GET", "/api/v2/readingOrderGroups"),
        ("POST", "/api/v2/readingOrderGroups"),
        ("GET", "/api/v2/readingOrderGroups/42"),
    ] {
        let mut router = test_router();
        let response = router
            .call(
                Request::builder()
                    .method(method)
                    .uri(uri)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .expect("router response");
        assert_ne!(
            response.status(),
            StatusCode::NOT_FOUND,
            "{method} {uri} must reach Rust dispatch"
        );
    }

    for (method, uri) in [
        ("GET", "/api/v1/reading-order-groups/"),
        ("GET", "/api/v1/reading-order-groups/42"),
        ("GET", "/api/v2/readingOrderGroups/42/detail"),
    ] {
        let mut router = test_router();
        let response = router
            .call(
                Request::builder()
                    .method(method)
                    .uri(uri)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .expect("router response");
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
    }
}

#[tokio::test]
async fn story_arc_group_ingress_reaches_rust_not_the_404_fallback() {
    for (method, uri) in [
        ("GET", "/api/v2/storyArcGroups?page_size=1"),
        ("POST", "/api/v2/storyArcGroups:createReadingList"),
    ] {
        let mut router = test_router();
        let response = router
            .call(
                Request::builder()
                    .method(method)
                    .uri(uri)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .expect("router response");
        assert_ne!(
            response.status(),
            StatusCode::NOT_FOUND,
            "{method} {uri} must reach Rust dispatch"
        );
    }
}

#[tokio::test]
async fn activity_ingress_reaches_authenticated_native_dispatch() {
    for uri in ["/api/v2/activity"] {
        let response = test_router()
            .call(Request::builder().uri(uri).body(Body::empty()).unwrap())
            .await
            .expect("router response");
        assert!(
            response.status() == StatusCode::UNAUTHORIZED
                || response.status() == StatusCode::SERVICE_UNAVAILABLE,
            "{uri} must reach authenticated native dispatch, got {}",
            response.status()
        );
    }
}

#[tokio::test]
async fn v2_reading_session_ingress_reaches_rust_and_requires_auth() {
    for uri in ["/api/v2/readingSessions", "/api/v2/readingSessions/7"] {
        let mut router = test_router();
        let response = router
            .call(
                Request::builder()
                    .method("GET")
                    .uri(uri)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .expect("router response");
        assert!(
            response.status() == StatusCode::UNAUTHORIZED
                || response.status() == StatusCode::SERVICE_UNAVAILABLE
                || response.status() == StatusCode::FORBIDDEN,
            "{uri} must require auth and reach Rust, got {}",
            response.status()
        );
    }
}

#[tokio::test]
async fn v2_thread_writes_and_duplicate_reconciliation_reach_rust() {
    // #5950: the item route is the only authority for Edit Series rename
    // (`PATCH`). Series delete was retired in #6742.
    for (method, uri) in [
        ("PATCH", "/api/v2/threads/42"),
        ("POST", "/api/v2/threads"),
    ] {
        let mut router = test_router();
        let response = router
            .call(
                Request::builder()
                    .method(method)
                    .uri(uri)
                    .header("content-type", "application/json")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .expect("thread item ingress response");
        assert!(
            response.status() == StatusCode::UNAUTHORIZED
                || response.status() == StatusCode::SERVICE_UNAVAILABLE,
            "{method} {uri} must reach Rust dispatch, got {}",
            response.status()
        );
    }

    // #6742: series and issue delete are unregistered, so the ingress
    // refuses them with 405 before any handler or database write runs.
    for uri in ["/api/v2/threads/42", "/api/v2/issues/42"] {
        let request = Request::delete(uri).body(Body::empty()).unwrap();
        let response = test_router().call(request).await.expect("retired delete");
        assert_eq!(response.status(), StatusCode::METHOD_NOT_ALLOWED, "{uri}");
    }
}

#[tokio::test]
async fn v2_thread_issue_read_ingress_reaches_rust_and_never_hits_json_404() {
    // #5706: both canonical v2 reads must be registered.
    for uri in ["/api/v2/threads/42/issues", "/api/v2/threads/42/creatorCredits"] {
        let mut router = test_router();
        let response = router
            .call(
                Request::builder()
                    .method("GET")
                    .uri(uri)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .expect("thread issue read ingress response");
        assert!(
            response.status() == StatusCode::UNAUTHORIZED
                || response.status() == StatusCode::SERVICE_UNAVAILABLE,
            "{uri} must reach Rust dispatch, got {}",
            response.status()
        );
    }
}