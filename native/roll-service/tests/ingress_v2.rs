#![allow(clippy::unwrap_used, clippy::expect_used)]
//! HTTP ingress routing regressions for the Vercel entry point: database-free
//! dispatch, canonical v2 mounting and retired-alias 404 pins. These tests
//! exercise the service-owned ingress router (`comicpile_roll_service::ingress`),
//! the same construction the deployed `api/native_api.rs` shim serves.

#[path = "support/ingress.rs"]
mod ingress_support;

use ingress_support::*;

use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
};
use comicpile_roll_service::ingress::{ingress_app_with_dispatch, BuildInfo};
use serde_json::Value;
use tower::Service;

fn probe_ingress(build_info: BuildInfo) -> axum::Router {
    ingress_app_with_dispatch(build_info, || async { StatusCode::IM_A_TEAPOT })
}

#[tokio::test]
async fn metrics_ingress_matches_the_annotated_handler_without_dispatch() {
    let mut router = probe_ingress(test_build_info());
    let response = router
        .call(
            Request::builder()
                .uri("/api/metrics")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .expect("metrics GET");
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()["x-comicpile-api-runtime"], "rust");
    let body: Value =
        serde_json::from_slice(&to_bytes(response.into_body(), 4096).await.unwrap()).unwrap();
    let expected =
        serde_json::to_value(comicpile_roll_service::metrics::get_metrics().await.0).unwrap();
    assert_eq!(body, expected);
    assert!(body["startup_time"].is_number());
    assert!(body["startup_duration"].is_number());
}

#[tokio::test]
async fn health_ingress_uses_each_router_build_info_without_dispatch() {
    for revision in ["health-ingress-first", "health-ingress-second"] {
        let build_info = BuildInfo {
            revision,
            ..test_build_info()
        };
        let response = probe_ingress(build_info)
            .call(
                Request::builder()
                    .uri("/api/v2/health")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .expect("health GET");
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()["x-comicpile-api-runtime"], "rust");
        let body: Value =
            serde_json::from_slice(&to_bytes(response.into_body(), 4096).await.unwrap()).unwrap();
        assert_eq!(body["status"], "ok");
        assert_eq!(body["build"]["revision"], revision);
    }
}

