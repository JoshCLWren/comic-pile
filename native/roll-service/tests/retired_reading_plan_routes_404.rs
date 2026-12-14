#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #3678 retirement contract for the legacy Reading Plan product.
//!
//! The router must no longer register any Reading Plan route in either the
//! mounted Axum router or the Vercel ingress allowlist. Anonymous requests
//! therefore fall through to the normal 404 fallback instead of reaching a
//! plan handler or returning an auth error that implies the route still
//! exists. AppState owns a lazy pool, so route matching needs no database
//! connection.

use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use comicpile_roll_service::{config::Config, router, test_support, AppState};
use std::sync::Arc;
use tower::ServiceExt;

#[tokio::test]
async fn retired_reading_plan_routes_return_not_found() {
    let config = Config::from_lookup(|key| match key {
        "RUST_ROLL_DATABASE_URL" => Some("postgres://unused:unused@127.0.0.1:1/unused".into()),
        "RUST_ROLL_JWT_SECRET" => Some(test_support::TEST_JWT_SECRET.into()),
        _ => None,
    })
    .expect("retired route test config");
    let app = router(Arc::new(
        AppState::new(config).expect("retired route test state"),
    ));

    for (method, path) in [
        ("GET", "/api/v2/continuity-plans/"),
        ("POST", "/api/v2/continuity-plans/"),
        ("POST", "/api/v2/continuity-plans/from-reading-order"),
        ("GET", "/api/v2/continuity-plans/1"),
        ("PUT", "/api/v2/continuity-plans/1"),
        ("DELETE", "/api/v2/continuity-plans/1"),
        ("GET", "/api/v2/continuity-plans/1/membership"),
        ("GET", "/api/v2/continuity-plans/1/reader"),
        ("GET", "/api/v2/continuity-plans/1/recovery"),
        ("POST", "/api/v2/continuity-plans/1/recovery"),
        ("POST", "/api/v2/continuity-plans/1/reading-orders/project"),
        ("POST", "/api/v2/continuity-plans/1/dependencies/1"),
        ("DELETE", "/api/v2/continuity-plans/1/dependencies/1"),
        ("GET", "/api/v2/continuity-plans/release-sources/"),
        ("POST", "/api/v2/continuity-plans/release-sources/"),
        ("PATCH", "/api/v2/continuity-plans/release-sources/1"),
        ("DELETE", "/api/v2/continuity-plans/release-sources/1"),
        ("GET", "/api/v2/continuity-plans/1/release-sources/"),
        ("GET", "/api/v2/continuity-plans/1/release-sources/reader"),
        (
            "POST",
            "/api/v2/continuityPlans/1:previewReadingOrderProjection",
        ),
        ("GET", "/api/v2/reading-plan-sync/status"),
        ("POST", "/api/v2/reading-plan-sync/runs"),
        (
            "POST",
            "/api/v2/reading-lists/1/reading-plans/1/applications",
        ),
        (
            "POST",
            "/api/v2/reading-lists/1/reading-plans/1/adoption-commits",
        ),
        (
            "POST",
            "/api/v2/globalCblDefinitions/1/adoptions/1/readingPlans/1/applications",
        ),
    ] {
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(method)
                    .uri(path)
                    .body(Body::empty())
                    .expect("retired route request"),
            )
            .await
            .expect("retired route response");
        assert_eq!(response.status(), StatusCode::NOT_FOUND, "{method} {path}");
    }
}
