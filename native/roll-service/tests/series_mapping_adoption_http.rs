#![allow(clippy::unwrap_used, clippy::expect_used)]
//! DB-backed HTTP regression for series-level ComicVine mapping of an
//! adoption-created series (#6259).
//!
//! CBL adoption names the thread it creates `CBL: <series> (<launch year>)`,
//! and appends ` (run N)` when the same series is adopted twice. The Queue
//! bootstrap plan compared the thread title to the provider volume name with
//! exact normalized equality, so the correct volume was refused with
//! `queue_thread_bootstrap_volume_identity_mismatch` until the reader renamed
//! the series to the exact volume name. Both tests drive the mounted router
//! against the canonical disposable PostgreSQL schema with a synthetic volume
//! roster, and hard-fail without `RUST_ROLL_TEST_DATABASE_URL`.

#[path = "series_mapping_support.rs"]
mod series_mapping_support;

use axum::http::StatusCode;
use comicpile_roll_service::test_support;
use serde_json::{json, Value};
use series_mapping_support::{
    assert_no_mapping_writes, clear_roster, confirmed_external_id, confirmed_ids, entry_refs,
    first_issue_id, install_roster, numbered_entries, post_json, setup_adoption, Ctx,
};

// The DB harness lives in the shared support module; keep the authoritative
// markers in this crate for scripts/check_native_route_db_tests.mjs, which
// scans top-level test files only.
#[allow(dead_code)]
const _DB_ROUTE_GUARD: &str =
    "test_support::test_state test_support::reset_for_test /api/v2/seriesMappings:preview";

/// The reported production title: the series was created by adopting it from a
/// CBL list, so ComicPile named it, not the reader.
const ADOPTION_TITLE: &str = "CBL: Cosmic Odyssey (1988)";
/// The real ComicVine volume name for that series.
const VOLUME_NAME: &str = "Cosmic Odyssey";
/// A second adoption of the same series keeps the year and adds a run marker.
const ADOPTION_RUN_TITLE: &str = "CBL: Cosmic Odyssey (1988) (run 2)";
const ISSUE_COUNT: i32 = 4;
const PREVIEW_URI: &str = "/api/v2/seriesMappings:preview";
const COMMIT_URI: &str = "/api/v2/series-mapping-commits";

