#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Per-family v2 ingress allowlist regressions: every browser-facing path
//! registered in the inner router must also be mounted at the ingress, or the
//! deployed function answers the Rust JSON 404 fallback instead.

#[path = "support/ingress.rs"]
mod ingress_support;

use ingress_support::*;

use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
};
use tower::Service;

#[tokio::test]
async fn comicvine_v2_ingress_preserves_canonical_paths_and_requires_auth() {
    for (method, uri) in [
        ("GET", "/api/v2/comicvine/search/series?q=batman"),
        ("GET", "/api/v2/comicvine/resolve?input=batman"),
        ("GET", "/api/v2/comicvine/series/42/issues"),
        ("GET", "/api/v2/comicvine/issues/7/identity"),
        ("DELETE", "/api/v2/comicvine/issues/7/identity"),
        ("GET", "/api/v2/comicvine/issues/7/metadata:corrections"),
        ("POST", "/api/v2/comicvine/issues/7/identity:confirm"),
        ("POST", "/api/v2/comicvine/issues/7/identity:replace"),
        ("POST", "/api/v2/comicvine/issues/7/metadata:correct"),
        ("POST", "/api/v2/comicvine/issues/7/metadata:revert"),
        ("POST", "/api/v2/comicvine/issues/7/metadata:refresh"),
        ("POST", "/api/v2/comicvine/issues:import"),
        ("POST", "/api/v2/comicvine/series:import"),
        ("GET", "/api/v2/comicvine/series/42/import-status"),
        // Ingress samples for every native v2 ComicVine operation.
    ] {
        let mut router = app();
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
        assert_eq!(
            response.headers().get("x-comicpile-api-runtime").unwrap(),
            "rust",
            "{method} {uri} must be served by the native ingress"
        );
    }
}

