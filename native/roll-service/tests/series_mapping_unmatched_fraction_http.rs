#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #5434 partial-mapping HTTP regression: an unmatched fractional issue
//! never blocks its siblings; approved ids and covers read back through
//! the card contract; missing artwork never rolls back an identity.
//! Requires `RUST_ROLL_TEST_DATABASE_URL`.

mod support;

use axum::http::StatusCode;
use comicpile_roll_service::test_support;
use serde_json::json;
use support::*;

/// #5434 A25-A31/A29/A50: the roster has no #1/2; siblings commit while
/// the fraction stays unmapped; ids and covers read back through the live
/// card contract; an identical replay writes nothing new.
#[tokio::test]
async fn unmatched_fraction_commits_siblings_and_reads_back_on_cards() {
    let ctx = setup("frac-unmatched", "Half Unmatched", &["1", "1/2", "2"]).await;
    let volume = "4050-5434-half-unmatched";
    test_support::install_test_volume_roster(
        volume,
        volume_fixture(volume, "Half Unmatched", 2),
        vec![
            roster_entry(volume, "1", 605_001, true),
            roster_entry(volume, "2", 605_002, false),
        ],
    );

    let (status, body) = preview(&ctx, volume).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["scope"]["status"], "available", "{body}");
    assert_eq!(body["counts"]["safe_exact_match"], json!(2), "{body}");
    assert_eq!(body["counts"]["unresolved"], json!(1), "{body}");
    let half_row = owned_row(&body, ctx.issue_ids[1]);
    assert_eq!(half_row["classification"], "unresolved", "{half_row}");
    assert_eq!(half_row["default_selected"], json!(false), "{half_row}");
    assert_eq!(half_row["proposed_mapping"], json!(false), "{half_row}");
    assert_eq!(
        unmatched_owned_row_ids(&body),
        vec![ctx.issue_ids[1]],
        "the unmatched fraction is the only owned row left out: {body}"
    );

    let preview_token = body["preview_token"].as_str().expect("token").to_string();
    let approved = default_selected_row_ids(&body);
    assert_eq!(approved.len(), 2, "{body}");
    let (status, committed) = commit(&ctx, &preview_token, "a25-unmatched", approved.clone()).await;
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
        "the unmatched fraction stays actionable: {committed}"
    );

    // Approved ids and covers read back through the live card contract.
    let (status, cards_body) = cards(&ctx, ctx.issue_ids.clone()).await;
    assert_eq!(status, StatusCode::OK, "{cards_body}");
    let first = card_item(&cards_body, ctx.issue_ids[0]);
    assert_eq!(
        first["comicvine_issue_id"],
        json!(format!("{volume}-issue-1")),
        "{first}"
    );
    assert_eq!(
        first["cover_image_url"],
        json!(format!("https://comicvine.example/{volume}/1.jpg")),
        "{first}"
    );
    let second = card_item(&cards_body, ctx.issue_ids[2]);
    assert_eq!(
        second["comicvine_issue_id"],
        json!(format!("{volume}-issue-2")),
        "{second}"
    );
    assert!(
        second["cover_image_url"].is_null(),
        "missing artwork is reported, never invented: {second}"
    );
    let half = card_item(&cards_body, ctx.issue_ids[1]);
    assert!(
        half["comicvine_issue_id"].is_null(),
        "the unmapped fraction claims no provider identity: {half}"
    );

    // Order, reading state and the single receipt survive the partial commit.
    let (positions, statuses, receipts) = {
        let connection = ctx.state.pool.get().await.unwrap();
        let row = connection
            .query_one(
                "SELECT array_agg(position ORDER BY position),
                        array_agg(status ORDER BY position)
                 FROM issues WHERE thread_id = $1",
                &[&ctx.thread_id],
            )
            .await
            .unwrap();
        let positions: Vec<i32> = row.get(0);
        let statuses: Vec<String> = row.get(1);
        let receipts: i64 = connection
            .query_one("SELECT count(*) FROM catalog_commit_receipts", &[])
            .await
            .unwrap()
            .get(0);
        (positions, statuses, receipts)
    };
    assert_eq!(positions, vec![1, 2, 3], "issue order is untouched");
    assert!(
        statuses.iter().all(|status| status == "unread"),
        "reading state is untouched: {statuses:?}"
    );
    assert_eq!(receipts, 1, "one receipt for the partial commit");

    // #5434 A31: replaying the identical key and payload writes nothing new.
    let (status, replay) = commit(&ctx, &preview_token, "a25-unmatched", approved).await;
    assert_eq!(status, StatusCode::OK, "{replay}");
    assert_eq!(
        replay, committed,
        "identical replay returns the same receipt"
    );
    let receipts_after: i64 = {
        let connection = ctx.state.pool.get().await.unwrap();
        connection
            .query_one("SELECT count(*) FROM catalog_commit_receipts", &[])
            .await
            .unwrap()
            .get(0)
    };
    assert_eq!(receipts_after, 1, "replay creates no duplicate receipt");
    test_support::clear_test_volume_roster(volume);
}

