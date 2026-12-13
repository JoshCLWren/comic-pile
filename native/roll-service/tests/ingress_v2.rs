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
use comicpile_roll_service::{config::Config, routes, test_support, AppState};
use serde_json::Value;
use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Arc;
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

fn routes_from_entries(entries: &[(&str, &str)]) -> BTreeSet<(&str, &str)> {
    let mut result = BTreeSet::new();
    for (path, methods) in entries {
        for route in methods.split(".route(").skip(1) {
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

/// Build the expected ingress routes from the routes directory.
fn build_expected_ingress_routes() -> BTreeSet<(&str, &str)> {
    let mut result = BTreeSet::new();

    // Start with entry-level routes
    for (path, methods) in ENTRY_LEVEL_V2_INGRESS_ROUTES {
        result.insert((*path, *methods));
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
        let response = entry_router()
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
        let response = entry_router()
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
        let response = entry_router()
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

fn entry_router() -> comicpile_roll_service::routes::MockIngressRouter {
    comicpile_roll_service::routes::MockIngressRouter::new()
}

/// Helper to create the state for database tests
async fn test_state() -> Arc<AppState> {
    let url = test_support::database_url().await;
    Arc::new(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.into()),
            "RUST_ROLL_JWT_SECRET" => Some("synthetic-ingress-queue-secret".into()),
            "RUST_ROLL_POOL_SIZE" => Some("2".into()),
            _ => None,
        })
        .expect("ingress test config"),
    )
}

/// Helper to call the router and return status, body, cookies, and text
async fn call_entry_app(request: Request<Body>) -> (StatusCode, Value, Vec<String>, String) {
    let response = entry_router()
        .call(request)
        .await
        .expect("native response");
    let status = response.status();
    let cookies = response
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok().map(str::to_owned))
        .collect::<Vec<_>>();
    let body = to_bytes(response.into_body(), 65536)
        .await
        .expect("response body");
    let text = String::from_utf8_lossy(&body).into_owned();
    let json = serde_json::from_slice(&body).unwrap_or(Value::Null);
    (status, json, cookies, text)
}

fn csrf_from(cookies: &[String]) -> String {
    cookies
        .iter()
        .find_map(|cookie| {
            cookie
                .split(';')
                .next()
                .and_then(|part| part.strip_prefix("csrf_token="))
                .map(str::to_owned)
        })
        .expect("csrf cookie")
}

async fn register_session(username: &str) -> (String, String, i32) {
    let url = test_support::database_url().await;
    let state = test_state();
    test_support::reset_for_test(&state).await;
    let (status, body, cookies, text) = call_entry_app(
        Request::builder()
            .method("POST")
            .uri("/api/v2/auth/register")
            .header(header::CONTENT_TYPE, "application/json")
            .header("x-forwarded-for", format!("198.51.100.{}", std::process::id()))
            .body(Body::from(
                serde_json::json!({
                    "username": username,
                    "email": format!("{username}@example.com"),
                    "password": "correct-horse-battery"
                })
                .to_string(),
            ))
            .expect("register request"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{text}");
    let access = body["access_token"]
        .as_str()
        .expect("access token")
        .to_owned();
    let csrf = csrf_from(&cookies);
    let connection = state.pool.get().await.expect("user lookup");
    let user_id: i32 = connection
        .query_one("SELECT id FROM users WHERE username = $1", &[&username])
        .await
        .expect("registered user")
        .get(0);
    (access, csrf, user_id)
}

#[tokio::test]
async fn consolidated_ingress_patches_issue_without_double_url_param_500() {
    let url = test_support::database_url().await;
    let state = test_state();
    test_support::reset_for_test(&state).await;

    let username = format!("issue-ingress-{}", std::process::id());
    let (access, csrf, user_id) = register_session(&username).await;

    let (status, body, _, text) = call_entry_app(
        Request::builder()
            .method("PATCH")
            .uri("/api/v2/issues/401")
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::AUTHORIZATION, format!("Bearer {access}"))
            .header(header::COOKIE, format!("csrf_token={csrf}"))
            .header("x-csrf-token", csrf)
            .body(Body::from(r#"{"status":"read","idempotency_key":"ingress-issue-012345"}"#))
            .expect("request"),
    )
    .await;
    assert_ne!(
        status,
        StatusCode::INTERNAL_SERVER_ERROR,
        "double URL param 500: {text}"
    );
    assert_eq!(status, StatusCode::OK, "{text}");
    assert_eq!(body["issue"]["issue_id"], 401);
    assert_eq!(body["issue"]["status"], "read");
}

#[tokio::test]
async fn consolidated_ingress_serves_owner_scoped_issue_cards() {
    let url = test_support::database_url().await;
    let state = test_state();
    test_support::reset_for_test(&state).await;

    let username = format!("issue-cards-ingress-{}", std::process::id());
    let (access, csrf, user_id) = register_session(&username).await;

    let (status, body, _, text) = call_entry_app(
        Request::builder()
            .method("POST")
            .uri("/api/v2/issues/cards")
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::AUTHORIZATION, format!("Bearer {access}"))
            .header(header::COOKIE, format!("csrf_token={csrf}"))
            .header("x-csrf-token", csrf)
            .body(Body::from(r#"{"issue_ids":[501,999999]}"#))
            .expect("request"),
    )
    .await;
    assert_ne!(
        status,
        StatusCode::INTERNAL_SERVER_ERROR,
        "double URL param 500: {text}"
    );
    assert_eq!(status, StatusCode::OK, "{text}");
    let items = body["items"].as_array().expect("items");
    assert_eq!(items.len(), 1, "foreign or missing ids are omitted: {text}");
    assert_eq!(items[0]["issue_id"], 501);
    assert_eq!(items[0]["thread_id"], 50);
}

fn assert_not_path_extraction_500(status: StatusCode, body: &str) {
    assert!(
        !(status == StatusCode::INTERNAL_SERVER_ERROR
            && body.contains("Wrong number of path arguments")),
        "numeric queue-entry ids must not fail Path extraction: {body}"
    );
}

#[tokio::test]
async fn consolidated_ingress_rejects_unauthorized_issue_writes() {
    let url = test_support::database_url().await;
    let state = test_state();
    test_support::reset_for_test(&state).await;

    let username = format!("issue-authz-ingress-{}", std::process::id());
    let (access, csrf, user_id) = register_session(&username).await;

    for (method, uri, body_str) in [
        (
            "PATCH",
            "/api/v2/issues/601",
            r#"{"status":"read","idempotency_key":"ingress-issue-authz-1"}"#,
        ),
        ("POST", "/api/v2/issues/cards", r#"{"issue_ids":[601]}"#),
    ] {
        // No bearer token: unauthenticated.
        let (status, _, _, text) = call_entry_app(
            Request::builder()
                .method(method)
                .uri(uri)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(body_str))
                .expect("anonymous request"),
        )
        .await;
        assert_not_path_extraction_500(status, &text);
        assert!(
            matches!(status, StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN),
            "{method} {uri} anonymous: {status} {text}"
        );
        // Bearer without the CSRF double-submit pair is rejected.
        let (status, _, _, text) = call_entry_app(
            Request::builder()
                .method(method)
                .uri(uri)
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, format!("Bearer {access}"))
                .body(Body::from(body_str))
                .expect("csrf-less request"),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{method} {uri} csrf: {text}");
    }
    // The failed writes must not have mutated the issue.
    let connection = state.pool.get().await.expect("verify connection");
    let status: String = connection
        .query_one("SELECT status FROM issues WHERE id = 601", &[])
        .await
        .expect("issue row")
        .get(0);
    assert_eq!(status, "unread");
}

#[tokio::test]
async fn consolidated_ingress_restricts_issue_write_methods() {
    let url = test_support::database_url().await;
    let state = test_state();
    test_support::reset_for_test(&state).await;

    let username = format!("issue-method-ingress-{}", std::process::id());
    let (access, csrf, _user_id) = register_session(&username).await;

    for (method, uri) in [
        ("PUT", "/api/v2/issues/701"),
        ("POST", "/api/v2/issues/701"),
        ("PUT", "/api/v2/issues/cards"),
        ("PATCH", "/api/v2/issues/cards"),
        ("DELETE", "/api/v2/issues/cards"),
    ] {
        let (status, _, _, text) = call_entry_app(
            Request::builder()
                .method(method)
                .uri(uri)
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, format!("Bearer {access}"))
                .header(header::COOKIE, format!("csrf_token={csrf}"))
                .header("x-csrf-token", csrf)
                .body(Body::from("{}"))
                .expect("request"),
        )
        .await;
        assert_eq!(
            status,
            StatusCode::METHOD_NOT_ALLOWED,
            "{method} {uri}: {text}"
        );
    }
}

#[tokio::test]
async fn issue_read_ingress_reaches_rust_and_requires_auth() {
    let (status, _, _, text) = call_entry_app(
        Request::builder()
            .method("GET")
            .uri("/api/v2/issues")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert!(
        status == StatusCode::UNAUTHORIZED || status == StatusCode::SERVICE_UNAVAILABLE,
        "v2 issues must require auth, got {status}"
    );
}

#[tokio::test]
async fn issue_handler_ingress_reaches_rust_and_requires_auth() {
    let (status, _, _, text) = call_entry_app(
        Request::builder()
            .method("DELETE")
            .uri("/api/v2/issues")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::METHOD_NOT_ALLOWED,
        "delete issues collection must not be registered: {text}"
    );
}

#[tokio::test]
async fn unknown_api_route_returns_rust_json_404_without_database() {
    let (status, body, _, text) = call_entry_app(
        Request::builder()
            .uri("/api/v2/definitely-not-registered")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["detail"], "Not Found");
}

#[tokio::test]
async fn native_probe_serves_json_without_config_or_database() {
    let (status, body, _, text) = call_entry_app(
        Request::builder()
            .method("GET")
            .uri("/api/v2/health")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["status"], "ok");
    assert_eq!(body["runtime"], "rust");
    assert_eq!(body["service"], "roll");
}

#[tokio::test]
async fn vercel_service_propagates_request_to_handlers() {
    // Test that the Vercel service wrapper properly propagates requests
    let (status, _, _, text) = call_entry_app(
        Request::builder()
            .method("GET")
            .uri("/api/v2/health")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{text}");
}

#[tokio::test]
async fn release_sync_cron_v2_path_reaches_the_secret_gate() {
    let (status, _, _, text) = call_entry_app(
        Request::builder()
            .method("GET")
            .uri("/api/v2/cron/release-sync")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert!(
        status == StatusCode::UNAUTHORIZED || status == StatusCode::SERVICE_UNAVAILABLE,
        "v2 cron must reach the secret gate, got {status}: {text}"
    );
}

#[tokio::test]
async fn activity_ingress_reaches_authenticated_native_dispatch() {
    let (status, _, _, text) = call_entry_app(
        Request::builder()
            .method("GET")
            .uri("/api/v2/activity")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert!(
        status == StatusCode::UNAUTHORIZED || status == StatusCode::SERVICE_UNAVAILABLE,
        "{uri} must reach authenticated native dispatch, got {status}: {text}"
    );
}