#[tokio::test]
async fn bug_report_ingress_serves_only_the_v2_create() {
    // #5956 retired `/api/bug-reports/` and `/api/v1/bug-reports/`; only
    // `POST /api/v2/bugReports` reaches Rust and requires auth.
    for uri in [
        "/api/v2/bugReports",
        "/api/bug-reports/",
        "/api/v1/bug-reports/",
    ] {
        let mut router = app();
        let response = router
            .call(
                Request::builder()
                    .method("POST")
                    .uri(uri)
                    .header("content-type", "application/json")
                    .body(Body::from(r#"{"title":"Bug","description":"Details"}"#))
                    .unwrap(),
            )
            .await
            .expect("router response");
        let status = response.status();
        assert_eq!(
            response.headers().get("x-comicpile-api-runtime").unwrap(),
            "rust"
        );
        if uri == "/api/v2/bugReports" {
            let auth = [StatusCode::UNAUTHORIZED, StatusCode::SERVICE_UNAVAILABLE];
            assert!(
                auth.contains(&status),
                "{uri} must require auth, got {status}"
            );
            continue;
        }
        assert_eq!(status, StatusCode::NOT_FOUND, "{uri}");
        let bytes = to_bytes(response.into_body(), 8192).await.expect("body");
        assert_eq!(String::from_utf8_lossy(&bytes), r#"{"detail":"Not Found"}"#);
    }
}

#[tokio::test]
async fn activity_ingress_reaches_authenticated_native_dispatch() {
    for uri in ["/api/v2/activity"] {
        let response = app()
            .call(Request::builder().uri(uri).body(Body::empty()).unwrap())
            .await
            .expect("router response");
        assert!(
            response.status() == StatusCode::UNAUTHORIZED
                || response.status() == StatusCode::SERVICE_UNAVAILABLE,
            "{uri} must reach authenticated native dispatch, got {}",
            response.status()
        );
        assert_eq!(
            response.headers().get("x-comicpile-api-runtime").unwrap(),
            "rust"
        );
    }
}

#[tokio::test]
async fn v2_reading_session_ingress_reaches_rust_and_requires_auth() {
    for uri in [
        "/api/v2/readingSessions",
        "/api/v2/readingSessions/7",
        "/api/v2/readingSessions/7/details",
        "/api/v2/readingSessions/7/snapshots",
    ] {
        let mut router = app();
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
        assert_eq!(
            response.headers().get("x-comicpile-api-runtime").unwrap(),
            "rust"
        );
        let bytes = to_bytes(response.into_body(), 8192)
            .await
            .expect("body bytes");
        let text = String::from_utf8_lossy(&bytes);
        assert!(
            !text.contains("Wrong number of path arguments"),
            "numeric session ids must not fail Path extraction for {uri}: {text}"
        );
    }
}

#[tokio::test]
async fn undo_ingress_reaches_authenticated_native_dispatch() {
    // The Vercel entry owns a route table separate from the inner service.
    // Both browser-called undo paths must reach native dispatch rather than
    // falling through to the Rust JSON 404 catch-all (#5885).
    for (method, uri) in [
        ("GET", "/api/v2/undo/7/snapshots"),
        ("POST", "/api/v2/undo/7/snapshots/9/restore"),
    ] {
        let mut router = app();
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
            .expect("router response");
        assert!(
            response.status() == StatusCode::UNAUTHORIZED
                || response.status() == StatusCode::SERVICE_UNAVAILABLE,
            "{method} {uri} must require auth and reach Rust, got {}",
            response.status()
        );
        assert_eq!(
            response.headers().get("x-comicpile-api-runtime").unwrap(),
            "rust",
            "{method} {uri} must be served by the native ingress"
        );
    }
}

#[tokio::test]
async fn migrated_v2_roll_and_release_ingress_never_hits_json_404() {
    // The Vercel ingress owns a route table separate from the library
    // router. Every browser-facing path moved in this cutover must be
    // registered here too, otherwise it falls through to native_not_found.
    for (method, uri) in [
        ("POST", "/api/v2/roll/switch-prerequisite"),
        ("GET", "/api/v2/releases"),
    ] {
        let mut router = app();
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
        assert_eq!(
            response.headers().get("x-comicpile-api-runtime").unwrap(),
            "rust",
            "{method} {uri} runtime header"
        );
        assert_ne!(
            response.status(),
            StatusCode::NOT_FOUND,
            "{method} {uri} must reach Rust dispatch, not the 404 fallback"
        );
    }
}

#[tokio::test]
async fn reading_order_groups_v2_ingress_reaches_rust_and_v1_crud_is_gone() {
    // #5710: the v2 collection is mounted in the Vercel ingress table as
    // well as the library router; the retired v1 CRUD/detail paths and a
    // v2 `/detail` action are not.
    for (method, uri) in [
        ("GET", "/api/v2/readingOrderGroups"),
        ("POST", "/api/v2/readingOrderGroups"),
        ("GET", "/api/v2/readingOrderGroups/42"),
        ("PATCH", "/api/v2/readingOrderGroups/42"),
        ("DELETE", "/api/v2/readingOrderGroups/42"),
    ] {
        let mut router = app();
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
            .expect("router response");
        assert_eq!(
            response.headers().get("x-comicpile-api-runtime").unwrap(),
            "rust",
            "{method} {uri} runtime header"
        );
        assert_ne!(
            response.status(),
            StatusCode::NOT_FOUND,
            "{method} {uri} must reach Rust dispatch, not native_not_found"
        );
    }

    for (method, uri) in [
        ("GET", "/api/v1/reading-order-groups/"),
        ("POST", "/api/v1/reading-order-groups/"),
        ("GET", "/api/v1/reading-order-groups/42"),
        ("PATCH", "/api/v1/reading-order-groups/42"),
        ("DELETE", "/api/v1/reading-order-groups/42"),
        ("GET", "/api/v1/reading-order-groups/42/detail"),
        ("GET", "/api/v2/readingOrderGroups/42/detail"),
    ] {
        let mut router = app();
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
        assert_eq!(
            response.status(),
            StatusCode::NOT_FOUND,
            "retired {method} {uri} must not be mounted at ingress"
        );
        assert_eq!(
            response.headers().get("x-comicpile-api-runtime").unwrap(),
            "rust"
        );
    }
}

#[tokio::test]
async fn story_arc_group_ingress_reaches_rust_not_the_404_fallback() {
    // #5960: without these entries Vercel's catch-all returns the bare
    // Rust JSON 404 before the dispatched handler can authenticate.
    for (method, uri) in [
        ("GET", "/api/v2/storyArcGroups?page_size=1"),
        ("POST", "/api/v2/storyArcGroups:createReadingList"),
    ] {
        let mut router = app();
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
        assert_eq!(
            response.headers().get("x-comicpile-api-runtime").unwrap(),
            "rust",
            "{method} {uri} runtime header"
        );
        assert_ne!(
            response.status(),
            StatusCode::NOT_FOUND,
            "{method} {uri} must reach Rust dispatch, not the 404 fallback"
        );
    }
}

#[tokio::test]
async fn v2_reading_order_group_ingress_reaches_rust_and_old_v1_is_404() {
    // #5711: the membership operations moved to v2 URLs. Register them in
    // this Vercel entry table or the fallback returns the Rust JSON 404
    // before the dispatched handler runs. The retired v1 aliases must
    // terminate at that fallback instead of remaining a second authority.
    for (method, uri) in [
        ("POST", "/api/v2/reading-order-groups:resolveMemberships"),
        ("GET", "/api/v2/threads/42/reading-order-group-memberships"),
        ("GET", "/api/v2/reading-order-groups/7/reading-plans"),
        ("POST", "/api/v2/reading-order-groups/7/members"),
        ("POST", "/api/v2/reading-order-groups/7/issue-ranges"),
        ("DELETE", "/api/v2/reading-order-groups/7/members/10"),
    ] {
        let mut router = app();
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
        assert_eq!(
            response.headers().get("x-comicpile-api-runtime").unwrap(),
            "rust",
            "{method} {uri} runtime header"
        );
        assert_ne!(
            response.status(),
            StatusCode::NOT_FOUND,
            "{method} {uri} must reach Rust dispatch, not the 404 fallback"
        );
    }
    for (method, uri) in [
        ("POST", "/api/v1/threads/groups:batch"),
        ("GET", "/api/v1/reading-order-groups/threads/42/groups"),
        ("GET", "/api/v1/reading-order-groups/7/plans"),
        ("POST", "/api/v1/reading-order-groups/7/members"),
        ("POST", "/api/v1/reading-order-groups/7/issue-ranges"),
        ("DELETE", "/api/v1/reading-order-groups/7/members/10"),
    ] {
        let mut router = app();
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
        assert_eq!(response.status(), StatusCode::NOT_FOUND, "{method} {uri}");
        assert_eq!(
            response.headers().get("x-comicpile-api-runtime").unwrap(),
            "rust"
        );
        let bytes = to_bytes(response.into_body(), 1024)
            .await
            .expect("body bytes");
        assert_eq!(
            String::from_utf8_lossy(&bytes),
            r#"{"detail":"Not Found"}"#,
            "{method} {uri} must hit native_not_found"
        );
    }
}
