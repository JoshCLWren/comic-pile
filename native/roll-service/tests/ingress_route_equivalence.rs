#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Route-exposure equivalence proof for the collapsed Vercel ingress (#6754):
//! the service ingress (`comicpile_roll_service::ingress`) registers only its
//! database-free exceptions and delegates every other `/api/*` request to the
//! single inner router.
#[path = "support/ingress.rs"]
mod ingress_support;
#[path = "support/route_registry.rs"]
mod route_registry;

use ingress_support::*;
use route_registry::*;

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{config::Config, AppState};
use std::sync::Arc;
use tower::Service;

/// Lazy state for delegation probes (#6754): the pool is built against an
/// unused loopback port and never connects, because routing, tombstone,
/// auth-rejection and fallback responses are all resolved before any
/// handler checks out a socket.
fn delegated_test_state() -> Arc<AppState> {
    Arc::new(
        AppState::new(
            Config::from_lookup(|key| match key {
                "RUST_ROLL_DATABASE_URL" => Some("postgresql://localhost:5999/unused".into()),
                "RUST_ROLL_JWT_SECRET" => Some("synthetic-ingress-delegation-secret".into()),
                "RUST_ROLL_REQUEST_TIMEOUT_MS" => Some("3000".into()),
                _ => None,
            })
            .expect("delegation test config"),
        )
        .expect("delegation test state"),
    )
}

// #6754: route-exposure equivalence proof. The pre-collapse guard
// (`every_inner_v2_route_has_an_ingress_method`) compared two source
// registries — the inner `mount` table and the Vercel `ingress`
// allowlist — and asserted inner-v2 ⊆ ingress. Direct delegation makes
// that comparison meaningless, so it is replaced by two stronger checks:
// a source guard that the duplicate registry is gone (exactly the three
// database-free exceptions remain registered in this entrypoint), and a
// black-box probe that every inner registration is reachable through
// `app()` with its exact method. Neither check treats the docs fragments
// as truth; both read the actual Rust registrations.

#[test]
fn single_registry_has_no_duplicate_ingress_declarations() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/routes");
    for entry in std::fs::read_dir(dir).expect("routes directory") {
        let path = entry.expect("routes entry").path();
        let text = std::fs::read_to_string(&path).expect("family routes file");
        assert!(
            !text.contains("pub fn ingress"),
            "{} must not declare a second ingress registry (#6754)",
            path.display()
        );
    }
    let (inner, _) = inner_route_registrations();
    assert!(!inner.is_empty(), "inner registry must parse");
    // The service ingress registers exactly the narrow database-free
    // exceptions; each is also an inner registration (the inner handler
    // serves the standalone deployment), so the exposed surface is the
    // inner registry, reached by delegation.
    let production = include_str!("../src/ingress.rs")
        .split("fn ingress_app_with_dispatch")
        .nth(1)
        .expect("ingress route table")
        .split("/// Vercel's stock layer")
        .next()
        .expect("ingress route table end");
    let mut exceptions = parse_registered_routes(production);
    exceptions.extend(contract_routes(production));
    let expected: RouteSet = [
        ("GET", "/api/v2/health"),
        ("GET", "/api/metrics"),
        ("GET", "/api/v2/demo-roll"),
    ]
    .iter()
    .map(|(m, p)| ((*m).to_owned(), (*p).to_owned()))
    .collect();
    assert_eq!(
        exceptions, expected,
        "the Vercel ingress must register only the DB-free exceptions"
    );
    for route in &exceptions {
        assert!(
            inner.contains(route),
            "exception {route:?} must also be an inner registration"
        );
    }
    assert!(
        production.contains(".fallback(dispatch)"),
        "unmatched /api/* requests must delegate to the inner router"
    );
    // The ingress-retired operations are answered before dispatch, so a
    // future inner mount of one would be silently shadowed here while the
    // standalone router served it. Keep the two lists disjoint.
    let retired = retired_at_ingress_routes();
    assert!(!retired.is_empty(), "retired-at-ingress list must parse");
    // #3230: the session-keyed undo restore tombstone is written as a
    // multi-line tuple; the parser must not silently skip it (was 14/15).
    assert_eq!(
        retired.len(),
        15,
        "retired-at-ingress parser must parse every entry, got {retired:?}"
    );
    let session_keyed_restore = (
        "POST".to_owned(),
        "/api/v2/undo/{session_id}/snapshots/{snapshot_id}/restore".to_owned(),
    );
    assert!(
        retired.contains(&session_keyed_restore),
        "session-keyed undo restore tombstone must parse: {retired:?}"
    );
    // The live event-keyed correction is a different registration and must
    // stay inner-mounted (no false disjointness match on the shared prefix).
    let sessionless_restore = (
        "POST".to_owned(),
        "/api/v2/undo/snapshots/{snapshot_id}/restore".to_owned(),
    );
    assert!(
        inner.contains(&sessionless_restore),
        "event-keyed undo restore must remain an inner registration"
    );
    assert!(
        !retired.contains(&sessionless_restore),
        "event-keyed undo restore must not be tombstoned"
    );
    for route in &retired {
        assert!(
            !inner.contains(route),
            "retired-at-ingress {route:?} must not also be registered in the inner router"
        );
    }
}