#[tokio::test]
async fn health_and_metrics_preserve_head_and_reject_writes_at_ingress() {
    let mut router = probe_ingress(test_build_info());
    for path in ["/api/v2/health", "/api/metrics"] {
        let head = router
            .call(
                Request::builder()
                    .method("HEAD")
                    .uri(path)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .expect("probe HEAD");
        assert_eq!(head.status(), StatusCode::OK, "{path}");
        assert_eq!(head.headers()["x-comicpile-api-runtime"], "rust", "{path}");
        assert!(to_bytes(head.into_body(), 4096).await.unwrap().is_empty());

        let post = router
            .call(
                Request::builder()
                    .method("POST")
                    .uri(path)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .expect("probe POST");
        assert_eq!(post.status(), StatusCode::METHOD_NOT_ALLOWED, "{path}");
    }
}

#[tokio::test]
async fn github_oauth_routes_are_registered_in_production_ingress() {
    // The inner router tests authorization. This test catches routes
    // missing from the separate Vercel entrypoint (404/405).
    for (method, path) in [
        ("GET", "/api/v2/factory/github/start"),
        ("GET", "/api/v2/factory/github/callback"),
        ("GET", "/api/v2/factory/github/session"),
        ("OPTIONS", "/api/v2/factory/github/session"),
        ("POST", "/api/v2/factory/github/dispatch"),
        ("OPTIONS", "/api/v2/factory/github/dispatch"),
        ("GET", "/api/v2/factory/github/runs/1"),
        ("OPTIONS", "/api/v2/factory/github/runs/1"),
    ] {
        let response = app()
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
        assert_eq!(response.headers()["x-comicpile-api-runtime"], "rust");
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
        ("POST", "/api/v2/auth/refresh"),
        ("POST", "/api/v2/auth/logout"),
        ("POST", "/api/v2/auth/forgot-password"),
        ("POST", "/api/v2/auth/reset-password"),
    ] {
        let response = app()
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
        assert_ne!(
            response.status(),
            StatusCode::METHOD_NOT_ALLOWED,
            "{method} {path}"
        );
        assert_eq!(response.headers()["x-comicpile-api-runtime"], "rust");
    }

    for (method, path) in [
        ("GET", "/api/v1/auth/csrf"),
        ("GET", "/api/v1/auth/me"),
        ("POST", "/api/v1/auth/register"),
        ("POST", "/api/v1/auth/login"),
        ("POST", "/api/v1/auth/refresh"),
        ("POST", "/api/v1/auth/logout"),
        ("POST", "/api/v1/auth/forgot-password"),
        ("POST", "/api/v1/auth/reset-password"),
        ("GET", "/api/auth/csrf"),
        ("GET", "/api/auth/me"),
        ("POST", "/api/auth/register"),
        ("POST", "/api/auth/login"),
        ("POST", "/api/auth/refresh"),
        ("POST", "/api/auth/logout"),
        ("POST", "/api/auth/forgot-password"),
        ("POST", "/api/auth/reset-password"),
    ] {
        let response = app()
            .call(
                Request::builder()
                    .method(method)
                    .uri(path)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .expect("retired auth alias response");
        assert_eq!(
            response.status(),
            StatusCode::NOT_FOUND,
            "retired {method} {path} must not be mounted at the ingress"
        );
        assert_eq!(response.headers()["x-comicpile-api-runtime"], "rust");
        let bytes = to_bytes(response.into_body(), 1024)
            .await
            .expect("body bytes");
        assert_eq!(
            String::from_utf8_lossy(&bytes),
            r#"{"detail":"Not Found"}"#,
            "retired {method} {path} must hit native_not_found"
        );
    }
}

#[tokio::test]
async fn guest_demo_ingress_needs_no_auth_or_database_state() {
    let mut router =
        comicpile_roll_service::ingress::ingress_app_with_dispatch(test_build_info(), || async {
            StatusCode::IM_A_TEAPOT
        });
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
    assert_eq!(
        response.headers().get("x-comicpile-api-runtime").unwrap(),
        "rust"
    );
    let body: Value =
        serde_json::from_slice(&to_bytes(response.into_body(), 1024 * 1024).await.unwrap())
            .unwrap();
    assert_eq!(body["title"], "Sample: The Dark Knight Returns (Demo)");
    assert_eq!(body["result"], 4);
    assert!(body.get("user_id").is_none());

    let head = router
        .call(
            Request::builder()
                .method("HEAD")
                .uri("/api/v2/demo-roll")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .expect("guest demo HEAD response");
    assert_eq!(head.status(), StatusCode::OK);
    assert_eq!(head.headers()["x-comicpile-api-runtime"], "rust");
    assert!(to_bytes(head.into_body(), 1024).await.unwrap().is_empty());
}

#[tokio::test]
async fn v2_issue_read_ingress_reaches_rust_and_requires_auth() {
    for uri in [
        "/api/v2/issues/7",
        "/api/v2/issues/7/comicvine",
        "/api/v2/issues/7/dependencies",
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
            "numeric issue ids must not fail Path extraction for {uri}: {text}"
        );
    }
}

#[tokio::test]
async fn v2_issue_read_state_ingress_reaches_rust_and_requires_auth() {
    for (method, uri) in [
        ("GET", "/api/v2/issues/7/reader-context"),
        ("POST", "/api/v2/issues/7/read-markers"),
        ("DELETE", "/api/v2/issues/7/read-markers"),
        ("PUT", "/api/v2/issues/7/position"),
        ("POST", "/api/v2/issue-read-markers"),
        ("POST", "/api/v2/issue-read-marker-removals"),
        ("GET", "/api/v2/issue-read-operations/7"),
        ("POST", "/api/v2/issue-read-operations/7/undo"),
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
                || response.status() == StatusCode::SERVICE_UNAVAILABLE
                || response.status() == StatusCode::FORBIDDEN,
            "{method} {uri} must require auth and reach Rust, got {}",
            response.status()
        );
        assert_eq!(
            response.headers().get("x-comicpile-api-runtime").unwrap(),
            "rust"
        );
        let bytes = to_bytes(response.into_body(), 8192)
            .await
            .expect("body bytes");
        assert_ne!(
            String::from_utf8_lossy(&bytes),
            r#"{"detail":"Not Found"}"#,
            "{method} {uri} must not hit native_not_found"
        );
    }
}

#[tokio::test]
async fn retired_v1_cbl_adoption_routes_ingress_return_json_404() {
    // #6506: the v1 adoption-preview, adoption-plan and reading-graph-preview
    // routes are retired in favor of the v2 cblSources endpoints. The Vercel
    // ingress must no longer dispatch them; the Rust JSON 404 is the contract.
    for (method, uri) in [
        ("GET", "/api/v1/issue-identity/cbl/1/adoption-preview"),
        ("POST", "/api/v1/issue-identity/cbl/26/adoption-plan"),
        ("POST", "/api/v1/issue-identity/cbl/1/reading-graph-preview"),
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
        let bytes = to_bytes(response.into_body(), 8192)
            .await
            .expect("body bytes");
        assert_eq!(
            String::from_utf8_lossy(&bytes),
            r#"{"detail":"Not Found"}"#,
            "{method} {uri}"
        );
    }
}

#[tokio::test]
async fn cbl_adoption_paths_reach_rust_ingress_and_never_hit_json_404() {
    // Regression for #5484: this Vercel entry registers the source-detail
    // and adoption-commit paths in addition to the
    // discover/browse/folders siblings. Unregistered paths fall through to
    // native_not_found's "Unable to load this CBL source" / 404 on source
    // detail and adoption commit. An authenticated-rust path must reach the
    // dispatched handler's 401/503 (no DB state here), never the Rust JSON
    // 404 fallback.
    let cases = [
        ("GET", "/api/v1/issue-identity/cbl-sources/26"),
        (
            "GET",
            "/api/v1/issue-identity/cbl-sources/by-comicvine-issue/4000-1",
        ),
        ("POST", "/api/v2/reading-lists/26/adoption-commits"),
        // #5712: the canonical shared-catalog reads must reach the Rust
        // handlers instead of the native JSON 404 fallback at this ingress.
        ("GET", "/api/v2/cblSources?filter=all&page_size=1"),
        ("GET", "/api/v2/cblSources/26"),
        ("GET", "/api/v2/cblOccurrences?filter=4000-1"),
    ];
    for (method, uri) in cases {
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
            "{method} {uri} must reach Rust dispatch, not the 404 fallback, got {}",
            response.status()
        );
        assert_eq!(
            response.headers().get("x-comicpile-api-runtime").unwrap(),
            "rust",
            "{method} {uri} runtime header"
        );
        let bytes = to_bytes(response.into_body(), 8192)
            .await
            .expect("body bytes");
        let text = String::from_utf8_lossy(&bytes);
        assert_ne!(
            text, r#"{"detail":"Not Found"}"#,
            "{method} {uri} must not hit native_not_found: {text}"
        );
    }
}

#[tokio::test]
async fn cbl_sources_discover_ingress_reaches_rust_and_requires_auth() {
    // The bare discover path must be registered in this Vercel entry like
    // its /browse and /folders siblings; an unregistered path falls through
    // to the Rust JSON 404 that production CBL source search hit (#5449).
    let mut router = app();
    let response = router
        .call(
            Request::builder()
                .method("GET")
                .uri("/api/v1/issue-identity/cbl-sources?q=batman&limit=25")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .expect("router response");
    assert!(
        response.status() == StatusCode::UNAUTHORIZED
            || response.status() == StatusCode::SERVICE_UNAVAILABLE,
        "cbl-sources discover must reach Rust ingress, not the 404 fallback, got {}",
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
        text != r#"{"detail":"Not Found"}"#,
        "cbl-sources discover must not hit the native 404 fallback: {text}"
    );
}

#[tokio::test]
async fn retired_test_backdate_ingress_returns_json_404() {
    // #5958: the test-only backdate writer has no v2 successor. The Vercel
    // entry must no longer dispatch it; the Rust JSON 404 is the contract.
    let mut router = app();
    let response = router
        .call(
            Request::builder()
                .method("PUT")
                .uri("/api/v1/threads/21/test-backdate?days_ago=5")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .expect("router response");
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let bytes = to_bytes(response.into_body(), 8192)
        .await
        .expect("body bytes");
    assert_eq!(String::from_utf8_lossy(&bytes), r#"{"detail":"Not Found"}"#);
}

#[tokio::test]
async fn retired_v1_import_status_ingress_returns_json_404() {
    // #5958: the v1 alias is retired while the v2 import-status read stays
    // mounted and is covered by `comicvine_v2_ingress_*` below.
    let mut router = app();
    let response = router
        .call(
            Request::builder()
                .method("GET")
                .uri("/api/v1/comicvine/series/42/import-status")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .expect("router response");
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let bytes = to_bytes(response.into_body(), 8192)
        .await
        .expect("body bytes");
    assert_eq!(String::from_utf8_lossy(&bytes), r#"{"detail":"Not Found"}"#);
}