/// POST the Queue bootstrap preview exactly as `useQueueSeriesMapping` does.
async fn preview(ctx: &Ctx, external_id: &str, origin_issue_id: i32) -> Value {
    let (status, body) = post_json(
        &ctx.state,
        &ctx.token,
        &ctx.csrf,
        PREVIEW_URI,
        json!({
            "origin_issue_id": origin_issue_id,
            "provider": "comicvine",
            "provider_series_external_id": external_id,
            "scope_mode": "queue_thread_bootstrap",
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body
}

async fn commit(ctx: &Ctx, token: &str, key: &str, ids: Vec<String>) -> (StatusCode, Value) {
    post_json(
        &ctx.state,
        &ctx.token,
        &ctx.csrf,
        COMMIT_URI,
        json!({
            "preview_token": token,
            "idempotency_key": key,
            "approved_row_ids": ids,
        }),
    )
    .await
}

/// The reported defect: mapping the correct volume to a series named by CBL
/// adoption is refused with an identity mismatch.
#[tokio::test]
async fn adoption_titled_series_maps_to_its_real_comicvine_volume() {
    let ctx = setup_adoption(ADOPTION_TITLE, ISSUE_COUNT).await;
    let origin_issue_id = first_issue_id(&ctx.state, ctx.thread_id).await;
    let volume = "4050-6259-cosmic-odyssey";
    let entries = numbered_entries(501_000, ISSUE_COUNT);
    install_roster(volume, VOLUME_NAME, 1988, &entry_refs(&entries));

    let body = preview(&ctx, volume, origin_issue_id).await;

    assert_eq!(body["scope"]["status"], "available", "{body}");
    assert_eq!(
        body["scope"]["basis"], "queue_thread_bootstrap_exact_match",
        "{body}"
    );
    assert_eq!(body["scope"]["origin_issue_id"], json!(origin_issue_id));
    assert!(
        body["preview_token"].is_string(),
        "an available scope must issue a token: {body}"
    );
    assert_eq!(
        body["counts"]["safe_exact_match"],
        json!(ISSUE_COUNT),
        "{body}"
    );
    assert_eq!(body["rows"].as_array().map(Vec::len), Some(4), "{body}");
    assert!(
        body["rows"]
            .as_array()
            .unwrap()
            .iter()
            .all(|row| row["thread_id"].as_i64() == Some(i64::from(ctx.thread_id))),
        "every owned row stays owned: {body}"
    );
    assert_no_mapping_writes(&ctx.state).await;
    clear_roster(volume);
}

/// A repeated adoption of the same series carries the extra " (run N)" marker.
#[tokio::test]
async fn repeated_adoption_title_maps_to_its_real_comicvine_volume() {
    let ctx = setup_adoption(ADOPTION_RUN_TITLE, ISSUE_COUNT).await;
    let origin_issue_id = first_issue_id(&ctx.state, ctx.thread_id).await;
    let volume = "4050-6259-cosmic-odyssey-run-2";
    let entries = numbered_entries(502_000, ISSUE_COUNT);
    install_roster(volume, VOLUME_NAME, 1988, &entry_refs(&entries));

    let body = preview(&ctx, volume, origin_issue_id).await;

    assert_eq!(body["scope"]["status"], "available", "{body}");
    assert_eq!(
        body["scope"]["basis"], "queue_thread_bootstrap_exact_match",
        "{body}"
    );
    clear_roster(volume);
}

/// An unrelated volume against an adoption-titled series loads a reviewable
/// preview instead of a hard refusal: the verified rows stay visible but none
/// is pre-selected, so the reader must explicitly select before anything is
/// committed.
#[tokio::test]
async fn unrelated_volume_loads_reviewable_rows_for_an_adoption_titled_series() {
    let ctx = setup_adoption(ADOPTION_TITLE, ISSUE_COUNT).await;
    let origin_issue_id = first_issue_id(&ctx.state, ctx.thread_id).await;
    let volume = "4050-6259-unrelated";
    let entries = numbered_entries(503_000, ISSUE_COUNT);
    install_roster(volume, "An Unrelated Comic", 1988, &entry_refs(&entries));

    let body = preview(&ctx, volume, origin_issue_id).await;

    assert_eq!(body["scope"]["status"], "available", "{body}");
    assert_eq!(
        body["scope"]["basis"], "queue_thread_bootstrap_volume_identity_mismatch",
        "{body}"
    );
    assert!(
        body["preview_token"].is_string(),
        "a token must be issued on mismatch: {body}"
    );
    assert_eq!(body["rows"].as_array().map(Vec::len), Some(4), "{body}");
    assert_eq!(body["counts"]["safe_exact_match"], json!(4), "{body}");
    // No row is pre-selected: the reader must explicitly choose each row.
    let rows = body["rows"].as_array().unwrap();
    assert!(
        rows.iter()
            .all(|row| row["default_selected"] == json!(false)),
        "no row is pre-selected on a mismatched title: {body}"
    );
    assert_no_mapping_writes(&ctx.state).await;
    clear_roster(volume);
}

/// #6343: a conflicting confirmed mapping must not discard the still-valid
/// approved rows. The conflicting row is refused before any write and its
/// existing mapping is never replaced.
#[tokio::test]
async fn approved_rows_commit_past_a_conflicting_confirmed_mapping() {
    let ctx = setup_adoption(ADOPTION_TITLE, ISSUE_COUNT).await;
    let volume = "4050-6343-adoption-commit";
    let entries = numbered_entries(504_000, ISSUE_COUNT);
    install_roster(volume, VOLUME_NAME, 1988, &entry_refs(&entries));
    let body = preview(
        &ctx,
        volume,
        first_issue_id(&ctx.state, ctx.thread_id).await,
    )
    .await;
    let token = body["preview_token"].as_str().unwrap();
    let issue_ids: Vec<i32> = body["rows"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|row| row["issue_id"].as_i64().map(|id| id as i32))
        .collect();
    let id = |issue: i32| {
        body["rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["issue_id"] == json!(issue))
            .unwrap()["row_id"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let first = id(issue_ids[0]);

    // A concurrent writer confirmed issue #1 to a different identity between
    // preview and commit. That row is refused; its mapping is never replaced.
    let conn = ctx.state.pool.get().await.unwrap();
    let conflicting: i32 = conn
        .query_one(
            "INSERT INTO external_identities
               (provider, entity_type, external_id, metadata_json, created_at, updated_at)
             VALUES ('comicvine', 'issue', 'adoption-conflict-identity', '{}'::json, NOW(), NOW())
             RETURNING id",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    conn.execute(
        "INSERT INTO issue_external_identity_mappings
           (issue_id, external_identity_id, status, evidence_source, confidence,
            created_at, updated_at, evidence_json)
         VALUES ($1, $2, 'confirmed', 'test', 1.0, NOW(), NOW(), '{}'::json)",
        &[&issue_ids[0], &conflicting],
    )
    .await
    .unwrap();
    drop(conn);

    let (status, committed) = commit(
        &ctx,
        token,
        "adoption-commit-key",
        vec![first.clone(), id(issue_ids[1])],
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{committed}");
    assert_eq!(
        committed["confirmed_issue_ids"],
        json!([issue_ids[1]]),
        "{committed}"
    );
    let refused = committed["refused_rows"].as_array().unwrap();
    assert_eq!(refused.len(), 1, "{committed}");
    assert_eq!(refused[0]["row_id"], first);
    assert_eq!(refused[0]["reason_code"], "row_not_approvable");
    assert_eq!(
        confirmed_external_id(&ctx.state, issue_ids[0])
            .await
            .as_deref(),
        Some("adoption-conflict-identity"),
        "the existing confirmed mapping is never erased"
    );
    clear_roster(volume);
}