/// #5434 A26-A29: normative 99-regular-issue-plus-#1/2 cardinality.
/// A thread with #1-#99 plus #1/2 against a roster with 99 unique matching
/// provider ids and no half issue previews 99 safe rows, leaves only the
/// half issue unmatched, commits every safe row, and persists 99 identities
/// with covers while the half issue claims none.
#[tokio::test]
async fn normative_ninety_nine_plus_half_commits_all_regular_issues() {
    // Build issue numbers: #1 through #99, plus #1/2 at position 100.
    let mut numbers: Vec<String> = (1..=99).map(|n| n.to_string()).collect();
    numbers.push("1/2".to_string());
    let numbers_ref: Vec<&str> = numbers.iter().map(|s| s.as_str()).collect();

    let ctx = setup("frac-normative", "X-Men", &numbers_ref).await;
    let volume = "4050-5434-xmen-normative";

    // Roster: 99 unique provider issues for #1-#99, all with covers.
    // No provider issue for #1/2.
    let mut roster = Vec::with_capacity(99);
    for i in 1..=99 {
        roster.push(roster_entry(volume, &i.to_string(), 700_000 + i, true));
    }

    test_support::install_test_volume_roster(volume, volume_fixture(volume, "X-Men", 99), roster);

    let (status, body) = preview(&ctx, volume).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["scope"]["status"], "available", "{body}");
    assert_eq!(body["counts"]["safe_exact_match"], json!(99), "{body}");
    assert_eq!(body["counts"]["unresolved"], json!(1), "{body}");

    // The half issue is the only unmatched owned row.
    let half_issue_id = ctx.issue_ids[99]; // #1/2 is at index 99 (0-based)
    assert_eq!(
        unmatched_owned_row_ids(&body),
        vec![half_issue_id],
        "only the fraction is left out of a 99-issue identity: {body}"
    );
    let half_row = owned_row(&body, half_issue_id);
    assert_eq!(half_row["classification"], "unresolved", "{half_row}");
    assert_eq!(half_row["default_selected"], json!(false), "{half_row}");
    assert_eq!(half_row["proposed_mapping"], json!(false), "{half_row}");

    // Can commit with the 99 safe rows (scope is available and there are safe rows).
    let preview_token = body["preview_token"].as_str().expect("token").to_string();
    let approved = default_selected_row_ids(&body);
    assert_eq!(approved.len(), 99, "{body}");

    let (status, committed) =
        commit(&ctx, &preview_token, "a26-a27-normative", approved.clone()).await;
    assert_eq!(status, StatusCode::OK, "{committed}");

    // 99 persisted mappings.
    let mut expected: Vec<i32> = ctx.issue_ids.iter().take(99).copied().collect();
    expected.sort_unstable();
    assert_eq!(confirmed_ids(&committed), expected, "{committed}");

    // The half issue stays actionable.
    let needs_review: Vec<i64> = committed["needs_review_issue_ids"]
        .as_array()
        .expect("needs review ids")
        .iter()
        .map(|value| value.as_i64().expect("issue id"))
        .collect();
    assert!(
        needs_review.contains(&(i64::from(half_issue_id))),
        "the unmatched fraction stays actionable: {committed}"
    );

    // All 99 approved issues have exact external IDs and covers read back.
    let (status, cards_body) = cards(&ctx, ctx.issue_ids[0..99].to_vec()).await;
    assert_eq!(status, StatusCode::OK, "{cards_body}");
    for (i, &issue_id) in ctx.issue_ids.iter().take(99).enumerate() {
        let item = card_item(&cards_body, issue_id);
        assert_eq!(
            item["comicvine_issue_id"],
            json!(format!("{volume}-issue-{}", i + 1)),
            "issue {}: {item}",
            i + 1
        );
        assert_eq!(
            item["cover_image_url"],
            json!(format!("https://comicvine.example/{volume}/{}.jpg", i + 1)),
            "issue {}: {item}",
            i + 1
        );
    }

    // The half issue claims no provider identity.
    let (status, half_cards) = cards(&ctx, vec![half_issue_id]).await;
    assert_eq!(status, StatusCode::OK, "{half_cards}");
    let half = card_item(&half_cards, half_issue_id);
    assert!(
        half["comicvine_issue_id"].is_null(),
        "the unmapped fraction claims no provider identity: {half}"
    );

    // The selected series identity is saved for the thread, and the partial
    // mapping never mutates reading progress or ratings.
    let (series_link, reading_sessions, rating_events) = {
        let connection = ctx.state.pool.get().await.unwrap();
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
        let reading_sessions: i64 = connection
            .query_one(
                "SELECT count(*) FROM reading_sessions WHERE thread_id = $1",
                &[&ctx.thread_id],
            )
            .await
            .unwrap()
            .get(0);
        let rating_events: i64 = connection
            .query_one(
                "SELECT count(*) FROM events
                 WHERE thread_id = $1 AND (rating IS NOT NULL OR session_id IS NOT NULL)",
                &[&ctx.thread_id],
            )
            .await
            .unwrap()
            .get(0);
        (series_link, reading_sessions, rating_events)
    };
    assert!(series_link, "the selected series identity is saved");
    assert_eq!(reading_sessions, 0, "no reading session is created");
    assert_eq!(rating_events, 0, "no rating or reading event is created");

    // Order, reading state and the single receipt survive the partial commit.
    let (positions, statuses, receipts) = {
        let connection = ctx.state.pool.get().await.unwrap();
        let row = connection
            .query_one(
                "SELECT array_agg(position ORDER BY position),
                        array_agg(status ORDER BY position)
                 FROM issues WHERE thread_id = $1",
                &[&ctx.thread_id],
            )
            .await
            .unwrap();
        let positions: Vec<i32> = row.get(0);
        let statuses: Vec<String> = row.get(1);
        let receipts: i64 = connection
            .query_one("SELECT count(*) FROM catalog_commit_receipts", &[])
            .await
            .unwrap()
            .get(0);
        (positions, statuses, receipts)
    };
    assert_eq!(positions.len(), 100, "all 100 issues present");
    assert_eq!(positions[0], 1, "issue order starts at 1");
    assert_eq!(positions[99], 100, "issue order ends at 100");
    assert!(
        statuses.iter().all(|status| status == "unread"),
        "reading state is untouched: {statuses:?}"
    );
    assert_eq!(receipts, 1, "one receipt for the partial commit");

    // #5434 A31: replaying the identical key and payload writes nothing new.
    let (status, replay) = commit(&ctx, &preview_token, "a26-a27-normative", approved).await;
    assert_eq!(status, StatusCode::OK, "{replay}");
    assert_eq!(
        replay, committed,
        "identical replay returns the same receipt"
    );
    let receipts_after: i64 = {
        let connection = ctx.state.pool.get().await.unwrap();
        connection
            .query_one("SELECT count(*) FROM catalog_commit_receipts", &[])
            .await
            .unwrap()
            .get(0)
    };
    assert_eq!(receipts_after, 1, "replay creates no duplicate receipt");

    // Verify 99 confirmed mappings in DB, none for the half issue.
    let confirmed_count: i64 = {
        let connection = ctx.state.pool.get().await.unwrap();
        connection
            .query_one(
                "SELECT count(*) FROM issue_external_identity_mappings
                 WHERE issue_id = ANY($1) AND status = 'confirmed'",
                &[&ctx.issue_ids],
            )
            .await
            .unwrap()
            .get(0)
    };
    assert_eq!(confirmed_count, 99, "exactly 99 confirmed mappings");

    let half_mappings: i64 = {
        let connection = ctx.state.pool.get().await.unwrap();
        connection
            .query_one(
                "SELECT count(*) FROM issue_external_identity_mappings
                 WHERE issue_id = $1 AND status = 'confirmed'",
                &[&half_issue_id],
            )
            .await
            .unwrap()
            .get(0)
    };
    assert_eq!(half_mappings, 0, "half issue has no confirmed mapping");

    test_support::clear_test_volume_roster(volume);
}

