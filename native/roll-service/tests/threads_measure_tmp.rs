#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Temporary measurement of `GET /api/v2/threads` wire bytes by phase.

use std::fmt::Write;

use comicpile_roll_service::{
    auth::VerifiedAccessClaims,
    db,
    option_inputs::compact::load_contained,
    threads::ReadingProjection,
    reading_constraints::ValidatedReadingInputs,
    test_support,
    AppState,
};
use axum::extract::{State, Query};
use serde::Deserialize;
use std::sync::Arc;
use tower::ServiceExt;

#[path = "support/snapshot_loads.rs"]
mod snapshot_loads;
use snapshot_loads::Library;

#[derive(Debug, Default, Deserialize)]
pub struct ThreadListQuery {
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

#[tokio::test]
async fn measure_threads_phases() {
    let library = Library::start_counted().await;
    let state = library.state().clone();
    let user_id = library.user_id();

    // Seed a JWT
    let (token, _csrf, _) = test_support::seeded_user::seed_user(&state, "measure-reader").await;
    // Actually reuse library's user; create claims manually is complex. Just measure full request.
    // Instead measure snapshot + page directly via the router for each sort.

    for sort in ["position", "title", "created"] {
        let mut out = String::new();
        let path = format!("/api/v2/threads?sort={sort}");
        let m = library.get(&path).await;
        let _ = writeln!(
            out,
            "PHASE sort={sort}: status={} wire={}B threads={}",
            m.status, m.wire_bytes,
            m.body["threads"].as_array().map(|a| a.len()).unwrap_or(0)
        );
        std::fs::write("/tmp/opencode/threads_measure.txt", &out).expect("write");
    }
}
