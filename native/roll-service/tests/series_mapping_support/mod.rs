//! Shared HTTP and persistence helpers for the DB-backed series-mapping tests.
//!
//! Each integration-test crate compiles its own copy, so items a particular
//! test binary does not call are allowed to stay unused here.
#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{router, AppState};
use serde_json::Value;
use std::sync::Arc;
use tower::ServiceExt;

pub const PREVIEW_URI: &str = "/api/v2/seriesMappings:preview";
pub const COMMIT_URI: &str = "/api/v2/series-mapping-commits";

/// POST a JSON body through the mounted router with the reader's auth, CSRF
/// header and CSRF cookie, exactly as the frontend client does.
pub async fn post_json(
    state: &Arc<AppState>,
    token: &str,
    csrf: &str,
    uri: &str,
    body: Value,
) -> (StatusCode, Value) {
    let response = router(state.clone())
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(uri)
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-csrf-token", csrf)
                .header(header::COOKIE, format!("csrf_token={csrf}"))
                .body(Body::from(body.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 4 * 1024 * 1024)
        .await
        .unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

/// A preview is read-only: approving a scope never happens here, and nothing
/// may be written on the reader's behalf.
pub async fn assert_no_mapping_writes(state: &Arc<AppState>) {
    let connection = state.pool.get().await.unwrap();
    for (sql, label) in [
        (
            "SELECT count(*) FROM thread_external_series_mappings",
            "series mappings",
        ),
        (
            "SELECT count(*) FROM issue_external_identity_mappings",
            "issue mappings",
        ),
        ("SELECT count(*) FROM external_identities", "identities"),
        (
            "SELECT count(*) FROM catalog_commit_receipts",
            "commit receipts",
        ),
    ] {
        let count: i64 = connection.query_one(sql, &[]).await.unwrap().get(0);
        assert_eq!(count, 0, "{label} must stay empty after a preview");
    }
}
