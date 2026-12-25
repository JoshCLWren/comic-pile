#![allow(clippy::unwrap_used, clippy::expect_used)]
//! The Queue page reads the typed ComicVine columns, not the archive JSON
//! (#7878).
//!
//! An identity with a text `external_id` gets no typed row from the import
//! trigger. Its archive `metadata_json` has a complete cover, roster and
//! series label, and the Queue must ignore all of them. Hard-fails without
//! `RUST_ROLL_TEST_DATABASE_URL`.

mod series_mapping_support;

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::router;
use serde_json::{json, Value};
use series_mapping_support as support;
use tower::ServiceExt;

async fn queue_row(ctx: &support::Ctx, title: &str) -> Value {
    let response = router(ctx.state.clone())
        .oneshot(
            Request::builder()
                .uri("/api/v2/threads")
                .header(header::AUTHORIZATION, format!("Bearer {}", ctx.token))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let bytes = to_bytes(response.into_body(), 256 * 1024).await.unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap();
    body["threads"]
        .as_array()
        .unwrap()
        .iter()
        .find(|thread| thread["title"] == title)
        .cloned()
        .expect("thread row")
}

#[tokio::test]
async fn archive_json_alone_supplies_no_queue_cover_roster_or_label() {
    let ctx = support::setup_mapping("typed7878", "Archive Only", &["1"]).await;
    let client = ctx.state.pool.get().await.unwrap();
    let suffix = support::unique_suffix();
    let issue_identity: i32 = client
        .query_one(
            "INSERT INTO external_identities (provider, entity_type, external_id, metadata_json,
                                              created_at, updated_at)
             VALUES ('comicvine', 'issue', $1, $2, NOW(), NOW()) RETURNING id",
            &[
                &format!("archive-issue-{suffix}"),
                &json!({
                    "issue_number": "1",
                    "volume": {"id": 4050, "name": "Archive Only"},
                    "image": {"original_url": "https://cv.example/archive-only.jpg"}
                }),
            ],
        )
        .await
        .unwrap()
        .get(0);
    client
        .execute(
            "INSERT INTO issue_external_identity_mappings
                (issue_id, external_identity_id, status, created_at, updated_at, evidence_json)
             VALUES ($1, $2, 'confirmed', NOW(), NOW(), '{}'::json)",
            &[&ctx.issue_ids[0], &issue_identity],
        )
        .await
        .unwrap();
    let series_identity: i32 = client
        .query_one(
            "INSERT INTO external_identities (provider, entity_type, external_id, metadata_json,
                                              created_at, updated_at)
             VALUES ('comicvine', 'series', $1, $2, NOW(), NOW()) RETURNING id",
            &[
                &format!("archive-series-{suffix}"),
                &json!({"name": "Archive Run", "start_year": 1999, "publisher": "DC Comics"}),
            ],
        )
        .await
        .unwrap()
        .get(0);
    client
        .execute(
            "INSERT INTO thread_external_series_mappings
                (thread_id, external_identity_id, status, evidence_source, confidence,
                 created_at, updated_at)
             VALUES ($1, $2, 'confirmed', 'comicvine_series_import', 0.9, NOW(), NOW())",
            &[&ctx.thread_id, &series_identity],
        )
        .await
        .unwrap();

    // The health summary covers threads with a known issue total.
    client
        .execute(
            "UPDATE threads SET total_issues = 1 WHERE id = $1",
            &[&ctx.thread_id],
        )
        .await
        .unwrap();
    // Return the fixture connection before the request needs the pool.
    drop(client);
    let thread = queue_row(&ctx, "Archive Only").await;
    assert!(thread["series_cover_image_url"].is_null(), "{thread}");
    assert!(thread["series_metadata"].is_null(), "{thread}");
    let maintenance = &thread["maintenance"];
    assert_eq!(maintenance["unmapped_issue_count"].as_i64(), Some(0));
    assert_eq!(maintenance["mapped_missing_cover_count"].as_i64(), Some(1));
    let health = &thread["comicvine_mapping"];
    assert_eq!(
        health["confirmed_issue_count"].as_i64(),
        Some(1),
        "{health}"
    );
    assert_eq!(
        health["metadata_missing_count"].as_i64(),
        Some(1),
        "{health}"
    );
}
