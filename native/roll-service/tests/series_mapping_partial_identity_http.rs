#![allow(clippy::unwrap_used, clippy::expect_used)]
//! DB-backed HTTP regression coverage for #5434 partial series mapping:
//! fractional identities, title punctuation and explicit volume selection.
//! Drives the mounted router against the canonical disposable PostgreSQL
//! schema with a synthetic volume roster; hard-fails without
//! `RUST_ROLL_TEST_DATABASE_URL`.

mod support;

use axum::http::StatusCode;
use comicpile_roll_service::test_support;
use serde_json::{json, Value};
use support::*;

/// #5434 A39/C: em dash versus colon must not block an explicit volume
/// selection, and a commit never rewrites the reader's thread title.
#[tokio::test]
async fn punctuation_variant_title_previews_commits_and_keeps_thread_title() {
    let ctx = setup("xmen-punct", "X-Men — Legacy", &["1", "2", "3"]).await;
    let volume = "4050-5434-xmen-legacy";
    test_support::install_test_volume_roster(
        volume,
        volume_fixture(volume, "X-Men: Legacy", 3),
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

    // The committed provider ids and covers are readable through the live card
    // contract even though the reader's title punctuation differs.
    let (status, cards_body) = cards(&ctx, ctx.issue_ids.clone()).await;
    assert_eq!(status, StatusCode::OK, "{cards_body}");
    for (index, &issue_id) in ctx.issue_ids.iter().enumerate() {
        let number = index + 1;
        let item = card_item(&cards_body, issue_id);
        assert_eq!(
            item["comicvine_issue_id"],
            json!(format!("{volume}-issue-{number}")),
            "{item}"
        );
        assert_eq!(
            item["cover_image_url"],
            json!(format!("https://comicvine.example/{volume}/{number}.jpg")),
            "{item}"
        );
    }

    let connection = ctx.state.pool.get().await.unwrap();
    let title: String = connection
        .query_one("SELECT title FROM threads WHERE id = $1", &[&ctx.thread_id])
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        title, "X-Men — Legacy",
        "the reader's thread title is never rewritten"
    );
    let series_link: bool = connection
        .query_one(
            "SELECT EXISTS (
                SELECT 1 FROM thread_external_series_mappings tsm
                JOIN external_identities e ON e.id = tsm.external_identity_id
                WHERE tsm.thread_id = $1 AND tsm.status = 'confirmed'
                  AND e.entity_type = 'series' AND e.external_id = $2
             )",
            &[&ctx.thread_id, &volume],
        )
        .await
        .unwrap()
        .get(0);
    assert!(series_link, "the selected series identity is saved");
    let unread: i64 = connection
        .query_one(
            "SELECT count(*) FROM issues WHERE thread_id = $1 AND status = 'unread'",
            &[&ctx.thread_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(unread, 3, "reading state and order stay untouched");
    test_support::clear_test_volume_roster(volume);
}

/// #5434 A34: local #1/2 maps to unique provider #½ with id and cover saved.
#[tokio::test]
async fn unique_fraction_commits_exact_provider_identity_and_cover() {
    let ctx = setup("frac-forward", "Half Measures", &["1", "1/2", "2"]).await;
    let volume = "4050-5434-half-measures";
    test_support::install_test_volume_roster(
        volume,
        volume_fixture(volume, "Half Measures", 3),
        roster_fixture(
            volume,
            &[("1", 602_001), ("\u{00BD}", 602_002), ("2", 602_003)],
        ),
    );

    let (status, body) = preview(&ctx, volume).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["scope"]["status"], "available", "{body}");
    assert_eq!(body["counts"]["safe_exact_match"], json!(3), "{body}");
    let half_row = owned_row(&body, ctx.issue_ids[1]);
    assert_eq!(half_row["classification"], "safe_exact_match", "{half_row}");
    assert_eq!(half_row["default_selected"], json!(true), "{half_row}");
    assert_eq!(
        half_row["external_id"],
        json!(format!("{volume}-issue-\u{00BD}")),
        "{half_row}"
    );

    let preview_token = body["preview_token"].as_str().expect("token").to_string();
    let approved = default_selected_row_ids(&body);
    let (status, committed) = commit(&ctx, &preview_token, "a34-forward", approved).await;
    assert_eq!(status, StatusCode::OK, "{committed}");
    let mut expected = ctx.issue_ids.clone();
    expected.sort_unstable();
    assert_eq!(confirmed_ids(&committed), expected, "{committed}");

    let connection = ctx.state.pool.get().await.unwrap();
    let row = connection
        .query_one(
            "SELECT e.external_id, e.metadata_json
             FROM issue_external_identity_mappings m
             JOIN external_identities e ON e.id = m.external_identity_id
             WHERE m.issue_id = $1 AND m.status = 'confirmed'",
            &[&ctx.issue_ids[1]],
        )
        .await
        .unwrap();
    let external_id: String = row.get(0);
    assert_eq!(external_id, format!("{volume}-issue-\u{00BD}"));
    let metadata: Value = row.get(1);
    assert_eq!(
        metadata["primary_image"],
        json!(format!("https://comicvine.example/{volume}/\u{00BD}.jpg")),
        "the provider cover persists with the identity: {metadata}"
    );
    test_support::clear_test_volume_roster(volume);
}

