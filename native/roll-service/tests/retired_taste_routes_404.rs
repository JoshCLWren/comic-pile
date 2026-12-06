#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #6284 retirement contract for the dead Roll taste surface.
//!
//! The taste inference engine was never wired to a live path and was deleted
//! in #5473, so the read, dismiss and verdict operations over `taste_signals`
//! were removed instead of re-wired. None of them may reappear in the mounted
//! Axum router, the Vercel ingress allowlist, or the published OpenAPI
//! contracts. AppState owns a lazy pool, so route matching needs no database
//! connection.

use axum::{
    body::Body,
    http::{Request, StatusCode},
    Router,
};
use comicpile_roll_service::{config::Config, router, test_support, AppState};
use std::sync::Arc;
use tower::ServiceExt;

fn retired_route_app() -> Router {
    let config = Config::from_lookup(|key| match key {
        "RUST_ROLL_DATABASE_URL" => Some("postgres://unused:unused@127.0.0.1:1/unused".into()),
        "RUST_ROLL_JWT_SECRET" => Some(test_support::TEST_JWT_SECRET.into()),
        _ => None,
    })
    .expect("retired route test config");
    router(Arc::new(
        AppState::new(config).expect("retired route test state"),
    ))
}

async fn assert_retired(app: Router, routes: &[(&str, &str)]) {
    for (method, path) in routes {
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(*method)
                    .uri(*path)
                    .body(Body::empty())
                    .expect("retired route request"),
            )
            .await
            .expect("retired route response");
        assert_eq!(response.status(), StatusCode::NOT_FOUND, "{method} {path}");
    }
}

#[test]
fn retired_taste_operations_are_absent_from_the_published_contracts() {
    let v2 = comicpile_roll_service::openapi::canonical_openapi()
        .to_json()
        .expect("canonical OpenAPI document");
    let v1 = comicpile_roll_service::same_path_openapi::same_path_openapi()
        .to_json()
        .expect("same-path OpenAPI document");
    for (document, path) in [
        (&v2, "/api/v2/users/me/tasteDiscoveries"),
        (&v2, "/api/v2/users/me/tasteDiscoveries/{id}:dismiss"),
        (&v2, "/api/v2/users/me/tasteSignals/{signal_id}"),
        (&v1, "/api/v1/taste/discoveries"),
        (&v1, "/api/v1/taste/discoveries/{signal_id}/dismiss"),
        (&v1, "/api/v1/users/me/taste-signals"),
        (
            &v1,
            "/api/v1/users/me/taste-signals/{signal_type}/{external_key}/verdict",
        ),
    ] {
        assert!(!document.contains(path), "{path} must stay retired");
    }
}

#[tokio::test]
async fn retired_taste_routes_return_not_found() {
    assert_retired(
        retired_route_app(),
        &[
            ("GET", "/api/v1/taste/discoveries"),
            ("POST", "/api/v1/taste/discoveries/7/dismiss"),
            ("GET", "/api/v2/users/me/tasteDiscoveries"),
            ("POST", "/api/v2/users/me/tasteDiscoveries/7:dismiss"),
            ("GET", "/api/v1/users/me/taste-signals"),
            (
                "PUT",
                "/api/v1/users/me/taste-signals/creator/jim-lee/verdict",
            ),
            ("PATCH", "/api/v2/users/me/tasteSignals/1"),
        ],
    )
    .await;
}