/// Concretize a registered path pattern for a black-box probe.
fn concretize_route_path(path: &str) -> String {
    // Every parameter becomes `7`, which extracts as an integer or a string.
    // This proves the registration is reached; exact parameter extraction is
    // covered by the focused DB tests.
    let mut out = String::with_capacity(path.len());
    let mut chars = path.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '{' {
            for skip in chars.by_ref() {
                if skip == '}' {
                    break;
                }
            }
            out.push('7');
        } else {
            out.push(c);
        }
    }
    out
}

#[tokio::test]
async fn every_inner_route_is_reachable_through_the_vercel_ingress() {
    // Black-box equivalence (#6754): probe every inner registration
    // through `app()`. A request that reaches the inner router is
    // answered by its handler/extractor (401 for anonymous protected
    // routes, 4xx validation, redirects, the secret-gated cron, ...),
    // never by the outer JSON-404 fallback body, and never 405 because
    // the probed method is the registered one. The only registrations
    // allowed to answer the exact `{"detail":"Not Found"}` body are the
    // retired-alias tombstones in `retired_aliases.rs`, whose contract
    // is precisely that body.
    let (inner, tombstones) = inner_route_registrations();
    assert!(!tombstones.is_empty(), "tombstone registrations must parse");
    TEST_ROLL_STATE
        .scope(delegated_test_state(), async {
            for (method, path) in &inner {
                let uri = concretize_route_path(path);
                let mut builder = Request::builder().method(method.as_str()).uri(&uri);
                let body = if method == "GET" || method == "HEAD" || method == "OPTIONS" {
                    Body::empty()
                } else {
                    builder = builder.header("content-type", "application/json");
                    Body::from("{}")
                };
                let response = app()
                    .call(builder.body(body).unwrap())
                    .await
                    .expect("ingress response");
                let status = response.status();
                assert_eq!(
                    response.headers().get("x-comicpile-api-runtime").unwrap(),
                    "rust",
                    "{method} {path} runtime header"
                );
                let bytes = to_bytes(response.into_body(), 64 * 1024)
                    .await
                    .expect("response body");
                let text = String::from_utf8_lossy(&bytes);
                if !path.starts_with("/api/") {
                    // Intentional private: the standalone-only
                    // `GET /health` is structurally outside the public
                    // router; this entrypoint must answer the JSON 404
                    // and never dispatch it (#6754 diff classification).
                    assert_eq!(status, StatusCode::NOT_FOUND, "{method} {path}");
                    assert_eq!(text, r#"{"detail":"Not Found"}"#, "{method} {path}");
                    continue;
                }
                if tombstones.contains(&(method.clone(), path.clone())) {
                    assert_eq!(status, StatusCode::NOT_FOUND, "{method} {path}");
                    assert_eq!(
                        text, r#"{"detail":"Not Found"}"#,
                        "tombstone {method} {path}"
                    );
                    continue;
                }
                assert_ne!(
                    status,
                    StatusCode::METHOD_NOT_ALLOWED,
                    "{method} {path} must reach its registered method, got {status}: {text}"
                );
                assert!(
                    !(status == StatusCode::NOT_FOUND && text == r#"{"detail":"Not Found"}"#),
                    "{method} {path} fell through to the JSON 404 fallback instead of \
                     reaching the inner router"
                );
            }
        })
        .await;
}

#[tokio::test]
async fn vercel_ingress_404_405_csrf_and_private_path_semantics() {
    // Dimension probes recorded against the pre-collapse baseline
    // (#6754): live dispatched routes already ran the inner layers, so
    // their semantics are unchanged. Paths the outer router previously
    // short-circuited (fallback, retired pins, method mismatch) now run
    // the inner router, whose contract is JSON 404/405 bodies plus
    // CSRF-before-handler for bearer-authenticated mutations. The
    // explicitly classified changes are:
    //   * wrong method on an inner path: empty 405 -> JSON 405 body;
    //   * bearer-without-CSRF to other retired/unknown mutating paths
    //     (except the #4299 pre-dispatch retirement):
    //     outer 404 -> inner CSRF 403 (anonymous and CSRF-valid
    //     requests still get the tombstone/fallback 404).
    // Unaffected: wrong method on an exception path (still the outer
    // MethodRouter 405), HEAD-via-GET, registered OPTIONS handlers,
    // query/parameter extraction, cache headers, DB-free exceptions.
    TEST_ROLL_STATE
        .scope(delegated_test_state(), async {
            // Wrong method on a live inner path: JSON 405 from the inner
            // method-not-allowed fallback.
            let response = app()
                .call(
                    Request::builder()
                        .method("DELETE")
                        .uri("/api/v2/threads/42")
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::METHOD_NOT_ALLOWED);
            assert_eq!(
                response.headers().get("x-comicpile-api-runtime").unwrap(),
                "rust"
            );
            assert_eq!(
                String::from_utf8_lossy(&to_bytes(response.into_body(), 1024).await.unwrap()),
                r#"{"detail":"Method Not Allowed"}"#
            );
            // Wrong method on a DB-free exception path: outer 405,
            // exactly as before the collapse.
            let response = app()
                .call(
                    Request::builder()
                        .method("POST")
                        .uri("/api/v2/health")
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::METHOD_NOT_ALLOWED);
            // Retired analytics metrics: no inner registration; the
            // inner fallback answers the same JSON 404 the dispatched
            // ingress produced before the collapse.
            let response = app()
                .call(
                    Request::builder()
                        .uri("/api/v2/analytics/metrics")
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::NOT_FOUND);
            // Inner-only standalone health stays private at this
            // entrypoint.
            let response = app()
                .call(
                    Request::builder()
                        .uri("/health")
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::NOT_FOUND);
            // Bearer-without-CSRF mutations are rejected by the inner
            // CSRF middleware before tombstone/fallback handling; the
            // same paths anonymously still answer the JSON 404.
            for uri in [
                "/api/v1/threads/reactivate",
                "/api/v2/definitely-not-registered",
            ] {
                let response = app()
                    .call(
                        Request::builder()
                            .method("POST")
                            .uri(uri)
                            .header("authorization", "Bearer synthetic-probe-token")
                            .body(Body::empty())
                            .unwrap(),
                    )
                    .await
                    .unwrap();
                assert_eq!(response.status(), StatusCode::FORBIDDEN, "{uri}");
                let response = app()
                    .call(
                        Request::builder()
                            .method("POST")
                            .uri(uri)
                            .body(Body::empty())
                            .unwrap(),
                    )
                    .await
                    .unwrap();
                assert_eq!(response.status(), StatusCode::NOT_FOUND, "{uri}");
            }
            // Registered OPTIONS handlers and implicit HEAD-via-GET keep
            // working through delegation.
            let response = app()
                .call(
                    Request::builder()
                        .method("OPTIONS")
                        .uri("/api/v2/factory/github/session")
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::NO_CONTENT);
            let response = app()
                .call(
                    Request::builder()
                        .method("HEAD")
                        .uri("/api/v2/auth/me")
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        })
        .await;
    // Without any state the delegation guard still answers the private
    // path and the DB-free exceptions never resolve state.
    let response = app()
        .call(
            Request::builder()
                .uri("/health")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn retired_session_and_bootstrap_paths_answer_404_not_405() {
    // #5886 retired the GET list too, so every readingSessions read is a 404;
    // unsafe verbs still meet the CSRF guard first.
    TEST_ROLL_STATE
        .scope(delegated_test_state(), async {
            for (method, uri, expected) in [
                ("GET", "/api/v2/readingSessions", StatusCode::NOT_FOUND),
                ("POST", "/api/v2/readingSessions", StatusCode::NOT_FOUND),
                ("PATCH", "/api/v2/readingSessions", StatusCode::FORBIDDEN),
                ("GET", "/api/v2/roll/bootstrap", StatusCode::NOT_FOUND),
                ("POST", "/api/v2/roll/bootstrap", StatusCode::FORBIDDEN),
            ] {
                let response = app()
                    .call(
                        Request::builder()
                            .method(method)
                            .uri(uri)
                            .header(header::AUTHORIZATION, "Bearer synthetic-test-token")
                            .body(Body::empty())
                            .unwrap(),
                    )
                    .await
                    .unwrap();
                assert_eq!(response.status(), expected, "{method} {uri}");
            }
        })
        .await;
}

#[tokio::test]
async fn configured_bootstrap_and_anonymous_session_init_still_return_json_404() {
    TEST_ROLL_STATE
        .scope(delegated_test_state(), async {
            for (method, uri, bearer) in [
                (
                    "GET",
                    "/api/v2/roll/bootstrap?timezone=America%2FChicago",
                    true,
                ),
                ("POST", "/api/v2/readingSessions", false),
            ] {
                let mut builder = Request::builder().method(method).uri(uri);
                if bearer {
                    builder = builder.header("authorization", "Bearer synthetic-test-token");
                }
                let response = app()
                    .call(builder.body(Body::empty()).unwrap())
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
        })
        .await;
}
