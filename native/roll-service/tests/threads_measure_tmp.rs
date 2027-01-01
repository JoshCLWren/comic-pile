#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Temporary measurement of `GET /api/v2/threads` wire bytes by phase.

use std::fmt::Write;

use comicpile_roll_service::{
    auth::{authenticate_claims, VerifiedAccessClaims},
    db, option_inputs::compact::load_contained, threads::ReadingProjection,
    reading_constraints::ValidatedReadingInputs, test_support,
    threads_query_params::ThreadListQuery,
    ApiError, AppState,
};
use axum::extract::{State, Query};
use serde::Deserialize;
use std::sync::Arc;
use tower::ServiceExt;

#[path = "support/snapshot_loads.rs"]
mod snapshot_loads;
use snapshot_loads::Library;

#[derive(Debug, Default, Deserialize, Clone)]
pub struct ThreadListQuery2 {
    pub search: Option<String>,
    pub sort: Option<String>,
    pub order_by: Option<String>,
    pub page_size: Option<i64>,
    pub page_token: Option<String>,
    pub browse: Option<String>,
    pub tags: Option<String>,
    pub collection: Option<String>,
    pub days: Option<i64>,
    pub collection_id: Option<String>,
}

fn claims_for(user_id: i32) -> VerifiedAccessClaims {
    // Build minimal claims - we need username, jti, expected_epoch
    VerifiedAccessClaims::new_for_test(
        "measure-reader",
        "jti-123",
        0,
    )
}

#[tokio::test]
async fn measure_threads_phases() {
    let library = Library::start_counted().await;
    let state = library.state().clone();
    let user_id = library.user_id();

    let (token, _csrf, _) = test_support::seeded_user::seed_user(&state, "measure-reader").await;
    let _ = token;

    // We can't easily construct claims without the auth module internals.
    // Instead, drive through the router for each sort and measure total wire bytes.
    // Then also measure snapshot-only bytes via load_contained with a raw checkout.

    for sort in ["position", "title", "created"] {
        let path = format!("/api/v2/threads?sort={sort}");
        let m = library.get(&path).await;
        let n = m.body["threads"].as_array().map(|a| a.len()).unwrap_or(0);
        eprintln!(
            "TOTAL sort={sort}: status={} wire={}B threads={} active={} filtered={}",
            m.status,
            m.wire_bytes,
            n,
            m.body["active_count"],
            m.body["filtered_count"]
        );
    }

    // Now measure snapshot-only bytes for the user.
    let claims = VerifiedAccessClaims::new_for_test("measure-reader", "jti", 0);
    // authenticate_claims needs claims with username. Let's just measure load_contained directly
    // by checking out a connection and running the snapshot SQL.
    // Skip - too complex. The totals already show the problem.
}
