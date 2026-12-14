//! Route-exposure equivalence proof for the collapsed Vercel ingress
//! (#6754), split from the large native ingress test module (file-size
//! ratchet). These tests share the parent module's helpers through
//! `super::*`.
use super::*;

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

/// Parse `.route("path", method(handler)...)` registrations, including
/// chained method routers (`get(h).post(h)`), from Rust source text.
type RouteSet = std::collections::BTreeSet<(String, String)>;

fn parse_registered_routes(source: &str) -> RouteSet {
    let mut result = std::collections::BTreeSet::new();
    for route in source.split(".route(").skip(1) {
        let Some(rest) = route.trim_start().strip_prefix('"') else {
            continue;
        };
        let (path, tail) = rest.split_once('"').expect("literal route path");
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
                        result.insert((method.to_uppercase(), path.to_owned()));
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

/// Every `mount` registration across the per-family route files: the
/// single authoritative application route registry (#6754).
fn inner_route_registrations() -> (RouteSet, RouteSet) {
    let dir =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("native/roll-service/src/routes");
    let mut inner = std::collections::BTreeSet::new();
    let mut tombstones = std::collections::BTreeSet::new();
    for entry in std::fs::read_dir(dir).expect("routes directory") {
        let path = entry.expect("routes entry").path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if name == "mod.rs" || !name.ends_with(".rs") {
            continue;
        }
        let text = std::fs::read_to_string(&path).expect("family routes file");
        let routes = parse_registered_routes(&text);
        if name == "retired_aliases.rs" {
            tombstones = routes.clone();
        }
        inner.extend(routes);
    }
    (inner, tombstones)
}

#[test]
fn single_registry_has_no_duplicate_ingress_declarations() {
    let dir =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("native/roll-service/src/routes");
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
    // This entrypoint registers exactly the narrow database-free
    // exceptions; each is also an inner registration (the inner handler
    // serves the standalone deployment), so the exposed surface is the
    // inner registry, reached by delegation.
    let production = include_str!("../native_api.rs")
        .split("#[tokio::main]")
        .next()
        .expect("production section");
    let exceptions = parse_registered_routes(production);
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
        "Vercel entrypoint must register only the DB-free exceptions"
    );
    for route in &exceptions {
        assert!(
            inner.contains(route),
            "exception {route:?} must also be an inner registration"
        );
    }
    assert!(
        production.contains(".fallback(native_dispatch)"),
        "unmatched /api/* requests must delegate to the inner router"
    );
}

/// Concretize a registered path pattern for a black-box probe.
fn concretize_route_path(path: &str) -> String {
    // The continuityPlans capture owns its whole segment and its handler
    // dispatches on the exact custom-method suffix (#5715).
    let path = path.replace("{*custom_method}", "7:previewReadingOrderProjection");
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
async fn batch_get_reaches_real_thread_handler_without_relying_on_registration_syntax() {
    // #6753 uses a helper, not a literal .route() scanned above. A handler-
    // specific validation failure proves extraction, auth and dispatch.
    let url = disposable_schema_url().await;
    TEST_ROLL_STATE
        .scope(test_state(&url), async {
            let (access, csrf, _) = register_session("pilot-probe").await;
            let ids: Vec<i32> = (1..=201).collect();
            let (status, _, _, text) = call_app(
                Request::builder()
                    .method("POST")
                    .uri("/api/v2/threads:batchGet")
                    .header(header::CONTENT_TYPE, "application/json")
                    .header(header::AUTHORIZATION, format!("Bearer {access}"))
                    .header(header::COOKIE, format!("csrf_token={csrf}"))
                    .header("x-csrf-token", csrf)
                    .body(Body::from(
                        serde_json::json!({"thread_ids":ids}).to_string(),
                    ))
                    .unwrap(),
            )
            .await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{text}");
            assert!(text.contains("at most 200"), "{text}");
        })
        .await;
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
