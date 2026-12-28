//! Unit tests for the crate-root router and middleware (formerly inline in
//! `lib.rs`). Declared from `lib.rs` as `#[cfg(test)] mod tests` via an
//! explicit path, so test paths stay `tests::*` exactly as before.

use super::*;
use crate::request_timeout::request_timeout_for;
use axum::body::{to_bytes, Body};
use axum::Json;
use tower::ServiceExt;

#[test]
fn release_sync_ingress_deadline_exceeds_handler_budget() {
    let default = Duration::from_secs(3);
    let bound = request_timeout_for("/api/v2/cron/release-sync", default);
    assert!(
        bound > release_sync::CRON_MAX_DURATION,
        "the release-sync ingress deadline must be reachable after the handler budget"
    );
    assert_eq!(
        bound,
        release_sync::CRON_MAX_DURATION + Duration::from_secs(10)
    );
    for roster_read in [
        "/api/v2/comicvine/series/42/issues",
        "/api/v2/comicvine/resolve",
    ] {
        assert_eq!(
            request_timeout_for(roster_read, default),
            comicvine_v2::ROSTER_REQUEST_DEADLINE,
            "{roster_read}"
        );
    }
    assert_eq!(
        request_timeout_for("/api/v2/comicvine/search/series", default),
        default
    );
    assert_eq!(
        request_timeout_for("/api/v2/comicvine/series:import", default),
        Duration::from_secs(120)
    );
    assert_eq!(
        request_timeout_for("/api/v2/comicvine/series/42/import-status", default),
        default
    );
    assert_eq!(
        request_timeout_for("/api/v2/roll/die-state", default),
        default
    );
}

#[tokio::test]
async fn timeout_cancels_work_and_returns_json() {
    let config = Config::from_lookup(|name| match name {
        "RUST_ROLL_DATABASE_URL" => Some("postgresql://localhost/unused".into()),
        "RUST_ROLL_JWT_SECRET" => Some("synthetic-secret".into()),
        "RUST_ROLL_REQUEST_TIMEOUT_MS" => Some("10".into()),
        _ => None,
    })
    .unwrap();
    let state = Arc::new(AppState::new(config).unwrap());
    let app = Router::new()
        .route(
            "/slow",
            get(|| async {
                std::future::pending::<()>().await;
                "unexpected success"
            }),
        )
        .layer(middleware::from_fn_with_state(state, bound_request));
    let response = app
        .oneshot(Request::builder().uri("/slow").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(
        to_bytes(response.into_body(), 4096).await.unwrap(),
        r#"{"detail":"Request timed out"}"#
    );
}

#[tokio::test]
async fn retired_v1_membership_routes_return_404_in_inner_router() {
    let config = Config::from_lookup(|name| match name {
        "RUST_ROLL_DATABASE_URL" => Some("postgresql://localhost/unused".into()),
        "RUST_ROLL_JWT_SECRET" => Some("synthetic-secret".into()),
        _ => None,
    })
    .unwrap();
    let state = Arc::new(AppState::new(config).unwrap());
    for (method, uri) in [
        ("POST", "/api/v1/threads/groups:batch"),
        ("GET", "/api/v1/reading-order-groups/threads/42/groups"),
        ("GET", "/api/v1/reading-order-groups/7/plans"),
        ("POST", "/api/v1/reading-order-groups/7/members"),
        ("POST", "/api/v1/reading-order-groups/7/issue-ranges"),
        ("DELETE", "/api/v1/reading-order-groups/7/members/10"),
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
            "{method} {uri}"
        );
    }
}

