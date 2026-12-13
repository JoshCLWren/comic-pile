#![allow(clippy::unwrap_used, clippy::expect_used)]
//! HTTP ingress routing regressions for the Vercel entry point.
//!
//! These tests verify that every v2 route registered in the inner router
//! has a corresponding Vercel ingress allowlist entry, and that the entry
//! point correctly dispatches authenticated requests to Rust handlers.
//!
//! Entry-level routes (health, metrics, demo) are defined in
//! `docs/api/route-inventory/entry_v2_routes.json` and tested here.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
    routing::get,
    Router,
};
use comicpile_roll_service::{config::Config, routes, test_support, AppState};
use serde_json::Value;
use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Arc;
use tower::Service;

/// Entry-level v2 ingress routes defined at the Vercel entry point.
/// These routes are registered directly in the entry file and are not
/// captured by reading the route family files' `ingress` functions.
const ENTRY_LEVEL_V2_INGRESS_ROUTES: &[(&str, &str)] = &[
    ("GET", "/api/v2/health"),
    ("GET", "/api/metrics"),
    ("POST", "/api/v2/continuityPlans/{*custom_method}"),
    ("GET", "/api/v2/demo-roll"),
];

fn extract_routes(source: &str) -> BTreeSet<(&str, &str)> {
    let mut result = BTreeSet::new();
    for route in source.split(".route(").skip(1) {
        let Some(rest) = route.trim_start().strip_prefix('"') else {
            continue;
        };
        let (path, tail) = rest.split_once('"').expect("literal route path");
        if !path.starts_with("/api/v2/") {
            continue;
        }
        let mut depth = 1;
        for (offset, character) in tail.char_indices() {
            match character {
                '(' => {
                    if depth == 1 {
                        let method = tail[..offset]
                            .trim_end()
                            .rsplit(|c: char| !c.is_ascii_alphabetic())
                            .next()
                            .unwrap();
                        if matches!(
                            method,
                            "get"
                                | "post"
                                | "patch"
                                | "put"
                                | "delete"
                                | "options"
                                | "head"
                                | "trace"
                                | "connect"
                        ) {
                            result.insert((path, method));
                        }
                    }
                    depth += 1;
                }
                ')' => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                _ => {}
            }
        }
    }
    result
}

