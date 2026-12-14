#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Reader statistics query-string errors stay in the documented JSON error
//! envelope (#6763): a malformed query is a 400 with `detail`, not axum's
//! plain-text extractor rejection.

#[allow(dead_code)]
mod reader_stats_support;

use axum::http::StatusCode;
use comicpile_roll_service::{test_support, AppState};
use reader_stats_support::*;
use std::sync::Arc;

/// Disposable canonical database, reset for this test.
async fn database() -> (Arc<AppState>, tokio::sync::MutexGuard<'static, ()>) {
    let url = test_support::database_url().await;
    let state = state(&url);
    let guard = test_support::reset_for_test(&state).await;
    (state, guard)
}

#[tokio::test]
async fn malformed_query_returns_the_documented_json_error() {
    let (state, _db_guard) = database().await;
    let (token, csrf, _user_id) = register(&state, "stats_malformed").await;
    let (status, body) = send(
        &state,
        (&token, &csrf),
        "/api/v2/readerStats?days=not-a-number",
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["detail"], "Invalid query string", "{body}");
}