#[tokio::test]
async fn retired_unowned_legacy_routes_return_404_in_inner_router() {
    // #5958: inner-router parity with the Vercel ingress negative probes.
    let config = Config::from_lookup(|name| match name {
        "RUST_ROLL_DATABASE_URL" => Some("postgresql://localhost/unused".into()),
        "RUST_ROLL_JWT_SECRET" => Some("synthetic-secret".into()),
        _ => None,
    })
    .unwrap();
    let state = Arc::new(AppState::new(config).unwrap());
    let retired: &[(&str, &str)] = &[
        ("GET", "/api/v1/creators"),
        ("GET", "/api/v1/creators/"),
        ("GET", "/api/v1/creators/summaries"),
        ("PUT", "/api/v1/releases/"),
        ("GET", "/api/v1/releases/source"),
        ("GET", "/api/v1/releases/7"),
        ("POST", "/api/v1/releases/7/retract"),
        ("GET", "/api/v1/continuity-rules/"),
        ("POST", "/api/v1/continuity-rules/"),
        ("GET", "/api/v1/continuity-rules/3"),
        ("PUT", "/api/v1/continuity-rules/3"),
        ("DELETE", "/api/v1/continuity-rules/3"),
        ("GET", "/api/v1/issues/7/comicvine"),
        ("GET", "/api/v1/comicvine/series/42/import-status"),
        ("GET", "/api/v1/roll/events/9/recommendation-explanation"),
        ("GET", "/api/roll/events/9/recommendation-explanation"),
        ("GET", "/api/v1/cron/release-sync"),
        ("POST", "/api/v1/threads/"),
        ("POST", "/api/v1/threads/check-duplicates"),
        ("PUT", "/api/v1/threads/21"),
        ("DELETE", "/api/v1/threads/21"),
        ("GET", "/api/v1/threads/21/issues"),
        ("POST", "/api/v1/threads/21/issues"),
        ("GET", "/api/v1/threads/21/issues/creators"),
        ("POST", "/api/v1/threads/21/issues:reorder"),
        ("GET", "/api/v1/threads/21/issues:validateOrder"),
        ("GET", "/api/v1/threads/21/reading-orders"),
        ("PUT", "/api/v1/threads/21/test-backdate"),
        ("PUT", "/api/v1/reading-order-groups/7/order"),
        ("POST", "/api/v1/catalog/series-mappings/preview"),
        (
            "POST",
            "/api/v1/continuity-plans/7/reading-orders/project-preview",
        ),
        // #5972: retired v1 thread read surface (detail/completed/excluded/stale).
        ("GET", "/api/v1/threads/21"),
        ("GET", "/api/v1/threads/completed/threads"),
        ("GET", "/api/v1/threads/excluded/threads"),
        ("GET", "/api/v1/threads/stale"),
        ("POST", "/api/v1/threads/21"),
        ("POST", "/api/v1/threads/21:setCurrentIssue"),
        ("POST", "/api/v1/threads/21:migrateToIssues"),
        ("POST", "/api/v1/threads/21:migrateToIssuesSimple"),
        ("GET", "/api/v1/threads/21/dependency-order-check"),
        ("GET", "/api/v1/issue-identity/cbl-sources"),
        ("GET", "/api/v1/issue-identity/cbl-sources/7"),
        (
            "GET",
            "/api/v1/issue-identity/cbl-sources/by-comicvine-issue/4000-1",
        ),
        ("GET", "/api/v1/issue-identity/cbl-sources/folders"),
        ("GET", "/api/v1/issue-identity/cbl-sources/browse"),
    ];
    for (method, uri) in retired {
        let response = router(Arc::clone(&state))
            .oneshot(
                Request::builder()
                    .method(*method)
                    .uri(*uri)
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
            "{method} {uri}"
        );
    }
}

#[tokio::test]
async fn v2_group_crud_is_mounted_and_retired_v1_crud_returns_404_in_inner_router() {
    let config = Config::from_lookup(|name| match name {
        "RUST_ROLL_DATABASE_URL" => Some("postgresql://localhost/unused".into()),
        "RUST_ROLL_JWT_SECRET" => Some("synthetic-secret".into()),
        _ => None,
    })
    .unwrap();
    let state = Arc::new(AppState::new(config).unwrap());
    for (method, uri) in [
        ("GET", "/api/v2/readingOrderGroups"),
        ("POST", "/api/v2/readingOrderGroups"),
        ("GET", "/api/v2/readingOrderGroups/7"),
        ("PATCH", "/api/v2/readingOrderGroups/7"),
        ("DELETE", "/api/v2/readingOrderGroups/7"),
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
        assert_ne!(response.status(), StatusCode::NOT_FOUND, "{method} {uri}");
    }
    for (method, uri) in [
        ("GET", "/api/v1/reading-order-groups/"),
        ("POST", "/api/v1/reading-order-groups/"),
        ("GET", "/api/v1/reading-order-groups/7"),
        ("PATCH", "/api/v1/reading-order-groups/7"),
        ("DELETE", "/api/v1/reading-order-groups/7"),
        ("GET", "/api/v1/reading-order-groups/7/detail"),
        ("GET", "/api/v2/readingOrderGroups/7/detail"),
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
            "{method} {uri}"
        );
    }
}