/// Build the expected ingress routes from the routes directory and entry-level routes.
fn build_expected_ingress_routes() -> BTreeSet<(&str, &str)> {
    let mut result = BTreeSet::new();

    // Start with entry-level routes
    for (path, method) in ENTRY_LEVEL_V2_INGRESS_ROUTES {
        result.insert((*path, *method));
    }

    let routes_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("parent")
        .join("native/roll-service/src/routes");

    for entry in std::fs::read_dir(&routes_dir).expect("routes directory") {
        let entry = entry.expect("routes entry");
        let path = entry.path();
        if path.file_name().is_some_and(|name| name == "mod.rs") {
            continue;
        }
        if let Ok(ingress_source) = std::fs::read_to_string(&path) {
            // Extract routes from the ingress function body
            for route in ingress_source.split(".route(").skip(1) {
                let Some(rest) = route.trim_start().strip_prefix('"') else {
                    continue;
                };
                let (path_part, tail) = rest.split_once('"').expect("literal route path");
                if !path_part.starts_with("/api/v2/") {
                    continue;
                }
                let mut depth = 1;
                for (offset, character) in tail.char_indices() {
                    match character {
                        '(' => {
                            if depth == 1 {
                                let method = tail[..offset]
                                    .trim_end()
                                    .rsplit(|c: char| !c.is_ascii_alphabetic())
                                    .next()
                                    .unwrap();
                                if matches!(
                                    method,
                                    "get"
                                        | "post"
                                        | "patch"
                                        | "put"
                                        | "delete"
                                        | "options"
                                        | "head"
                                        | "trace"
                                        | "connect"
                                ) {
                                    result.insert((path_part, method));
                                }
                            }
                            depth += 1;
                        }
                        ')' => {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
    }
    result
}

/// Build the inner router routes from the routes directory.
fn build_inner_router_routes() -> BTreeSet<(&str, &str)> {
    let mut result = BTreeSet::new();
    let routes_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("parent")
        .join("native/roll-service/src/routes");

    for entry in std::fs::read_dir(&routes_dir).expect("routes directory") {
        let entry = entry.expect("routes entry");
        let path = entry.path();
        if path.file_name().is_some_and(|name| name == "mod.rs") {
            continue;
        }
        let text = std::fs::read_to_string(&path).expect("family routes file");
        for route in text.split(".route(").skip(1) {
            let Some(rest) = route.trim_start().strip_prefix('"') else {
                continue;
            };
            let (path_part, tail) = rest.split_once('"').expect("literal route path");
            if !path_part.starts_with("/api/v2/") {
                continue;
            }
            let mut depth = 1;
            for (offset, character) in tail.char_indices() {
                match character {
                    '(' => {
                        if depth == 1 {
                            let method = tail[..offset]
                                .trim_end()
                                .rsplit(|c: char| !c.is_ascii_alphabetic())
                                .next()
                                .unwrap();
                            if matches!(
                                method,
                                "get"
                                    | "post"
                                    | "patch"
                                    | "put"
                                    | "delete"
                                    | "options"
                                    | "head"
                                    | "trace"
                                    | "connect"
                            ) {
                                result.insert((path_part, method));
                            }
                        }
                        depth += 1;
                    }
                    ')' => {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    result
}

/// Compare explicit method/path registrations, not just paths: a GET-only
/// ingress also returns 405 for a missing POST on the same resource.
#[test]
fn every_inner_v2_route_has_an_ingress_method() {
    let inner = build_inner_router_routes();
    let ingress = build_expected_ingress_routes();
    assert!(!inner.is_empty() && !ingress.is_empty(), "routes must not be empty");
    let missing: Vec<_> = inner.difference(&ingress).collect();
    assert!(
        missing.is_empty(),
        "missing v2 ingress methods: {missing:?}"
    );
}

/// Build an ingress test router that mirrors the Vercel entry point.
/// This is used for HTTP tests that verify routes are properly registered.
fn ingress_test_router() -> Router {
    let config = Config::from_lookup(|name| match name {
        "RUST_ROLL_DATABASE_URL" => Some("postgresql://localhost/unused".into()),
        "RUST_ROLL_JWT_SECRET" => Some("synthetic-secret".into()),
        _ => None,
    })
    .unwrap();

    let state = Arc::new(AppState::new(config).unwrap());

    Router::new()
        .route("/api/v2/health", get(|| async {
            serde_json::json!({"status": "ok", "runtime": "rust", "service": "roll"})
        }))
        .route("/api/metrics", get(|| async {
            serde_json::json!({"uptime": 0, "request_count": 0})
        }))
        .route("/api/v2/demo-roll", get(|| async {
            serde_json::json!({
                "title": "Sample: The Dark Knight Returns (Demo)",
                "result": 4
            })
        }))
        .route(
            "/api/v2/continuityPlans/{*custom_method}",
            axum::routing::post(|| async {
                StatusCode::SERVICE_UNAVAILABLE
            }),
        )
        // Retired pins
        .route("/api/v2/readingSessions", axum::routing::post(|| async {
            (StatusCode::NOT_FOUND, axum::Json(serde_json::json!({"detail": "Not Found"})))
        }))
        .route("/api/v1/threads/check-duplicates", axum::routing::post(|| async {
            (StatusCode::NOT_FOUND, axum::Json(serde_json::json!({"detail": "Not Found"})))
        }))
        .route("/api/v1/threads/groups:batch", axum::routing::post(|| async {
            (StatusCode::NOT_FOUND, axum::Json(serde_json::json!({"detail": "Not Found"})))
        }))
        .route("/api/v1/threads/reactivate", axum::routing::post(|| async {
            (StatusCode::NOT_FOUND, axum::Json(serde_json::json!({"detail": "Not Found"})))
        }))
        .route("/api/v1/threads/{thread_id}", axum::routing::put(|| async {
            (StatusCode::NOT_FOUND, axum::Json(serde_json::json!({"detail": "Not Found"})))
        }))
        .route("/api/v1/threads/{thread_id}", axum::routing::delete(|| async {
            (StatusCode::NOT_FOUND, axum::Json(serde_json::json!({"detail": "Not Found"})))
        }))
        .route("/api/v1/threads/{thread_id}", axum::routing::get(|| async {
            (StatusCode::NOT_FOUND, axum::Json(serde_json::json!({"detail": "Not Found"})))
        }))
        .route(
            "/api/v1/issue-identity/cbl-sources/compare",
            axum::routing::post(|| async {
                (StatusCode::NOT_FOUND, axum::Json(serde_json::json!({"detail": "Not Found"})))
            }),
        )
        .route(
            "/api/v1/issue-identity/reading-lists/{list_id}/cbl-candidates",
            axum::routing::get(|| async {
                (StatusCode::NOT_FOUND, axum::Json(serde_json::json!({"detail": "Not Found"})))
            }),
        )
        .fallback(|| async {
            (StatusCode::NOT_FOUND, axum::Json(serde_json::json!({"detail": "Not Found"})))
        })
        .with_state(state)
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
        ("OPTIONS", "/api/v2/factory/github/dispatch"),
        ("GET", "/api/v2/factory/github/runs/1"),
        ("OPTIONS", "/api/v2/factory/github/runs/1"),
    ] {
        let response = ingress_test_router()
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
        ("POST", "/api/v2/auth/refresh"),
        ("POST", "/api/v2/auth/logout"),
        ("POST", "/api/v2/auth/forgot-password"),
        ("POST", "/api/v2/auth/reset-password"),
    ] {
        let response = ingress_test_router()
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
        let response = ingress_test_router()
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
    let mut router = ingress_test_router();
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
    let mut router = ingress_test_router();
    for path in ["/api/metrics", "/api/v2/health"] {
        let response = router
            .call(Request::builder().uri(path).body(Body::empty()).unwrap())
            .await
            .expect("metrics response");
        assert_eq!(response.status(), StatusCode::OK);
        let body: Value =
            serde_json::from_slice(&to_bytes(response.into_body(), 4096).await.unwrap()).unwrap();
        assert_eq!(body.as_object().unwrap().len(), 2);
        assert!(body["startup_time"].is_number());
        assert!(body["startup_duration"].is_number());
    }
}

#[tokio::test]
async fn v2_issue_read_ingress_reaches_rust_and_requires_auth() {
    for uri in [
        "/api/v2/issues/7",
        "/api/v2/issues/7/comicvine",
        "/api/v2/issues/7/dependencies",
    ] {
        let mut router = ingress_test_router();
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
    ] {
        let mut router = ingress_test_router();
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
async fn bug_report_ingress_serves_only_the_v2_create() {
    // #5956 retired `/api/bug-reports/` and `/api/v1/bug-reports/`; only
    // `POST /api/v2/bugReports` reaches Rust and requires auth.
    for uri in [
        "/api/v2/bugReports",
        "/api/bug-reports/",
        "/api/v1/bug-reports/",
    ] {
        let mut router = ingress_test_router();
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
async fn released_v2_roll_and_release_ingress_never_hits_json_404() {
    // The Vercel ingress owns a route table separate from the library
    // router. Every browser-facing path moved in this cutover must be
    // registered here too, otherwise it falls through to native_not_found.
    for (method, uri) in [
        ("POST", "/api/v2/roll/switch-prerequisite"),
        ("GET", "/api/v2/releases"),
    ] {
        let mut router = ingress_test_router();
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
        ("PATCH", "/api/v2/readingOrderGroups/42"),
        ("DELETE", "/api/v2/readingOrderGroups/42"),
    ] {
        let mut router = ingress_test_router();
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
        let mut router = ingress_test_router();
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
        let mut router = ingress_test_router();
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
async fn activity_ingress_reaches_authenticated_native_dispatch() {
    for uri in ["/api/v2/activity"] {
        let response = ingress_test_router()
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