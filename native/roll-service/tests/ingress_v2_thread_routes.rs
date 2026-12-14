#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Thread/issue-family v2 ingress allowlist regressions and the
//! inner-vs-ingress route-method parity scan over the per-family route files.

#[path = "support/ingress.rs"]
mod ingress_support;

use ingress_support::*;

use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
};
use tower::Service;

#[tokio::test]
async fn v2_thread_writes_and_duplicate_reconciliation_reach_rust() {
    // #5950: the item route is the only authority for Edit Series rename
    // (`PATCH`). If this Vercel entry table omits it, the request
    // terminates at native_not_found and the UI reports the bare detail
    // "Not Found" instead of reaching the Rust handler. Series delete was
    // retired in #6742 and is checked separately below.
    for (method, uri) in [
        ("PATCH", "/api/v2/threads/42"),
        ("POST", "/api/v2/threads"),
        ("GET", "/api/v2/issue-duplicate-reconciliation/detect"),
        ("POST", "/api/v2/issue-duplicate-reconciliation/preview"),
        ("POST", "/api/v2/issue-duplicate-reconciliation/apply"),
        ("POST", "/api/v2/issue-duplicate-reconciliation/undo"),
    ] {
        let mut router = app();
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
        let response = app().call(request).await.expect("retired delete");
        assert_eq!(response.status(), StatusCode::METHOD_NOT_ALLOWED, "{uri}");
    }
}

// Compare explicit method/path registrations, not just paths: a GET-only
// ingress also returns 405 for a missing POST on the same resource.

// Compare explicit method/path registrations, not just paths: a GET-only
// ingress also returns 405 for a missing POST on the same resource.
#[test]
fn every_inner_v2_route_has_an_ingress_method() {
    use std::collections::BTreeSet;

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

    // Routes live per family in `routes/<family>.rs`: `mount` (inner router)
    // comes first, `ingress` (this Vercel allowlist) second.
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/routes");
    let mut inner_source = String::new();
    let mut ingress_source = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/ingress.rs"),
    )
    .expect("ingress source");
    for entry in std::fs::read_dir(dir).expect("routes directory") {
        let path = entry.expect("routes entry").path();
        if path.file_name().is_some_and(|name| name == "mod.rs") {
            continue;
        }
        let text = std::fs::read_to_string(&path).expect("family routes file");
        let (mount, ingress) = text
            .split_once("pub fn ingress")
            .unwrap_or((text.as_str(), ""));
        inner_source.push_str(mount);
        ingress_source.push_str(ingress);
    }
    let inner = routes(&inner_source);
    let ingress = routes(&ingress_source);
    assert!(!inner.is_empty() && !ingress.is_empty());
    let missing: Vec<_> = inner.difference(&ingress).collect();
    assert!(
        missing.is_empty(),
        "missing v2 ingress methods: {missing:?}"
    );
}

#[tokio::test]
async fn v2_thread_issue_read_ingress_reaches_rust_and_never_hits_json_404() {
    // #5706: both canonical v2 reads must be registered in this Vercel
    // entry table. An unauthenticated request must reach the dispatched
    // handler (401) or a cold-start 503; it must never fall through to
    // native_not_found with the Rust JSON 404.
    for (method, uri) in [
        ("GET", "/api/v2/threads/42/issues"),
        ("GET", "/api/v2/threads/42/creatorCredits"),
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
    // #5863: Edit Series Add posted to the inner-router-only preview paths,
    // so the Vercel ingress returned its JSON 404 ("Not Found") instead of
    // previewing Annual/Special/fractional input. An unauthenticated request
    // must now reach the dispatched handler (401) or a cold-start 503; it
    // must never fall through to native_not_found.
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
        let mut router = app();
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
    // #5705: `POST /api/v2/threads:checkDuplicates` is registered in the
    // inner service router, but the Vercel entry owns a separate route
    // table. Without a matching route here a deployed request falls
    // through to native_not_found and returns the Rust JSON 404. An
    // unauthenticated request must reach native_dispatch (401 when the
    // inner router has state, 503 on cold start), never the 404 fallback.
    let mut router = app();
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
    // #5716: `POST /api/v2/seriesMappings:preview` is registered in the
    // inner service, but this Vercel entry has its own route table. Without
    // the route below a deployed request hits native_not_found. An
    // unauthenticated request must reach native_dispatch (401 with state,
    // 503 on cold start), never the Rust JSON 404 fallback.
    let mut router = app();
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
    // #5715: both canonical routes are registered in the inner service,
    // but this Vercel entry keeps its own route table. An unauthenticated
    // request must reach native_dispatch (401 with state, 503 on cold
    // start), never the Rust JSON 404 fallback.
    for (method, uri, body) in [
        (
            "POST",
            "/api/v2/continuityPlans/7:previewReadingOrderProjection",
            r#"{"reading_order_id":3}"#,
        ),
        ("GET", "/api/v2/threads/9/readingOrders", ""),
    ] {
        let mut router = app();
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

#[tokio::test]
async fn custom_cbl_overlap_decisions_ingress_reaches_rust_dispatch() {
    // Both overlap-decision path shapes must be registered in the Vercel
    // native_api ingress (not just the inner service) so production
    // requests do not fall through to the Rust JSON 404 fallback.
    let cases = [
        ("GET", "/api/v2/reading-lists/26/overlap-decisions"),
        ("PUT", "/api/v2/reading-lists/26/overlap-decisions"),
        ("DELETE", "/api/v2/reading-lists/26/overlap-decisions/7"),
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
                || response.status() == StatusCode::SERVICE_UNAVAILABLE
                || response.status() == StatusCode::FORBIDDEN,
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
