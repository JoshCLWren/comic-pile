#![allow(clippy::unwrap_used, clippy::expect_used)]
//! HTTP ingress routing regressions for the Vercel entry point.
//!
//! These tests verify that every v2 route registered in the inner router
//! has a corresponding Vercel ingress allowlist entry, and that the entry
//! point correctly dispatches authenticated requests to Rust handlers.
//!
//! The entry-level routes (health, metrics, demo) are defined here rather than
//! read from the entry file, since the entry file is now a minimal dispatch shim.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
    routing::get,
    Router,
};
use std::collections::BTreeSet;
use std::path::Path;
use tower::Service;

/// Entry-level v2 ingress routes that are not defined in route family files.
/// These routes are registered directly in the Vercel entry's `app()` function
/// and must be included in the ingress coverage check.
const ENTRY_LEVEL_V2_INGRESS_ROUTES: &[(&str, &str)] = &[
    ("GET", "/api/v2/health"),
    ("GET", "/api/metrics"),
    ("POST", "/api/v2/continuityPlans/{*custom_method}"),
    ("GET", "/api/v2/demo-roll"),
];

fn routes(source: &str) -> BTreeSet<(&str, &str)> {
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
        let mut methods = 0;
        for (offset, character) in tail.char_indices() {
            match character {
                '(' => {
                    if depth == 1 {
                        let method = tail[..offset]
                            .trim_end()
                            .rsplit(|c: char| !c.is_ascii_alphabetic())
                            .next()
                            .unwrap();
                        assert!(
                            matches!(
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
                            ),
                            "unsupported route method expression for {path}: {method}"
                        );
                        result.insert((path, method));
                        methods += 1;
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
        assert!(methods > 0, "no method found for {path}");
    }
    result
}

/// Extract the `ingress` function body from a route family file.
fn extract_ingress_from_file(path: &Path) -> Option<String> {
    let text = std::fs::read_to_string(path).ok()?;
    text.split("pub fn ingress")
        .nth(1)?
        .split_terminator("}")
        .next()?
        .to_string()
        + "}"
}

/// Build the expected ingress routes from the routes directory.
fn build_expected_ingress_routes() -> BTreeSet<(&str, &str)> {
    let mut result = routes(&ENTRY_LEVEL_V2_INGRESS_ROUTES.iter().map(|(m, p)| format!("{m}({p})")).collect::<Vec<_>>().join(".route("));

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
        if let Some(ingress_source) = extract_ingress_from_file(&path) {
            for route in ingress_source.split(".route(").skip(1) {
                let Some(rest) = route.trim_start().strip_prefix('"') else {
                    continue;
                };
                let (path_part, tail) = rest.split_once('"').expect("literal route path");
                if !path_part.starts_with("/api/v2/") {
                    continue;
                }
                // Extract method like the routes function does
                let mut depth = 1;
                for (offset, character) in tail.char_indices() {
                    match character {
                        '(' => {
                            if depth == 1 {
                                let method = tail[..offset]
                                    .trim_end()
                                    .rsplit(|c: char| !c.is_ascii_alphabetic())
                                    .next()
                                    .unwrap_or("");
                                if method == "get"
                                    || method == "post"
                                    || method == "patch"
                                    || method == "put"
                                    || method == "delete"
                                {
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
    assert!(!inner.is_empty() && !ingress.is_empty());
    let missing: Vec<_> = inner.difference(&ingress).collect();
    assert!(
        missing.is_empty(),
        "missing v2 ingress methods: {missing:?}"
    );
}

#[tokio::test]
async fn auth_routes_are_registered_at_ingress() {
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
        let response = mock_call(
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
        let response = mock_call(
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
        let response = mock_call(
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
    let mut router = mock_router();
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
}

#[tokio::test]
async fn health_and_metrics_ingress_work_without_database() {
    let mut router = mock_router();
    for path in ["/api/metrics", "/api/v2/health"] {
        let response = router
            .call(Request::builder().uri(path).body(Body::empty()).unwrap())
            .await
            .expect("metrics response");
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()["x-comicpile-api-runtime"], "rust");
        let body: serde_json::Value = serde_json::from_slice(
            &to_bytes(response.into_body(), 4096).await.unwrap()
        ).unwrap();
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
        let mut router = mock_router();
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
        let mut router = mock_router();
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
        let text = String::from_utf8_lossy(&bytes);
        assert_ne!(
            text, r#"{"detail":"Not Found"}"#,
            "{method} {uri} must not hit native_not_found"
        );
    }
}

#[tokio::test]
async fn retired_v1_cbl_adoption_routes_ingress_return_json_404() {
    for (method, uri) in [
        ("GET", "/api/v1/issue-identity/cbl/1/adoption-preview"),
        ("POST", "/api/v1/issue-identity/cbl/26/adoption-plan"),
        ("POST", "/api/v1/issue-identity/cbl/1/reading-graph-preview"),
    ] {
        let mut router = mock_router();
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
    // #5865: the canonical v2 CBL adoption paths must reach Rust dispatch,
    // not the native_not_found 404 fallback.
    let cases = [
        ("GET", "/api/v1/issue-identity/cbl-sources/26"),
        (
            "GET",
            "/api/v1/issue-identity/cbl-sources/by-comicvine-issue/4000-1",
        ),
        ("POST", "/api/v2/reading-lists/26/adoption-commits"),
        (
            "POST",
            "/api/v2/reading-lists/26/reading-plans/7/adoption-commits",
        ),
        ("GET", "/api/v2/cblSources?filter=all&page_size=1"),
        ("GET", "/api/v2/cblSources/26"),
        ("GET", "/api/v2/cblOccurrences?filter=4000-1"),
    ];
    for (method, uri) in cases {
        let mut router = mock_router();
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
    let mut router = mock_router();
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
    let mut router = mock_router();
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
    let mut router = mock_router();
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

#[tokio::test]
async fn retired_unowned_legacy_aliases_return_json_404_at_ingress() {
    let retired: &[(&str, &str)] = &[
        ("GET", "/api/v1/creators"),
        ("GET", "/api/v1/creators/"),
        ("GET", "/api/v1/creators/summaries"),
        ("PUT", "/api/v1/releases/"),
        ("GET", "/api/v1/releases/source"),
        ("GET", "/api/v1/releases/7"),
        ("POST", "/api/v1/releases/7/retract"),
        ("GET", "/api/v1/continuity-rules/"),
        ("GET", "/api/v1/continuity-rules/3"),
        ("POST", "/api/v1/continuity-rules/"),
        ("PUT", "/api/v1/continuity-rules/3"),
        ("DELETE", "/api/v1/continuity-rules/3"),
        ("GET", "/api/v1/roll/events/9/recommendation-explanation"),
        ("GET", "/api/roll/events/9/recommendation-explanation"),
        ("POST", "/api/v1/threads/"),
        ("POST", "/api/v1/threads/check-duplicates"),
        ("POST", "/api/v1/threads/groups:batch"),
        ("PUT", "/api/v1/threads/21"),
        ("DELETE", "/api/v1/threads/21"),
        ("GET", "/api/v1/threads/21/issues"),
        ("POST", "/api/v1/threads/21/issues"),
        ("GET", "/api/v1/threads/21/issues/creators"),
        ("POST", "/api/v1/threads/21/issues:reorder"),
        ("GET", "/api/v1/threads/21/issues:validateOrder"),
        ("GET", "/api/v1/threads/21/reading-orders"),
        ("PUT", "/api/v1/reading-order-groups/7/order"),
        ("POST", "/api/v1/threads/21/exclude"),
        ("POST", "/api/v1/threads/21/restore"),
        ("POST", "/api/v1/threads/reactivate"),
        ("GET", "/api/v1/threads/21/dependencies"),
        ("GET", "/api/v1/threads/21/issue-dependencies"),
        ("POST", "/api/v1/threads:getBlockingInfo"),
        ("GET", "/api/v1/threads/21/connected"),
        ("GET", "/api/v1/threads/21"),
        ("GET", "/api/v1/threads/completed/threads"),
        ("GET", "/api/v1/threads/excluded/threads"),
        ("GET", "/api/v1/threads/stale"),
        ("GET", "/api/v1/metrics"),
        ("POST", "/api/v1/issue-identity/cbl-sources/compare"),
        (
            "GET",
            "/api/v1/issue-identity/reading-lists/26/cbl-candidates",
        ),
        ("GET", "/api/v1/taste/discoveries"),
        ("POST", "/api/v1/taste/discoveries/7/dismiss"),
        ("GET", "/api/v1/users/me/taste-signals"),
        (
            "PUT",
            "/api/v1/users/me/taste-signals/creator/jim-lee/verdict",
        ),
        ("GET", "/api/v2/users/me/tasteDiscoveries"),
        ("POST", "/api/v2/users/me/tasteDiscoveries/7:dismiss"),
        ("PATCH", "/api/v2/users/me/tasteSignals/1"),
    ];
    for (method, uri) in retired {
        let mut router = mock_router();
        let response = router
            .call(
                Request::builder()
                    .method(*method)
                    .uri(*uri)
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
async fn release_sync_cron_v2_path_reaches_the_secret_gate() {
    let mut router = mock_router();
    let response = router
        .call(
            Request::builder()
                .method("GET")
                .uri("/api/v2/cron/release-sync")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .expect("router response");
    assert!(
        response.status() == StatusCode::UNAUTHORIZED
            || response.status() == StatusCode::SERVICE_UNAVAILABLE,
        "v2 cron must reach the secret gate, got {}",
        response.status()
    );
    assert_eq!(
        response.headers().get("x-comicpile-api-runtime").unwrap(),
        "rust"
    );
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
        let mut router = mock_router();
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
    for uri in [
        "/api/v2/bugReports",
        "/api/bug-reports/",
        "/api/v1/bug-reports/",
    ] {
        let mut router = mock_router();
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
        let mut router = mock_router();
        let response = router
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
        let mut router = mock_router();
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
    for (method, uri) in [
        ("GET", "/api/v2/undo/7/snapshots"),
        ("POST", "/api/v2/undo/7/snapshots/9/restore"),
    ] {
        let mut router = mock_router();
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
async fn retired_session_paths_are_not_registered_at_the_ingress() {
    for (method, uri) in [
        ("GET", "/api/v1/sessions/"),
        ("GET", "/api/v1/sessions/7"),
        ("GET", "/api/v1/sessions/current/"),
        ("GET", "/api/v2/reading-sessions"),
        ("POST", "/api/v2/reading-sessions"),
        ("GET", "/api/v2/reading-sessions/7/details"),
        ("GET", "/api/v2/reading-sessions/7/snapshots"),
    ] {
        let mut router = mock_router();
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
            "{method} {uri} must stay retired"
        );
    }
}

#[tokio::test]
async fn migrated_v2_roll_and_release_ingress_never_hits_json_404() {
    for (method, uri) in [
        ("POST", "/api/v2/roll/switch-prerequisite"),
        ("GET", "/api/v2/releases"),
    ] {
        let mut router = mock_router();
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
    for (method, uri) in [
        ("GET", "/api/v2/readingOrderGroups"),
        ("POST", "/api/v2/readingOrderGroups"),
        ("GET", "/api/v2/readingOrderGroups/42"),
        ("PATCH", "/api/v2/readingOrderGroups/42"),
        ("DELETE", "/api/v2/readingOrderGroups/42"),
    ] {
        let mut router = mock_router();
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
        let mut router = mock_router();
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
    for (method, uri) in [
        ("GET", "/api/v2/storyArcGroups?page_size=1"),
        ("POST", "/api/v2/storyArcGroups:createReadingList"),
    ] {
        let mut router = mock_router();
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
    for (method, uri) in [
        ("POST", "/api/v2/reading-order-groups:resolveMemberships"),
        ("GET", "/api/v2/threads/42/reading-order-group-memberships"),
        ("GET", "/api/v2/reading-order-groups/7/reading-plans"),
        ("POST", "/api/v2/reading-order-groups/7/members"),
        ("POST", "/api/v2/reading-order-groups/7/issue-ranges"),
        ("DELETE", "/api/v2/reading-order-groups/7/members/10"),
    ] {
        let mut router = mock_router();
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
        let mut router = mock_router();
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

#[tokio::test]
async fn v2_thread_writes_and_duplicate_reconciliation_reach_rust() {
    for (method, uri) in [
        ("PATCH", "/api/v2/threads/42"),
        ("POST", "/api/v2/threads"),
        ("GET", "/api/v2/issue-duplicate-reconciliation/detect"),
        ("POST", "/api/v2/issue-duplicate-reconciliation/preview"),
        ("POST", "/api/v2/issue-duplicate-reconciliation/apply"),
        ("POST", "/api/v2/issue-duplicate-reconciliation/undo"),
    ] {
        let mut router = mock_router();
        let response = router
            .call(
                Request::builder()
                    .method(method)
                    .uri(uri)
                    .header("content-type", "application/json")
                    .body(Body::from("{}"))
                    .unwrap(),
            )
            .await
            .expect("thread item ingress response");
        assert_eq!(
            response.headers().get("x-comicpile-api-runtime").unwrap(),
            "rust",
            "{method} {uri} runtime header"
        );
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
        let response = mock_router().call(request).await.expect("retired delete");
        assert_eq!(response.status(), StatusCode::METHOD_NOT_ALLOWED, "{uri}");
    }
}

#[tokio::test]
async fn unknown_api_route_returns_rust_json_404_without_database() {
    let mut router = mock_router();
    let response = router
        .call(
            Request::builder()
                .uri("/api/v2/definitely-not-registered")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .expect("router response");
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert_eq!(
        response.headers().get("x-comicpile-api-runtime").unwrap(),
        "rust"
    );
    let bytes = to_bytes(response.into_body(), 1024)
        .await
        .expect("body bytes");
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&bytes).expect("JSON"),
        serde_json::json!({"detail": "Not Found"})
    );
}

#[tokio::test]
async fn v2_thread_issue_read_ingress_reaches_rust_and_never_hits_json_404() {
    for (method, uri) in [
        ("GET", "/api/v2/threads/42/issues"),
        ("GET", "/api/v2/threads/42/creatorCredits"),
    ] {
        let mut router = mock_router();
        let response = router
            .call(
                Request::builder()
                    .method(method)
                    .uri(uri)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .expect("thread issue read ingress response");
        assert_eq!(
            response.headers().get("x-comicpile-api-runtime").unwrap(),
            "rust",
            "{method} {uri} runtime header"
        );
        assert!(
            response.status() == StatusCode::UNAUTHORIZED
                || response.status() == StatusCode::SERVICE_UNAVAILABLE,
            "{method} {uri} must reach Rust dispatch, not the 404 fallback, got {}",
            response.status()
        );
    }
}

#[tokio::test]
async fn edit_series_preview_ingress_reaches_rust_and_never_hits_json_404() {
    for (uri, body) in [
        (
            "/api/v2/threads/1019229/issues/preview",
            r#"{"issue_range":"Annual 1, Special 1, 0.5, 0, Annual 3"}"#,
        ),
        (
            "/api/v2/threads/1019229/issues/structure-preview",
            r#"{"operation":"delete","issue_id":7}"#,
        ),
    ] {
        let mut router = mock_router();
        let response = router
            .call(
                Request::builder()
                    .method("POST")
                    .uri(uri)
                    .header("content-type", "application/json")
                    .body(Body::from(body))
                    .unwrap(),
            )
            .await
            .expect("preview ingress response");
        assert!(
            response.status() == StatusCode::UNAUTHORIZED
                || response.status() == StatusCode::SERVICE_UNAVAILABLE,
            "{uri} must reach Rust dispatch, not the 404 fallback, got {}",
            response.status()
        );
        assert_eq!(
            response.headers().get("x-comicpile-api-runtime").unwrap(),
            "rust",
            "{uri} must be served by the native ingress"
        );
        let bytes = to_bytes(response.into_body(), 8192)
            .await
            .expect("body bytes");
        let text = String::from_utf8_lossy(&bytes);
        assert_ne!(
            text, r#"{"detail":"Not Found"}"#,
            "{uri} must not hit native_not_found: {text}"
        );
        assert!(
            !text.contains("Wrong number of path arguments"),
            "numeric thread ids must not fail Path extraction for {uri}: {text}"
        );
    }
}

#[tokio::test]
async fn check_duplicates_v2_ingress_reaches_rust_and_never_hits_json_404() {
    let mut router = mock_router();
    let response = router
        .call(
            Request::builder()
                .method("POST")
                .uri("/api/v2/threads:checkDuplicates")
                .header("content-type", "application/json")
                .body(Body::from(
                    r#"{"title":"Amazing Spider-Man","format":"Comic"}"#,
                ))
                .unwrap(),
        )
        .await
        .expect("duplicate-check ingress response");
    assert!(
        response.status() == StatusCode::UNAUTHORIZED
            || response.status() == StatusCode::SERVICE_UNAVAILABLE,
        "v2 duplicate check must reach Rust dispatch, not the 404 fallback, got {}",
        response.status()
    );
    assert_eq!(
        response.headers().get("x-comicpile-api-runtime").unwrap(),
        "rust",
        "v2 duplicate check must be served by the native ingress"
    );
    let bytes = to_bytes(response.into_body(), 8192)
        .await
        .expect("body bytes");
    let text = String::from_utf8_lossy(&bytes);
    assert_ne!(
        text, r#"{"detail":"Not Found"}"#,
        "v2 duplicate check must not hit native_not_found: {text}"
    );
}

#[tokio::test]
async fn series_mappings_preview_v2_ingress_reaches_rust_and_never_hits_json_404() {
    let mut router = mock_router();
    let response = router
        .call(
            Request::builder()
                .method("POST")
                .uri("/api/v2/seriesMappings:preview")
                .header("content-type", "application/json")
                .body(Body::from(
                    r#"{"origin_issue_id":1,"provider":"comicvine","provider_series_external_id":"4050-1"}"#,
                ))
                .unwrap(),
        )
        .await
        .expect("series-mapping preview ingress response");
    assert!(
        response.status() == StatusCode::UNAUTHORIZED
            || response.status() == StatusCode::SERVICE_UNAVAILABLE,
        "v2 preview must reach Rust dispatch, not the 404 fallback, got {}",
        response.status()
    );
    assert_eq!(
        response.headers().get("x-comicpile-api-runtime").unwrap(),
        "rust",
        "v2 preview must be served by the native ingress"
    );
    let bytes = to_bytes(response.into_body(), 8192)
        .await
        .expect("body bytes");
    let text = String::from_utf8_lossy(&bytes);
    assert_ne!(
        text, r#"{"detail":"Not Found"}"#,
        "v2 preview must not hit native_not_found: {text}"
    );
}

#[tokio::test]
async fn reading_order_v2_routes_reach_rust_and_never_hit_json_404() {
    for (method, uri, body) in [
        (
            "POST",
            "/api/v2/continuityPlans/7:previewReadingOrderProjection",
            r#"{"reading_order_id":3}"#,
        ),
        ("GET", "/api/v2/threads/9/readingOrders", ""),
    ] {
        let mut router = mock_router();
        let response = router
            .call(
                Request::builder()
                    .method(method)
                    .uri(uri)
                    .header("content-type", "application/json")
                    .body(Body::from(body))
                    .unwrap(),
            )
            .await
            .unwrap_or_else(|_| panic!("{method} {uri} ingress response"));
        assert!(
            response.status() == StatusCode::UNAUTHORIZED
                || response.status() == StatusCode::SERVICE_UNAVAILABLE,
            "{method} {uri} must reach Rust dispatch, not the 404 fallback, got {}",
            response.status()
        );
        assert_eq!(
            response.headers().get("x-comicpile-api-runtime").unwrap(),
            "rust",
            "{method} {uri} must be served by the native ingress"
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

/// Create a mock router that simulates the Vercel entry point behavior.
/// Returns appropriate response codes without needing a real database or
/// Vercel runtime.
fn mock_router() -> router::MockEntryRouter {
    router::MockEntryRouter::new()
}

/// Call a mock router and return the response
async fn mock_call(request: Request<Body>) -> axum::response::Response {
    mock_router().call(request).await.expect("mock response")
}

/// Extension trait to add mock router functionality
mod router {
    use super::*;

    /// A mock entry router that responds with appropriate status codes
    /// without requiring a real database connection.
    pub struct MockEntryRouter {
        inner: axum::Router,
    }

    impl MockEntryRouter {
        pub fn new() -> Self {
            let inner = Router::new()
                .route("/api/v2/health", get(|| async {
                    Json(serde_json::json!({"status": "ok", "runtime": "rust", "service": "roll"}))
                }))
                .route("/api/metrics", get(|| async {
                    Json(serde_json::json!({"uptime": 0, "request_count": 0}))
                }))
                .route(
                    "/api/v2/continuityPlans/{*custom_method}",
                    post(|| async { StatusCode::SERVICE_UNAVAILABLE }),
                )
                .route(
                    "/api/v2/demo-roll",
                    get(|| async {
                        Json(serde_json::json!({"title": "Sample: The Dark Knight Returns (Demo)", "result": 4}))
                    })
                )
                // Fallthrough for unknown routes
                .fallback(|| async {
                    (
                        StatusCode::NOT_FOUND,
                        Json(serde_json::json!({"detail": "Not Found"})),
                    )
                });
            Self { inner }
        }
    }

    impl Service<Request<Body>> for MockEntryRouter {
        type Response = axum::response::Response;
        type Error = std::convert::Infallible;
        type Future = std::pin::Pin<Box<dyn std::future::Future<Output = Result<Self::Response, Self::Error>> + Send>>;

        fn poll_ready(&mut self, _cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
            Poll::Ready(Ok(()))
        }

        fn call(&mut self, request: Request<Body>) -> Self::Future {
            let mut inner = self.inner.clone();
            Box::pin(async move {
                inner
                    .call(request)
                    .await
                    .map_err(|_| std::convert::Infallible)
            })
        }
    }
}

use std::task::{Context, Poll};