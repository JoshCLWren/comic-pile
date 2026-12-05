#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #5962: an active tag constraint never blocks manual reads, an already
//! pending offer, or changes the die; an empty filtered pool says so.

use comicpile_roll_service::test_support;

/// The shared fixture provisions the canonical schema through this harness,
/// so this file remains a DB-backed HTTP test for the route guard.
#[allow(dead_code)]
fn db_harness_marker() -> impl std::future::Future<Output = String> {
    test_support::database_url()
}

#[path = "support/roll_tag_filters.rs"]
mod roll_tag_filter_support;

use axum::http::StatusCode;
use roll_tag_filter_support::{offer_key, reader_with_series, thread_ids};
use serde_json::json;

#[tokio::test]
async fn filtering_never_changes_the_die_or_manual_issue_access() {
    let (reader, series) = reader_with_series(2).await;
    let tag = reader.create_tag("Exclude Me").await;
    reader.assign(tag, "Thread", series[0].0).await;
    let before = reader.die().await;
    assert_eq!(
        reader
            .patch_filters(json!({
                "include_mode": "any",
                "include_tag_ids": [],
                "exclude_tag_ids": [tag]
            }))
            .await
            .0,
        StatusCode::OK
    );
    assert_eq!(reader.die().await, before);
    let eligible = reader.eligible().await;
    assert_eq!(thread_ids(&eligible), vec![series[1].0]);
    // The excluded issue is still directly readable; the constraint only
    // narrows the automatic Roll pool.
    let (status, body) = reader
        .send("GET", &format!("/api/v2/issues/{}", series[0].1), None)
        .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["id"], series[0].1);
}

#[tokio::test]
async fn a_pending_offer_stays_finishable_after_filters_exclude_it() {
    let (reader, series) = reader_with_series(2).await;
    let offered = reader.offer().await;
    let pending_thread = offered["thread_id"].as_i64().unwrap() as i32;
    assert!(series.iter().any(|(thread, _)| *thread == pending_thread));

    let tag = reader.create_tag("Pending Exclude").await;
    reader.assign(tag, "Thread", pending_thread).await;
    assert_eq!(
        reader
            .patch_filters(json!({
                "include_mode": "any",
                "include_tag_ids": [],
                "exclude_tag_ids": [tag]
            }))
            .await
            .0,
        StatusCode::OK
    );

    // The filtered pool no longer offers that face, but the already-pending
    // offer keeps the same thread so the reader can finish the read.
    assert!(!thread_ids(&reader.eligible().await).contains(&pending_thread));
    let (status, bootstrap) = reader.send("GET", "/api/v2/roll/bootstrap", None).await;
    assert_eq!(status, StatusCode::OK, "{bootstrap:?}");
    assert_eq!(
        bootstrap["pending_thread_id"].as_i64().unwrap() as i32,
        pending_thread
    );
}

#[tokio::test]
async fn an_offer_with_an_empty_filtered_pool_names_the_filters_truthfully() {
    let (reader, _series) = reader_with_series(2).await;
    let tag = reader.create_tag("Matches Nothing").await;
    assert_eq!(
        reader
            .patch_filters(json!({
                "include_mode": "any",
                "include_tag_ids": [tag],
                "exclude_tag_ids": []
            }))
            .await
            .0,
        StatusCode::OK
    );
    reader.initialize_session().await;
    let (status, body) = reader
        .send(
            "POST",
            "/api/v2/roll/offer",
            Some(json!({
                "timezone": "UTC",
                "snoozed_thread_ids": [],
                "idempotency_key": offer_key(),
            })),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body:?}");
    assert_eq!(
        body["detail"],
        "No eligible comics match your Roll tag filters. Clear or change the filters in Roll."
    );
}

#[tokio::test]
async fn clearing_the_setting_restores_the_unfiltered_pool() {
    let (reader, series) = reader_with_series(3).await;
    let tag = reader.create_tag("Temporary").await;
    reader.assign(tag, "Thread", series[0].0).await;
    assert_eq!(
        reader
            .patch_filters(json!({
                "include_mode": "any",
                "include_tag_ids": [],
                "exclude_tag_ids": [tag]
            }))
            .await
            .0,
        StatusCode::OK
    );
    assert_eq!(thread_ids(&reader.eligible().await).len(), 2);
    assert_eq!(
        reader
            .patch_filters(json!({
                "include_mode": "any",
                "include_tag_ids": [],
                "exclude_tag_ids": []
            }))
            .await
            .0,
        StatusCode::OK
    );
    assert_eq!(thread_ids(&reader.eligible().await).len(), 3);
    let (_, body) = reader.send("GET", "/api/v2/roll/tagFilters", None).await;
    assert_eq!(body["active"], false);
    assert_eq!(body["exclude_tags"], json!([]));
}
