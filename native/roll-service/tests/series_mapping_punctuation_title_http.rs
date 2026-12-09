#![allow(clippy::unwrap_used, clippy::expect_used)]
//! DB-backed HTTP regression coverage for #5434 partial series mapping:
//! title punctuation tolerance (#6344).
//! Drives the mounted router against the canonical disposable PostgreSQL
//! schema with a synthetic volume roster; hard-fails without
//! `RUST_ROLL_TEST_DATABASE_URL`.

#[path = "series_mapping_support.rs"]
mod series_mapping_support;

use axum::http::StatusCode;
use comicpile_roll_service::test_support;
use serde_json::{json, Value};
use series_mapping_support::{
    clear_roster, confirmed_external_ids, confirmed_identity, confirmed_identity_count,
    confirmed_ids, default_selected_row_ids, post_json, roster_fixture, series_link_saved,
    setup_mapping, thread_title, unread_count, volume_fixture, Ctx,
};

// The DB harness lives in the shared support module; keep the authoritative
// markers in this crate for scripts/check_native_route_db_tests.mjs, which
// scans top-level test files only.
#[allow(dead_code)]
const _DB_ROUTE_GUARD: &str =
    "test_support::test_state test_support::reset_for_test /api/v2/seriesMappings:preview";

const PREVIEW_URI: &str = "/api/v2/seriesMappings:preview";
const COMMIT_URI: &str = "/api/v2/series-mapping-commits";

async fn setup(label: &str, thread_title: &str, numbers: &[&str]) -> Ctx {
    setup_mapping(label, thread_title, numbers).await
}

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
    let ctx = setup("xmen-punct", "X-Men — Legacy", &["1", "2", "3"]).await;
    let volume = "4050-5434-xmen-legacy";
    test_support::install_test_volume_roster(
        volume,
        volume_fixture(volume, "X-Men: Legacy", 1980, 3),
        roster_fixture(volume, &[("1", 601_001), ("2", 601_002), ("3", 601_003)]),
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
    let series_link = series_link_saved(&ctx.state, ctx.thread_id, volume).await;
    assert!(series_link, "the selected series identity is saved");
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

/// Criterion: a deliberately different local alias plus an explicitly selected
/// volume does not silently confirm a low-confidence automatic result, yet the
/// explicit selection commits only that volume's verified rows without
/// renaming the thread.
#[tokio::test]
async fn deliberate_alias_does_not_silently_confirm_but_explicit_selection_commits() {
    let ctx = setup("xmen-alias", "Uncanny X-Men", &["1", "2", "3"]).await;
    let volume = "4050-6344-uncanny-xmen";
    test_support::install_test_volume_roster(
        volume,
        volume_fixture(volume, "X-Men: Legacy", 1980, 3),
        roster_fixture(volume, &[("1", 701_001), ("2", 701_002), ("3", 701_003)]),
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
    let rows = body["rows"].as_array().expect("rows");
    assert_eq!(rows.len(), 3, "{body}");
    // No row is pre-selected: the mismatch is evidence to explain, not a silent
    // confirmation.
    assert!(
        rows.iter()
            .all(|row| row["default_selected"] == json!(false)),
        "no row may be default-selected on a mismatched title: {body}"
    );
    let preview_token = body["preview_token"].as_str().expect("token").to_string();

    // The reader explicitly selects every verified row.
    let approved: Vec<String> = rows
        .iter()
        .map(|row| row["row_id"].as_str().expect("row id").to_owned())
        .collect();
    assert_eq!(approved.len(), 3, "{body}");

    let (status, committed) =
        commit(&ctx, &preview_token, "explicit-alias-selection", approved).await;
    assert_eq!(status, StatusCode::OK, "{committed}");
    let mut expected = ctx.issue_ids.clone();
    expected.sort_unstable();
    assert_eq!(confirmed_ids(&committed), expected, "{committed}");

    // The thread title is never renamed.
    assert_eq!(
        thread_title(&ctx.state, ctx.thread_id).await,
        "Uncanny X-Men",
        "the reader's thread title is never renamed"
    );
    let series_link = series_link_saved(&ctx.state, ctx.thread_id, volume).await;
    assert!(series_link, "the selected series identity is saved");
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

/// Criterion: two same-numbered issues in different volumes never auto-merge.
/// Two volumes carry issues 1 and 2; with a mismatched title no row is
/// pre-selected, and an explicit selection confirms only the chosen volume's
/// rows. The unselected volume's identities are never written.
#[tokio::test]
async fn mismatched_title_never_auto_confirms_or_merges_issues() {
    let ctx = setup("mystery-alias", "Mystery Alias", &["1", "2"]).await;
    let volume = "4050-6344-mystery";
    let other_volume = "4050-6344-other-volume";
    test_support::install_test_volume_roster(
        volume,
        volume_fixture(volume, "Other Series", 1980, 2),
        roster_fixture(volume, &[("1", 801_001), ("2", 801_002)]),
    );
    test_support::install_test_volume_roster(
        other_volume,
        volume_fixture(other_volume, "Another Series", 1980, 2),
        roster_fixture(other_volume, &[("1", 802_001), ("2", 802_002)]),
    );

    let (status, body) = preview(&ctx, volume).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["scope"]["status"], "available", "{body}");
    assert_eq!(
        body["scope"]["basis"], "queue_thread_bootstrap_volume_identity_mismatch",
        "{body}"
    );
    let rows = body["rows"].as_array().expect("rows");
    assert_eq!(rows.len(), 2, "{body}");
    assert!(
        rows.iter()
            .all(|row| row["default_selected"] == json!(false)),
        "no row is pre-selected on a mismatched title: {body}"
    );
    assert_eq!(body["counts"]["safe_exact_match"], json!(2), "{body}");
    let preview_token = body["preview_token"].as_str().expect("token").to_string();

    // The same-numbered rows from the other volume are visible only under that
    // volume's own explicit preview, and none is pre-selected either.
    let (status, other_body) = preview(&ctx, other_volume).await;
    assert_eq!(status, StatusCode::OK, "{other_body}");
    assert_eq!(
        other_body["scope"]["basis"], "queue_thread_bootstrap_volume_identity_mismatch",
        "{other_body}"
    );
    let other_rows = other_body["rows"].as_array().expect("rows");
    assert_eq!(other_rows.len(), 2, "{other_body}");
    assert!(
        other_rows
            .iter()
            .all(|row| row["default_selected"] == json!(false)),
        "no other-volume row is pre-selected: {other_body}"
    );
    assert!(
        other_rows.iter().all(|row| row["external_id"]
            .as_str()
            .is_some_and(|id| id.starts_with(other_volume))),
        "each volume's rows carry only that volume's provider ids: {other_body}"
    );

    let approved: Vec<String> = rows
        .iter()
        .map(|row| row["row_id"].as_str().expect("row id").to_owned())
        .collect();

    let (status, committed) =
        commit(&ctx, &preview_token, "explicit-mystery-selection", approved).await;
    assert_eq!(status, StatusCode::OK, "{committed}");
    let mut expected = ctx.issue_ids.clone();
    expected.sort_unstable();
    assert_eq!(confirmed_ids(&committed), expected, "{committed}");

    // Each issue maps to its own selected-volume provider external_id: none are
    // merged and the unselected volume's identities remain unconfirmed.
    assert_eq!(
        thread_title(&ctx.state, ctx.thread_id).await,
        "Mystery Alias",
        "the reader's thread title is never renamed"
    );
    assert_eq!(
        confirmed_external_ids(&ctx.state, ctx.thread_id).await,
        vec![format!("{volume}-issue-1"), format!("{volume}-issue-2"),],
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
