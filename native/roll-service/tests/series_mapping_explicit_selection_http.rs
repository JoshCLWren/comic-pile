#![allow(clippy::unwrap_used, clippy::expect_used)]
//! DB-backed HTTP coverage for #6344 criterion 3: a deliberately different
//! local alias plus an explicitly selected volume must never silently confirm
//! a low-confidence automatic result, and two same-numbered issues living in
//! two different provider volumes never auto-merge. Drives the mounted router
//! against the canonical disposable PostgreSQL schema with synthetic volume
//! rosters; hard-fails without `RUST_ROLL_TEST_DATABASE_URL`.

mod series_mapping_support;

use axum::http::StatusCode;
use serde_json::{json, Value};
use series_mapping_support::{
    assert_no_mapping_writes, clear_roster, confirmed_external_ids, confirmed_identity_count,
    confirmed_ids, install_roster, post_json, series_link_saved, setup_mapping, thread_title,
    unread_count, Ctx,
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

fn selected_row_ids(body: &Value) -> Vec<String> {
    body["rows"]
        .as_array()
        .expect("preview rows")
        .iter()
        .map(|row| row["row_id"].as_str().expect("row id").to_owned())
        .collect()
}

fn rows_are_unselected(body: &Value) -> bool {
    body["rows"]
        .as_array()
        .expect("preview rows")
        .iter()
        .all(|row| row["default_selected"] == json!(false))
}

/// A deliberately different local alias plus an explicitly selected volume
/// never silently confirms a low-confidence automatic result: the preview
/// stays reviewable with no pre-selection, and the explicit selection commits
/// only that volume's verified rows without renaming the thread.
#[tokio::test]
async fn deliberate_alias_does_not_silently_confirm_but_explicit_selection_commits() {
    let ctx = setup_mapping("xmen-alias", "Uncanny X-Men", &["1", "2", "3"]).await;
    let volume = "4050-6344-uncanny-xmen";
    install_roster(
        volume,
        "X-Men: Legacy",
        1980,
        &[("1", 701_001), ("2", 701_002), ("3", 701_003)],
    );

    let (status, body) = preview(&ctx, volume).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["scope"]["status"], "available", "{body}");
    assert_eq!(
        body["scope"]["basis"], "queue_thread_bootstrap_volume_identity_mismatch",
        "{body}"
    );
    assert!(
        body["preview_token"].is_string(),
        "a token must be issued on mismatch: {body}"
    );
    assert_eq!(body["counts"]["safe_exact_match"], json!(3), "{body}");
    assert_eq!(body["rows"].as_array().map(Vec::len), Some(3), "{body}");
    assert!(
        rows_are_unselected(&body),
        "no row may be pre-selected on a mismatched title: {body}"
    );
    // The mismatch is evidence to explain: the preview writes nothing.
    assert_no_mapping_writes(&ctx.state).await;
    let preview_token = body["preview_token"].as_str().expect("token").to_string();
    let approved = selected_row_ids(&body);
    assert_eq!(approved.len(), 3, "{body}");

    // The reader explicitly selects every verified row of that volume.
    let (status, committed) =
        commit(&ctx, &preview_token, "explicit-alias-selection", approved).await;
    assert_eq!(status, StatusCode::OK, "{committed}");
    let mut expected = ctx.issue_ids.clone();
    expected.sort_unstable();
    assert_eq!(confirmed_ids(&committed), expected, "{committed}");

    assert_eq!(
        thread_title(&ctx.state, ctx.thread_id).await,
        "Uncanny X-Men",
        "the reader's thread title is never renamed"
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
    assert_eq!(
        confirmed_external_ids(&ctx.state, ctx.thread_id).await,
        vec![
            format!("{volume}-issue-1"),
            format!("{volume}-issue-2"),
            format!("{volume}-issue-3"),
        ],
        "only the explicitly selected volume is committed"
    );
    clear_roster(volume);
}

/// Two same-numbered issues in different volumes never auto-merge: each
/// volume's rows carry only that volume's provider ids, nothing is
/// pre-selected on either mismatched preview, and an explicit selection
/// confirms only the chosen volume while the other stays unconfirmed.
#[tokio::test]
async fn mismatched_title_never_auto_confirms_or_merges_issues() {
    let ctx = setup_mapping("mystery-alias", "Mystery Alias", &["1", "2"]).await;
    let volume = "4050-6344-mystery";
    let other_volume = "4050-6344-other-volume";
    install_roster(
        volume,
        "Other Series",
        1980,
        &[("1", 801_001), ("2", 801_002)],
    );
    install_roster(
        other_volume,
        "Another Series",
        1980,
        &[("1", 802_001), ("2", 802_002)],
    );

    let (status, body) = preview(&ctx, volume).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["scope"]["status"], "available", "{body}");
    assert_eq!(
        body["scope"]["basis"], "queue_thread_bootstrap_volume_identity_mismatch",
        "{body}"
    );
    assert_eq!(body["counts"]["safe_exact_match"], json!(2), "{body}");
    assert_eq!(body["rows"].as_array().map(Vec::len), Some(2), "{body}");
    assert!(
        rows_are_unselected(&body),
        "no row is pre-selected on a mismatched title: {body}"
    );
    let preview_token = body["preview_token"].as_str().expect("token").to_string();

    // The same-numbered rows of the other volume appear only under that
    // volume's own preview, and none is pre-selected either.
    let (status, other_body) = preview(&ctx, other_volume).await;
    assert_eq!(status, StatusCode::OK, "{other_body}");
    assert_eq!(
        other_body["scope"]["basis"], "queue_thread_bootstrap_volume_identity_mismatch",
        "{other_body}"
    );
    let other_rows = other_body["rows"].as_array().expect("rows");
    assert_eq!(other_rows.len(), 2, "{other_body}");
    assert!(
        rows_are_unselected(&other_body),
        "no other-volume row is pre-selected: {other_body}"
    );
    assert!(
        other_rows.iter().all(|row| row["external_id"]
            .as_str()
            .is_some_and(|id| id.starts_with(other_volume))),
        "each volume's rows carry only that volume's provider ids: {other_body}"
    );
    // Neither preview wrote anything: no automatic result was confirmed.
    assert_no_mapping_writes(&ctx.state).await;

    let approved = selected_row_ids(&body);
    let (status, committed) =
        commit(&ctx, &preview_token, "explicit-mystery-selection", approved).await;
    assert_eq!(status, StatusCode::OK, "{committed}");
    let mut expected = ctx.issue_ids.clone();
    expected.sort_unstable();
    assert_eq!(confirmed_ids(&committed), expected, "{committed}");

    assert_eq!(
        thread_title(&ctx.state, ctx.thread_id).await,
        "Mystery Alias",
        "the reader's thread title is never renamed"
    );
    assert_eq!(
        confirmed_external_ids(&ctx.state, ctx.thread_id).await,
        vec![format!("{volume}-issue-1"), format!("{volume}-issue-2")],
        "each issue keeps its own provider identity; none are merged"
    );
    for number in ["1", "2"] {
        assert_eq!(
            confirmed_identity_count(&ctx.state, &format!("{other_volume}-issue-{number}")).await,
            0,
            "the unselected volume's issue {number} stays unconfirmed"
        );
    }
    clear_roster(volume);
    clear_roster(other_volume);
}
