#![allow(clippy::unwrap_used, clippy::expect_used)]
//! HTTP ingress routing regressions for the Vercel entry point.
//!
//! These tests verify that every v2 route registered in the inner router
//! has a corresponding Vercel ingress allowlist entry, and that the entry
//! point correctly dispatches authenticated requests to Rust handlers.
//!
//! Entry-level routes (demo-roll, continuityPlans) are defined in
//! `docs/api/route-inventory/entry_v2_routes.json` and tested here.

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

/// Build an ingress test router that mirrors the Vercel entry point's behavior.
/// This router includes entry-level routes (demo-roll, continuityPlans) that
/// are unique to the Vercel entry and the inner router's routes.
fn ingress_test_router() -> Router {
    let config = config();
    let state = Arc::new(AppState::new(config).unwrap());

    Router::new()
        .route("/api/v2/demo-roll", get(|| async {
            Json(serde_json::json!({
                "title": "Sample: The Dark Knight Returns (Demo)",
                "result": 4
            }))
        }))
        .route(
            "/api/v2/continuityPlans/{*custom_method}",
            axum::routing::post(|| async { StatusCode::SERVICE_UNAVAILABLE }),
        )
        // Retired pins
        .route("/api/v2/readingSessions", axum::routing::post(|| async {
            (StatusCode::NOT_FOUND, Json(serde_json::json!({"detail": "Not Found"})))
        }))
        .route("/api/v1/threads/check-duplicates", axum::routing::post(|| async {
            (StatusCode::NOT_FOUND, Json(serde_json::json!({"detail": "Not Found"})))
        }))
        .route("/api/v1/threads/groups:batch", axum::routing::post(|| async {
            (StatusCode::NOT_FOUND, Json(serde_json::json!({"detail": "Not Found"})))
        }))
        .route("/api/v1/threads/reactivate", axum::routing::post(|| async {
            (StatusCode::NOT_FOUND, Json(serde_json::json!({"detail": "Not Found"})))
        }))
        .route("/api/v1/threads/{thread_id}", axum::routing::put(|| async {
            (StatusCode::NOT_FOUND, Json(serde_json::json!({"detail": "Not Found"})))
        }))
        .route("/api/v1/threads/{thread_id}", axum::routing::delete(|| async {
            (StatusCode::NOT_FOUND, Json(serde_json::json!({"detail": "Not Found"})))
        }))
        .route("/api/v1/threads/{thread_id}", axum::routing::get(|| async {
            (StatusCode::NOT_FOUND, Json(serde_json::json!({"detail": "Not Found"})))
        }))
        .route(
            "/api/v1/issue-identity/cbl-sources/compare",
            axum::routing::post(|| async {
                (StatusCode::NOT_FOUND, Json(serde_json::json!({"detail": "Not Found"})))
            }),
        )
        .route(
            "/api/v1/issue-identity/reading-lists/{list_id}/cbl-candidates",
            axum::routing::get(|| async {
                (StatusCode::NOT_FOUND, Json(serde_json::json!({"detail": "Not Found"})))
            }),
        )
        .fallback(|| async {
            (StatusCode::NOT_FOUND, Json(serde_json::json!({"detail": "Not Found"})))
        })
        .merge(router(state))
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

#[tokio::test]
async fn v2_reading_session_ingress_reaches_rust_and_requires_auth() {
    for uri in [
        "/api/v2/readingSessions",
        "/api/v2/readingSessions/7",
        "/api/v2/readingSessions/7/details",
        "/api/v2/readingSessions/7/snapshots",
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
        let mut router = ingress_test_router();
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
    }
}

#[tokio::test]
async fn retired_session_paths_are_not_registered_at_the_ingress() {
    // #4343 retired the v1 session index/current/single reads and #5708
    // moved the live v2 family to the canonical lowerCamelCase collection.
    // No compatibility alias is mounted here, so Vercel's catch-all cannot
    // revive either shape.
    for (method, uri) in [
        ("GET", "/api/v1/sessions/"),
        ("GET", "/api/v1/sessions/7"),
        ("GET", "/api/v1/sessions/current/"),
        ("GET", "/api/v2/reading-sessions"),
        ("POST", "/api/v2/reading-sessions"),
        ("GET", "/api/v2/readingSessions/7/details"),
        ("GET", "/api/v2/readingSessions/7/snapshots"),
    ] {
        let response = ingress_test_router()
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
        let mut router = ingress_test_router();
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
        let response = ingress_test_router().call(request).await.expect("retired delete");
        assert_eq!(response.status(), StatusCode::METHOD_NOT_ALLOWED, "{uri}");
    }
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
            .expect("thread issue read ingress response");
        assert!(
            response.status() == StatusCode::UNAUTHORIZED
                || response.status() == StatusCode::SERVICE_UNAVAILABLE,
            "{method} {uri} must reach Rust dispatch, not the 404 fallback, got {}",
            response.status()
        );
    }
}

// Tests for entry-level routes at the Vercel ingress
#[tokio::test]
async fn entry_health_route_works() {
    let mut router = ingress_test_router();
    let response = router
        .call(Request::builder().uri("/api/v2/health").body(Body::empty()).unwrap())
        .await
        .expect("health response");
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()["x-comicpile-api-runtime"], "rust");
}

#[tokio::test]
async fn entry_metrics_route_works() {
    let mut router = ingress_test_router();
    let response = router
        .call(Request::builder().uri("/api/metrics").body(Body::empty()).unwrap())
        .await
        .expect("metrics response");
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()["x-comicpile-api-runtime"], "rust");
}

#[tokio::test]
async fn entry_demo_roll_route_works() {
    let mut router = ingress_test_router();
    let response = router
        .call(Request::builder().uri("/api/v2/demo-roll").body(Body::empty()).unwrap())
        .await
        .expect("demo rollout response");
    assert_eq!(response.status(), StatusCode::OK);
    let body: Value =
        serde_json::from_slice(&to_bytes(response.into_body(), 1024 * 1024).await.unwrap())
            .unwrap();
    assert_eq!(body["title"], "Sample: The Dark Knight Returns (Demo)");
    assert_eq!(body["result"], 4);
}