/// #6039: the request middleware installs the single deadline that every
/// database phase reads. Handler tasks must see it; unrelated tasks must not.
#[tokio::test]
async fn bound_request_installs_the_shared_database_deadline() {
    let config = Config::from_lookup(|key| match key {
        "RUST_ROLL_DATABASE_URL" => Some("postgres://reader@localhost/comic_pile".to_string()),
        "RUST_ROLL_JWT_SECRET" => Some("synthetic".to_string()),
        "RUST_ROLL_REQUEST_TIMEOUT_MS" => Some("250".to_string()),
        _ => None,
    })
    .unwrap();
    let state = Arc::new(AppState::new(config).unwrap());

    async fn probe(State(state): State<Arc<AppState>>) -> Response {
        let budget = db::db_budget(&state);
        Json(serde_json::json!({
            "installed": request_deadline().is_some(),
            "budget_ms": budget.as_millis(),
        }))
        .into_response()
    }

    let app = Router::new()
        .route("/probe", get(probe))
        .layer(middleware::from_fn_with_state(state.clone(), bound_request))
        .with_state(state);
    let response = app
        .oneshot(
            Request::builder()
                .uri("/probe")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = to_bytes(response.into_body(), 4096).await.unwrap();
    let value: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(value["installed"], serde_json::json!(true));
    assert!(value["budget_ms"].as_u64().unwrap_or(u64::MAX) <= 250);
    // Task-local scope ends with the request; other work keeps no deadline.
    assert!(request_deadline().is_none());
}

#[tokio::test]
async fn panic_maps_to_standard_500_json_without_leaking_payload() {
    async fn panicking() -> Response {
        panic!("secret canary in panic payload");
    }
    let app = Router::new()
        .route("/panic", get(panicking))
        .route(
            "/ok",
            get(|| async { Json(serde_json::json!({"ok": true})) }),
        )
        .layer(middleware::from_fn(catch_panic));
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/panic")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
    let body = to_bytes(response.into_body(), 4096).await.unwrap();
    assert_eq!(body, r#"{"detail":"Internal Server Error"}"#);
    assert!(
        !String::from_utf8_lossy(&body).contains("canary"),
        "panic payload must never reach the response body"
    );
    let response = app
        .oneshot(Request::builder().uri("/ok").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
}

#[tokio::test]
async fn production_router_keeps_normal_statuses_unchanged() {
    let config = Config::from_lookup(|name| match name {
        "RUST_ROLL_DATABASE_URL" => Some("postgresql://localhost/unused".into()),
        "RUST_ROLL_JWT_SECRET" => Some("synthetic-secret".into()),
        _ => None,
    })
    .unwrap();
    let app = router(Arc::new(AppState::new(config).unwrap()));
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v2/health")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let response = app
        .oneshot(
            Request::builder()
                .uri("/no-such-route")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert_eq!(
        to_bytes(response.into_body(), 4096).await.unwrap(),
        r#"{"detail":"Not Found"}"#
    );
}

/// Build the real production router without touching a database. None of
/// these probes needs a live connection: success, auth rejection and the
/// fallback are all resolved before any handler checks out a socket.
fn standalone_app() -> Router {
    let config = Config::from_lookup(|name| match name {
        "RUST_ROLL_DATABASE_URL" => Some("postgresql://localhost/unused".into()),
        "RUST_ROLL_JWT_SECRET" => Some("synthetic-secret".into()),
        _ => None,
    })
    .unwrap();
    router(Arc::new(AppState::new(config).unwrap()))
}

#[tokio::test]
async fn standalone_router_emits_rust_runtime_identity_on_success() {
    let response = standalone_app()
        .oneshot(
            Request::builder()
                .uri("/api/v2/health")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()["x-comicpile-api-runtime"], "rust");
}

#[tokio::test]
async fn standalone_router_emits_rust_runtime_identity_on_not_found() {
    let response = standalone_app()
        .oneshot(
            Request::builder()
                .uri("/no-such-route")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert_eq!(response.headers()["x-comicpile-api-runtime"], "rust");
}

#[tokio::test]
async fn standalone_router_emits_rust_runtime_identity_on_auth_rejection() {
    // No Authorization header: the AuthenticatedUser extractor rejects the
    // request with 401 before any database lookup.
    let response = standalone_app()
        .oneshot(
            Request::builder()
                .uri("/api/v2/auth/me")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(response.headers()["x-comicpile-api-runtime"], "rust");
}

#[tokio::test]
async fn runtime_identity_covers_rejections_from_inner_layers() {
    // A rejection produced by an inner middleware must still carry the
    // identity because the header is inserted at the outermost boundary.
    async fn reject() -> Response {
        ApiError::Forbidden("denied".to_string()).into_response()
    }
    let app = Router::new()
        .route("/protected", get(reject))
        .layer(axum::middleware::from_fn(runtime_identity));
    let response = app
        .oneshot(
            Request::builder()
                .uri("/protected")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    assert_eq!(response.headers()["x-comicpile-api-runtime"], "rust");
}

#[test]
fn panic_hook_child_never_logs_sensitive_payload() {
    if std::env::var_os("COMICPILE_PANIC_HOOK_CHILD").is_none() {
        return;
    }
    install_sanitized_panic_hook();
    panic!("secret-canary-panic-message");
}

#[test]
fn panic_hook_redacts_payload_in_real_subprocess() {
    // Never replace the hook of this shared test process: the child is
    // isolated so parallel Rust tests retain their normal failure output.
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "tests::panic_hook_child_never_logs_sensitive_payload",
            "--nocapture",
        ])
        .env("COMICPILE_PANIC_HOOK_CHILD", "1")
        .output()
        .unwrap();
    assert!(!output.status.success(), "child must panic and fail");
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stderr.contains("native Rust panic: payload and location redacted"));
    assert!(
        !stderr.contains("secret-canary-panic-message")
            && !stdout.contains("secret-canary-panic-message"),
        "panic payload must not escape to stdout/stderr"
    );
}

#[test]
fn lints_forbid_unwrap_in_production_code() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
    let manifest = std::fs::read_to_string(&path).expect("read service manifest");
    assert!(
        manifest.contains("unwrap_used") && manifest.contains("expect_used"),
        "manifest must deny unwrap/expect so a new production panic fails CI (see #4742)"
    );
}
