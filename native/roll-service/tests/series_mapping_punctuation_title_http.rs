#![allow(clippy::unwrap_used, clippy::expect_used)]
//! DB-backed HTTP regression coverage for #5434 partial series mapping:
//! title punctuation tolerance (#6344).
//!
//! The Queue bootstrap preview compares the owned thread title to the provider
//! volume name, so `X-Men — Legacy` must accept `X-Men: Legacy` without a
//! rename: an available preview, a 200 commit of the unique verified rows, and
//! persisted provider identities with their roster covers. Drives the mounted
//! router against the canonical disposable PostgreSQL schema with a synthetic
//! volume roster; hard-fails without `RUST_ROLL_TEST_DATABASE_URL`.

mod series_mapping_support;

use axum::http::StatusCode;
use serde_json::{json, Value};
use series_mapping_support::{
    clear_roster, confirmed_identity, confirmed_ids, default_selected_row_ids, install_roster,
    post_json, series_link_saved, setup_mapping, thread_title, unread_count, Ctx,
};

// The DB harness lives in the shared support module; keep the authoritative
// markers in this crate for scripts/check_native_route_db_tests.mjs, which
// scans top-level test files only.
#[allow(dead_code)]
const _DB_ROUTE_GUARD: &str = "test_support::test_state test_support::reset_for_test";

const PREVIEW_URI: &str = "/api/v2/seriesMappings:preview";
const COMMIT_URI: &str = "/api/v2/series-mapping-commits";

/// POST the Queue bootstrap preview exactly as `useQueueSeriesMapping` does.
async fn preview(ctx: &Ctx, external_id: &str) -> (StatusCode, Value) {
    post_json(
        &ctx.state,
        &ctx.token,
        &ctx.csrf,
        PREVIEW_URI,
        json!({
            "origin_issue_id": ctx.issue_ids[0],
            "provider": "comicvine",
            "provider_series_external_id": external_id,
            "scope_mode": "queue_thread_bootstrap",
        }),
    )
    .await
}

async fn commit(
    ctx: &Ctx,
    preview_token: &str,
    key: &str,
    approved: Vec<String>,
) -> (StatusCode, Value) {
    post_json(
        &ctx.state,
        &ctx.token,
        &ctx.csrf,
        COMMIT_URI,
        json!({
            "preview_token": preview_token,
            "idempotency_key": key,
            "approved_row_ids": approved,
        }),
    )
    .await
}

#[tokio::test]
async fn punctuation_variant_title_previews_commits_and_keeps_thread_title() {
    let ctx = setup_mapping("xmen-punct", "X-Men — Legacy", &["1", "2", "3"]).await;
    let volume = "4050-5434-xmen-legacy";
    install_roster(
        volume,
        "X-Men: Legacy",
        1980,
        &[("1", 601_001), ("2", 601_002), ("3", 601_003)],
    );

    let (status, body) = preview(&ctx, volume).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["scope"]["status"], "available", "{body}");
    assert_eq!(
        body["scope"]["basis"], "queue_thread_bootstrap_exact_match",
        "{body}"
    );
    assert_eq!(body["counts"]["safe_exact_match"], json!(3), "{body}");
    let preview_token = body["preview_token"].as_str().expect("token").to_string();
    let approved = default_selected_row_ids(&body);
    assert_eq!(approved.len(), 3, "{body}");

    let (status, committed) = commit(&ctx, &preview_token, "a39-punctuation", approved).await;
    assert_eq!(status, StatusCode::OK, "{committed}");
    let mut expected = ctx.issue_ids.clone();
    expected.sort_unstable();
    assert_eq!(confirmed_ids(&committed), expected, "{committed}");

    assert_eq!(
        thread_title(&ctx.state, ctx.thread_id).await,
        "X-Men — Legacy",
        "the reader's thread title is never rewritten"
    );
    assert!(
        series_link_saved(&ctx.state, ctx.thread_id, volume).await,
        "the selected series identity is saved"
    );
    assert_eq!(
        unread_count(&ctx.state, ctx.thread_id).await,
        3,
        "reading state and order stay untouched"
    );

    // Every verified row persists its own provider identity and roster cover.
    for (index, issue_id) in ctx.issue_ids.iter().enumerate() {
        let number = index + 1;
        let (external_id, cover) = confirmed_identity(&ctx.state, *issue_id)
            .await
            .expect("a verified row must persist its provider identity");
        assert_eq!(
            external_id,
            format!("{volume}-issue-{number}"),
            "issue {number} keeps its unique provider id"
        );
        assert_eq!(
            cover.as_deref(),
            Some(format!("https://comicvine.example/{volume}/{number}.jpg").as_str()),
            "issue {number} keeps its verified cover"
        );
    }
    clear_roster(volume);
}
