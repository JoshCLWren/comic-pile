#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Retired-route ingress pins, unknown-route fallback, cache policy and the
//! database-free probes (health/metrics) of the service-owned ingress router.

#[path = "support/ingress.rs"]
mod ingress_support;

use comicpile_roll_service::{auth::BackgroundTasks, ingress::NativeVercelService};
use ingress_support::*;
use vercel_runtime::{AppState as VercelState, LogContext};

use axum::routing::get;
use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
    Router,
};
use serde_json::Value;
use tower::Service;

#[tokio::test]
async fn retired_unowned_legacy_aliases_return_json_404_at_ingress() {
    // #5958/#5934: retired routes must terminate at the Rust JSON 404.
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
        // #5979: thread dependency/blocking/connected aliases retired.
        // The `{thread_id}:getBlockingInfo` action shares the still-owned
        // dispatcher and is covered by the DB-backed retirement test.
        ("GET", "/api/v1/threads/21/dependencies"),
        ("GET", "/api/v1/threads/21/issue-dependencies"),
        ("POST", "/api/v1/threads:getBlockingInfo"),
        ("GET", "/api/v1/threads/21/connected"),
        // #5972: obsolete v1 thread reads retired; the canonical reads are
        // the v2 Thread resource and the v2 list collection filters.
        ("GET", "/api/v1/threads/21"),
        ("GET", "/api/v1/threads/completed/threads"),
        ("GET", "/api/v1/threads/excluded/threads"),
        ("GET", "/api/v1/threads/stale"),
        // #6766: the v1 thread action dispatcher and dependency-order-check
        // are retired; the dispatcher path is an explicit 404 tombstone.
        ("POST", "/api/v1/threads/21"),
        ("POST", "/api/v1/threads/21:setCurrentIssue"),
        ("POST", "/api/v1/threads/21:migrateToIssues"),
        ("POST", "/api/v1/threads/21:migrateToIssuesSimple"),
        ("GET", "/api/v1/threads/21/dependency-order-check"),
        // #6766: the v1 CBL discovery and catalog reads are retired.
        ("GET", "/api/v1/issue-identity/cbl-sources"),
        ("GET", "/api/v1/issue-identity/cbl-sources/7"),
        (
            "GET",
            "/api/v1/issue-identity/cbl-sources/by-comicvine-issue/4000-1",
        ),
        ("GET", "/api/v1/issue-identity/cbl-sources/folders"),
        ("GET", "/api/v1/issue-identity/cbl-sources/browse"),
        ("GET", "/api/v1/metrics"),
        // #6502: the v1 CBL comparison POST and the v1 reading-list
        // candidate read are retired; their tombstones overlap the
        // still-owned candidate/cbl-sources routes and must answer the
        // Rust JSON 404, never dispatch to a removed handler.
        ("POST", "/api/v1/issue-identity/cbl-sources/compare"),
        (
            "GET",
            "/api/v1/issue-identity/reading-lists/26/cbl-candidates",
        ),
        // #6284: the dead Roll taste surface is retired. Its read, dismiss
        // and verdict aliases (v1 and v2) must terminate at the Rust JSON
        // 404 rather than dispatch to a removed handler.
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
        let mut router = app();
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
    // #5958: the real Vercel Cron now calls the v2 path. Without a matching
    // ingress route it would fall through to the JSON 404 rather than the
    // CRON_SECRET gate, so proving "not 404" here is the parity assertion.
    let mut router = app();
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
async fn retired_session_paths_are_not_registered_at_the_ingress() {
    // #4343 retired the v1 session index/current/single reads and #5708
    // moved the live v2 family to the canonical lowerCamelCase collection.
    // No compatibility alias is mounted here, so Vercel's catch-all cannot
    // revive either shape. #5886 then retired the v2 read-only session and
    // snapshot reads too, with no renamed compatibility alias.
    for (method, uri) in [
        ("GET", "/api/v2/readingSessions"),
        ("POST", "/api/v2/readingSessions"),
        ("GET", "/api/v2/readingSessions/7"),
        ("GET", "/api/v2/readingSessions/7/details"),
        ("GET", "/api/v2/readingSessions/7/snapshots"),
        ("GET", "/api/v2/undo/7/snapshots"),
        ("GET", "/api/v1/sessions/"),
        ("GET", "/api/v1/sessions/7"),
        ("GET", "/api/v1/sessions/current/"),
        ("GET", "/api/v2/reading-sessions"),
        ("POST", "/api/v2/reading-sessions"),
        ("GET", "/api/v2/reading-sessions/7/details"),
        ("GET", "/api/v2/reading-sessions/7/snapshots"),
    ] {
        let response = app()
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
async fn retired_roll_bootstrap_and_session_initialization_return_json_404() {
    // #4299/#4340: retired Roll routes answer a JSON 404, not 401.
    for (method, uri) in [
        ("GET", "/api/v2/roll/bootstrap?timezone=America%2FChicago"),
        ("POST", "/api/v2/readingSessions"),
        ("POST", "/api/v2/roll/dismiss-pending"),
    ] {
        let mut router = app();
        let response = router
            .call(
                Request::builder()
                    .method(method)
                    .uri(uri)
                    .header("authorization", "Bearer synthetic-test-token")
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
async fn unknown_api_route_returns_rust_json_404_without_database() {
    let mut router = app();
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
        serde_json::from_slice::<Value>(&bytes).expect("JSON"),
        serde_json::json!({"detail": "Not Found"})
    );
}

#[tokio::test]
async fn native_probe_serves_json_without_config_or_database() {
    let mut router = app();
    let request = Request::builder()
        .method("GET")
        .uri("/api/v2/health")
        .body(Body::empty())
        .expect("valid request");
    let response = router.call(request).await.expect("health response");
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response.headers().get("x-comicpile-api-runtime"),
        Some(&axum::http::HeaderValue::from_static("rust"))
    );
    assert_eq!(
        response.headers().get(header::CONTENT_TYPE),
        Some(&axum::http::HeaderValue::from_static("application/json"))
    );
    let body = to_bytes(response.into_body(), 1024)
        .await
        .expect("health JSON");
    let health: serde_json::Value = serde_json::from_slice(&body).expect("valid JSON");
    assert_eq!(health["status"], "ok");
    assert_eq!(health["runtime"], "rust");
    assert_eq!(health["service"], "roll");
    assert_eq!(
        health["build"]["revision"],
        ingress_support::test_build_info().revision
    );
    assert!(health["build"]["compiler"]
        .as_str()
        .unwrap()
        .starts_with("rustc "));
    assert_eq!(
        health["build"]["lock_sha256"],
        ingress_support::test_build_info().lock_sha256
    );
    assert_eq!(health["build"]["lock_sha256"].as_str().unwrap().len(), 64);
    assert_eq!(health["build"]["package"], env!("CARGO_PKG_NAME"));
    let executable = std::env::current_exe().expect("current executable");
    assert_eq!(
        health["process"]["executable"],
        executable.file_name().unwrap().to_string_lossy().as_ref()
    );
    assert_eq!(health["process"]["os"], std::env::consts::OS);
    assert_eq!(health["process"]["arch"], std::env::consts::ARCH);
}

#[tokio::test]
async fn vercel_service_propagates_the_wait_until_tracker_to_handlers() {
    async fn probe(parts: axum::http::request::Parts) -> StatusCode {
        if parts.extensions.get::<BackgroundTasks>().is_some() {
            StatusCode::OK
        } else {
            StatusCode::INTERNAL_SERVER_ERROR
        }
    }

    #[cfg(unix)]
    let log_context = LogContext::new(None, None, None);
    #[cfg(not(unix))]
    let log_context = LogContext::new();

    let mut service = NativeVercelService::new(Router::new().route("/probe", get(probe)));
    let request = Request::builder()
        .method("GET")
        .uri("/probe")
        .body(Body::empty())
        .expect("valid probe request");
    let response = Service::call(&mut service, (VercelState::new(log_context), request))
        .await
        .expect("vercel service response");
    assert_eq!(
        response.status(),
        StatusCode::OK,
        "handlers must receive the invocation's tracked background registrar"
    );
}

#[tokio::test]
async fn ingress_health_and_unknown_paths_are_never_cached() {
    for (path, status) in [
        ("/api/v2/health", StatusCode::OK),
        ("/api/v2/nonexistent-cache-test", StatusCode::NOT_FOUND),
    ] {
        let response = app()
            .call(
                Request::builder()
                    .uri(path)
                    .header(header::IF_NONE_MATCH, "*")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .expect("ingress response");
        assert_eq!(response.status(), status);
        assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
        assert!(!response.headers().contains_key(header::ETAG));
    }
}

#[tokio::test]
async fn retired_session_reads_stay_not_found_without_dispatch_state() {
    // Match the Vercel shim's configuration failure rather than providing
    // dummy AppState, which would hide an unintended dispatch.
    let mut app =
        comicpile_roll_service::ingress::ingress_app_with_dispatch(test_build_info(), || async {
            StatusCode::SERVICE_UNAVAILABLE
        });
    for uri in [
        "/api/v2/readingSessions?page_size=2",
        "/api/v2/readingSessions/7",
        "/api/v2/readingSessions/7/details",
        "/api/v2/readingSessions/7/snapshots",
        "/api/v2/undo/7/snapshots",
    ] {
        for method in ["GET", "HEAD"] {
            let response = app
                .call(
                    Request::builder()
                        .method(method)
                        .uri(uri)
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::NOT_FOUND, "{method} {uri}");
            if method == "GET" {
                assert_eq!(response.headers()[header::CONTENT_TYPE], "application/json");
                let body = to_bytes(response.into_body(), 1024).await.unwrap();
                assert_eq!(
                    serde_json::from_slice::<Value>(&body).unwrap(),
                    serde_json::json!({"detail": "Not Found"})
                );
            }
        }
    }
    // #3230: the session-keyed undo restore is tombstoned at the ingress
    // like the reads above, so it answers the JSON 404 before dispatch
    // state is ever resolved (not the pre-retirement 503).
    let restore = app
        .call(
            Request::builder()
                .method("POST")
                .uri("/api/v2/undo/7/snapshots/3/restore")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(restore.status(), StatusCode::NOT_FOUND);
    assert_eq!(restore.headers()[header::CONTENT_TYPE], "application/json");
    let body = to_bytes(restore.into_body(), 1024).await.unwrap();
    assert_eq!(
        serde_json::from_slice::<Value>(&body).unwrap(),
        serde_json::json!({"detail": "Not Found"})
    );
}
