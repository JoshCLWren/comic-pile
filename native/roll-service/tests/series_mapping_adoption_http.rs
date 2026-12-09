#![allow(clippy::unwrap_used, clippy::expect_used)]
//! DB-backed HTTP regression for series-level ComicVine mapping of an
//! adoption-created series (#6259).
//!
//! CBL adoption names the thread it creates `CBL: <series> (<launch year>)`,
//! and appends ` (run N)` when the same series is adopted twice. The Queue
//! bootstrap plan compared the thread title to the provider volume name with
//! exact normalized equality, so the correct volume was refused with
//! `queue_thread_bootstrap_volume_identity_mismatch` until the reader renamed
//! the series to the exact volume name.
//!
//! Shared infrastructure (Ctx, setup, preview, commit, fixtures) has been
//! moved to `series_mapping_test_support` to keep this file under the
//! 500-line ratchet limit.

use comicpile_roll_service::tests::series_mapping_test_support::*;
use serde_json::{json, Value};

const ISSUE_COUNT: i32 = 4;

/// An owned thread carrying one unread issue per roster entry, exactly as a
/// restored CBL adoption leaves the queue.
async fn seed_adoption_series(state: &Arc<comicpile_roll_service::AppState>, user_id: i32, thread_title: &str) -> i32 {
    series_mapping_test_support::seed_adoption_series(state, user_id, thread_title).await
}

/// The provider volume and its issue roster, the shape `catalog_volume_roster`
/// returns to the plan builder.
fn volume_fixture(external_id: &str, name: &str) -> Value {
    series_mapping_test_support::volume_fixture(external_id, name, ISSUE_COUNT)
}

/// Roster entries with distinct ids and covers for persistence asserts.
fn roster_fixture(external_id: &str, first_provider_id: i64) -> Vec<Value> {
    series_mapping_test_support::roster_fixture(external_id, first_provider_id)
}

/// Register through the mounted route so the reader, token and CSRF cookie are
/// the real ones the preview handler validates.
async fn register_user(state: &Arc<comicpile_roll_service::AppState>, username: &str) -> (String, String, i32) {
    series_mapping_test_support::register_user(state, username).await
}

/// Seed a thread carrying one unread issue per roster entry, exactly as a
/// restored CBL adoption leaves the queue.
async fn seed_adoption_series_impl(state: &Arc<comicpile_roll_service::AppState>, user_id: i32, thread_title: &str) -> i32 {
    series_mapping_test_support::seed_adoption_series(state, user_id, thread_title).await
}

/// POST the Queue bootstrap preview exactly as `useQueueSeriesMapping` does.
async fn preview(ctx: &series_mapping_test_support::Ctx, external_id: &str, origin_issue_id: i32) -> Value {
    series_mapping_test_support::preview(ctx, external_id, origin_issue_id).await
}

/// First issue ID from the test's thread.
pub fn first_issue_id(state: &Arc<comicpile_roll_service::AppState>, thread_id: i32) -> i32 {
    series_mapping_test_support::first_issue_id(state, thread_id)
}

/// Thread ID from the test's thread.
pub fn adoption_thread_id(ctx: &series_mapping_test_support::Ctx) -> i32 {
    series_mapping_test_support::adoption_thread_id(ctx)
}

/// POST the commit endpoint.
async fn commit(ctx: &series_mapping_test_support::Ctx, token: &str, key: &str, ids: Vec<String>) -> (StatusCode, Value) {
    series_mapping_test_support::commit(ctx, token, key, ids).await
}

/// Clear test volume roster.
pub fn clear_test_volume_roster(volume: &str) {
    series_mapping_test_support::clear_test_volume_roster(volume);
}

/// A thread ID from the test's thread (internal helper).
pub fn adoption_thread_id_impl(ctx: &series_mapping_test_support::Ctx) -> i32 {
    series_mapping_test_support::adoption_thread_id(ctx)
}