/// #5434 A46: a repeat adds rows without erasing earlier confirmed success.
#[tokio::test]
async fn repeating_partial_commits_never_erase_earlier_success() {
    let ctx = setup("frac-repeat", "Half Repeat", &["1", "1/2", "2"]).await;
    let volume = "4050-5434-half-repeat";
    test_support::install_test_volume_roster(
        volume,
        volume_fixture(volume, "Half Repeat", 2),
        vec![
            roster_entry(volume, "1", 606_001, true),
            roster_entry(volume, "2", 606_002, true),
        ],
    );

    let (status, body) = preview(&ctx, volume).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let preview_token = body["preview_token"].as_str().expect("token").to_string();
    let first_row = safe_row_for(&body, ctx.issue_ids[0]);

    let (status, first_commit) = commit(&ctx, &preview_token, "a46-first", vec![first_row]).await;
    assert_eq!(status, StatusCode::OK, "{first_commit}");
    assert_eq!(
        confirmed_ids(&first_commit),
        vec![ctx.issue_ids[0]],
        "{first_commit}"
    );

    // A repeat is a new reader operation: fresh preview, remaining row only.
    // The earlier success is not re-approved, not rewritten, not erased.
    let (status, body) = preview(&ctx, volume).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let preview_token = body["preview_token"].as_str().expect("token").to_string();
    let second_row = safe_row_for(&body, ctx.issue_ids[2]);
    let (status, second_commit) =
        commit(&ctx, &preview_token, "a46-second", vec![second_row]).await;
    assert_eq!(status, StatusCode::OK, "{second_commit}");
    assert_eq!(
        confirmed_ids(&second_commit),
        vec![ctx.issue_ids[2]],
        "{second_commit}"
    );
    let already: Vec<i64> = second_commit["already_confirmed_issue_ids"]
        .as_array()
        .expect("already confirmed ids")
        .iter()
        .map(|value| value.as_i64().expect("issue id"))
        .collect();
    assert!(
        already.contains(&(i64::from(ctx.issue_ids[0]))),
        "the first commit's success survives the repeat: {second_commit}"
    );

    let (external_id, mappings) = {
        let connection = ctx.state.pool.get().await.unwrap();
        let external_id: String = connection
            .query_one(
                "SELECT e.external_id
                 FROM issue_external_identity_mappings m
                 JOIN external_identities e ON e.id = m.external_identity_id
                 WHERE m.issue_id = $1 AND m.status = 'confirmed'",
                &[&ctx.issue_ids[0]],
            )
            .await
            .unwrap()
            .get(0);
        let mappings: i64 = connection
            .query_one(
                "SELECT count(*) FROM issue_external_identity_mappings
                 WHERE issue_id = $1 AND status = 'confirmed'",
                &[&ctx.issue_ids[0]],
            )
            .await
            .unwrap()
            .get(0);
        (external_id, mappings)
    };
    assert_eq!(
        external_id,
        format!("{volume}-issue-1"),
        "the earlier confirmed identity is unchanged"
    );
    assert_eq!(mappings, 1, "the repeat never duplicates the mapping");
    test_support::clear_test_volume_roster(volume);
}
