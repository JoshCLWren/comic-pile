#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Native HTTP regressions for the shared CBL catalog browse/folders endpoints.
//!
//! Exercises the mounted router against canonical disposable PostgreSQL rows:
//! root/nested folder navigation, literal LIKE metacharacter searches, missing
//! folder 404s, FastAPI-compatible 422 envelopes, and extreme pagination parity
//! (including page=2^63 echo with correct totals/empty page).

use axum::http::StatusCode;
use comicpile_roll_service::{config::Config, test_support, AppState};
use std::sync::Arc;

async fn setup() -> (Arc<AppState>, String, tokio::sync::MutexGuard<'static, ()>) {
    let url = comicpile_roll_service::test_support::database_url().await;
    let state = Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => {
                Some(comicpile_roll_service::test_support::TEST_JWT_SECRET.into())
            }
            "RUST_ROLL_POOL_SIZE" => Some("2".into()),
            // Fixture-only budget (cf. #7068): register runs a debug-build
            // bcrypt hash inside the request budget, which can exceed the
            // production timeouts under CI parallel load.
            "RUST_ROLL_POOL_TIMEOUT_MS" => Some("10000".into()),
            "RUST_ROLL_REQUEST_TIMEOUT_MS" => Some("30000".into()),
            _ => None,
        })
        .unwrap(),
    ));
    let guard = comicpile_roll_service::test_support::reset_for_test(&state).await;

    let suffix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let username = format!("cbl-catalog-{suffix}");
    let (token, _csrf, _id) =
        comicpile_roll_service::test_support::seeded_user::seed_user(&state, &username).await;

    seed_catalog(&state).await;
    (state, token, guard)
}

#[path = "cbl_catalog/support.rs"]
mod support;

use support::{get, seed_catalog};

/// #6766: the v1 CBL catalog browse/folders reads are retired. Canonical
/// discovery lives under the v2 CBL routes.
#[tokio::test]
async fn retired_v1_cbl_catalog_reads_return_404() {
    let (state, token, _guard) = setup().await;
    for uri in [
        "/api/v1/issue-identity/cbl-sources/browse",
        "/api/v1/issue-identity/cbl-sources/browse?q=Archived&page=1&page_size=25",
        "/api/v1/issue-identity/cbl-sources/folders",
        "/api/v1/issue-identity/cbl-sources/folders?folder=Special",
    ] {
        let (status, body) = get(&state, &token, uri).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{uri}: {body}");
        assert_eq!(body["detail"], "Not Found", "{uri}");
    }
}