/// #5434 A34 (reverse notation): local #½ maps to the unique provider #1/2.
#[tokio::test]
async fn reverse_fraction_notation_maps_to_its_unique_provider_issue() {
    let ctx = setup(
        "frac-reverse",
        "Half Measures Reverse",
        &["1", "\u{00BD}", "2"],
    )
    .await;
    let volume = "4050-5434-half-reverse";
    test_support::install_test_volume_roster(
        volume,
        volume_fixture(volume, "Half Measures Reverse", 3),
        roster_fixture(volume, &[("1", 603_001), ("1/2", 603_002), ("2", 603_003)]),
    );

    let (status, body) = preview(&ctx, volume).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["counts"]["safe_exact_match"], json!(3), "{body}");
    let half_row = owned_row(&body, ctx.issue_ids[1]);
    assert_eq!(half_row["classification"], "safe_exact_match", "{half_row}");
    assert_eq!(
        half_row["external_id"],
        json!(format!("{volume}-issue-1/2")),
        "{half_row}"
    );

    let preview_token = body["preview_token"].as_str().expect("token").to_string();
    let approved = default_selected_row_ids(&body);
    let (status, committed) = commit(&ctx, &preview_token, "a34-reverse", approved).await;
    assert_eq!(status, StatusCode::OK, "{committed}");
    let mut expected = ctx.issue_ids.clone();
    expected.sort_unstable();
    assert_eq!(confirmed_ids(&committed), expected, "{committed}");
    test_support::clear_test_volume_roster(volume);
}

/// #5434 A35: two fraction candidates are never silently selected; the
/// regular siblings stay selectable and committable.
#[tokio::test]
async fn duplicate_fraction_candidates_stay_unapproved_and_block_nothing() {
    let ctx = setup("frac-duplicate", "Double Half", &["1", "1/2", "2"]).await;
    let volume = "4050-5434-double-half";
    test_support::install_test_volume_roster(
        volume,
        volume_fixture(volume, "Double Half", 4),
        roster_fixture(
            volume,
            &[
                ("1", 604_001),
                ("1/2", 604_002),
                ("\u{00BD}", 604_003),
                ("2", 604_004),
            ],
        ),
    );

    let (status, body) = preview(&ctx, volume).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["scope"]["status"], "available", "{body}");
    assert_eq!(body["counts"]["safe_exact_match"], json!(2), "{body}");
    assert_eq!(body["counts"]["needs_review_ambiguous"], json!(1), "{body}");
    let half_row = owned_row(&body, ctx.issue_ids[1]);
    assert_eq!(
        half_row["classification"], "needs_review_ambiguous",
        "{half_row}"
    );
    assert_eq!(half_row["default_selected"], json!(false), "{half_row}");
    assert_eq!(half_row["proposed_mapping"], json!(false), "{half_row}");

    let preview_token = body["preview_token"].as_str().expect("token").to_string();
    let approved = default_selected_row_ids(&body);
    assert_eq!(approved.len(), 2, "{body}");
    let (status, committed) = commit(&ctx, &preview_token, "a35-duplicate", approved.clone()).await;
    assert_eq!(status, StatusCode::OK, "{committed}");
    let mut expected = vec![ctx.issue_ids[0], ctx.issue_ids[2]];
    expected.sort_unstable();
    assert_eq!(confirmed_ids(&committed), expected, "{committed}");
    let needs_review: Vec<i64> = committed["needs_review_issue_ids"]
        .as_array()
        .expect("needs review ids")
        .iter()
        .map(|value| value.as_i64().expect("issue id"))
        .collect();
    assert!(
        needs_review.contains(&(i64::from(ctx.issue_ids[1]))),
        "the fraction stays individually actionable: {committed}"
    );

    let half_mappings: i64 = {
        let connection = ctx.state.pool.get().await.unwrap();
        connection
            .query_one(
                "SELECT count(*) FROM issue_external_identity_mappings WHERE issue_id = $1",
                &[&ctx.issue_ids[1]],
            )
            .await
            .unwrap()
            .get(0)
    };
    assert_eq!(half_mappings, 0, "neither fraction candidate is selected");

    // #5434 A31: replaying the identical key and payload is a no-op success.
    let (status, replay) = commit(&ctx, &preview_token, "a35-duplicate", approved).await;
    assert_eq!(status, StatusCode::OK, "{replay}");
    assert_eq!(
        replay, committed,
        "identical replay returns the same receipt"
    );
    test_support::clear_test_volume_roster(volume);
}