/// Assert that no mapping writes occurred during a preview.
async fn assert_no_mapping_writes(ctx: &series_mapping_test_support::Ctx) {
    let connection = ctx.state.pool.get().await.unwrap();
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

/// An owned thread carrying one unread issue per roster entry, exactly as a
/// restored CBL adoption leaves the queue.
async fn seed_adoption_series_direct(state: &Arc<comicpile_roll_service::AppState>, user_id: i32, thread_title: &str) -> i32 {
    series_mapping_test_support::seed_adoption_series(state, user_id, thread_title).await
}

/// The reported defect: mapping the correct volume to a series named by CBL
/// adoption is refused with an identity mismatch.
#[tokio::test]
async fn adoption_titled_series_maps_to_its_real_comicvine_volume() {
    let ctx = setup(ADOPTION_TITLE).await;
    let thread_id = adoption_thread_id(&ctx).await;
    let origin_issue_id = first_issue_id(&ctx.state, thread_id).await;
    let volume = "4050-6259-cosmic-odyssey";
    test_support::install_test_volume_roster(
        volume,
        volume_fixture(volume, VOLUME_NAME),
        roster_fixture(volume, 501_000),
    );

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
            .all(|row| row["thread_id"].as_i64() == Some(i64::from(thread_id))),
        "every owned row stays owned: {body}"
    );
    assert_no_mapping_writes(&ctx).await;
    test_support::clear_test_volume_roster(volume);
}

/// A repeated adoption of the same series keeps the extra " (run N)" marker.
#[tokio::test]
async fn repeated_adoption_title_maps_to_its_real_comicvine_volume() {
    let ctx = setup(ADOPTION_RUN_TITLE).await;
    let thread_id = adoption_thread_id(&ctx).await;
    let origin_issue_id = first_issue_id(&ctx.state, thread_id).await;
    let volume = "4050-6259-cosmic-odyssey-run-2";
    test_support::install_test_volume_roster(
        volume,
        volume_fixture(volume, VOLUME_NAME),
        roster_fixture(volume, 502_000),
    );

    let body = preview(&ctx, volume, origin_issue_id).await;

    assert_eq!(body["scope"]["status"], "available", "{body}");
    assert_eq!(
        body["scope"]["basis"], "queue_thread_bootstrap_exact_match",
        "{body}"
    );
    test_support::clear_test_volume_roster(volume);
}

/// An unrelated volume against an adoption-titled series loads a reviewable
/// preview instead of a hard refusal: the verified rows stay visible but none
/// is pre-selected, so the reader must explicitly select before anything is
/// committed.
#[tokio::test]
async fn unrelated_volume_loads_reviewable_rows_for_an_adoption_titled_series() {
    let ctx = setup(ADOPTION_TITLE).await;
    let thread_id = adoption_thread_id(&ctx).await;
    let origin_issue_id = first_issue_id(&ctx.state, thread_id).await;
    let volume = "4050-6259-unrelated";
    test_support::install_test_volume_roster(
        volume,
        volume_fixture(volume, "An Unrelated Comic"),
        roster_fixture(volume, 503_000),
    );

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
        "no row may be default-selected on a mismatched title: {body}"
    );
    assert_no_mapping_writes(&ctx).await;
    test_support::clear_test_volume_roster(volume);
}

/// #6343: a conflicting confirmed mapping must not discard the still-valid
/// approved rows. The conflicting row is refused before any write and its
/// existing mapping is never replaced.
#[tokio::test]
async fn approved_rows_commit_past_a_conflicting_confirmed_mapping() {
    let ctx = setup(ADOPTION_TITLE).await;
    let thread_id = adoption_thread_id(&ctx).await;
    let volume = "4050-6343-adoption-commit";
    test_support::install_test_volume_roster(
        volume,
        volume_fixture(volume, VOLUME_NAME),
        roster_fixture(volume, 504_000),
    );
    let body = preview(&ctx, volume, first_issue_id(&ctx.state, thread_id).await).await;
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

    let (status, committed) = commit(&ctx, token, "adoption-commit-key", vec![first.clone(), id(issue_ids[1])]).await;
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
    test_support::clear_test_volume_roster(volume);
}

/// A preview is read-only: approving a scope never happens here, and nothing
/// may be written on the reader's behalf.
async fn assert_no_mapping_writes2(ctx: &series_mapping_test_support::Ctx) {
    let connection = ctx.state.pool.get().await.unwrap();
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
