#![allow(clippy::unwrap_used, clippy::expect_used)]
//! DB-backed HTTP regression for fractional issue labels in series-mapping
//! plans (#6342).
//!
//! The Queue bootstrap plan used an integer-only rule, so a local `1/2`
//! normalized to an empty key while a provider `½` could never pair with it.
//! These tests drive the mounted router against the canonical disposable
//! PostgreSQL schema with a synthetic volume roster, and hard-fail without
//! `RUST_ROLL_TEST_DATABASE_URL`.

mod support;

use comicpile_roll_service::{test_support, AppState};
use serde_json::{json, Value};
use std::sync::Arc;
use support::{commit_preview, preview_full, register_user, unique_suffix};

const FRACTION_VOLUME: &str = "4050-6342-fraction-queue";
const FRACTION_VOLUME_NAME: &str = "Fraction Test";

/// A volume fixture carrying 100 issues: regular numbers 1..=99 plus `1/2`.
fn fraction_volume_fixture() -> Value {
    json!({
        "id": FRACTION_VOLUME,
        "name": FRACTION_VOLUME_NAME,
        "publisher": {"name": "Test Publisher"},
        "start_year": 2000,
        "count_of_issues": 100,
        "site_detail_url": format!("https://comicvine.gamespot.com/volume/{FRACTION_VOLUME}/"),
        "image": null,
    })
}

/// Roster with regular issues 1..=99, no half issue.
fn regular_only_roster(first_provider_id: i64) -> Vec<Value> {
    (1..=99)
        .map(|number| {
            json!({
                "issue_id": first_provider_id + i64::from(number) - 1,
                "issue_number": number.to_string(),
                "title": format!("Issue {number}"),
                "thread_id": null,
                "thread_title": null,
                "current_mapping_status": "unresolved",
                "provider": "comicvine",
                "external_id": format!("{FRACTION_VOLUME}-issue-{number}"),
                "classification": "unresolved",
                "_roster_only": true,
                "_provider_metadata": {
                    "name": format!("Issue {number}"),
                    "issue_number": number.to_string(),
                },
            })
        })
        .collect()
}

/// Roster with regular issues 1..=99 plus one provider half issue. The
/// provider spells it with the vulgar fraction `½`; the local issue is `1/2`.
fn regular_plus_single_half_roster(first_provider_id: i64) -> Vec<Value> {
    let mut roster = regular_only_roster(first_provider_id);
    roster.push(json!({
        "issue_id": first_provider_id + 99,
        "issue_number": "½",
        "title": "Issue ½",
        "thread_id": null,
        "thread_title": null,
        "current_mapping_status": "unresolved",
        "provider": "comicvine",
        "external_id": format!("{FRACTION_VOLUME}-issue-half"),
        "classification": "unresolved",
        "_roster_only": true,
        "_provider_metadata": {
            "name": "Issue ½",
            "issue_number": "½",
        },
    }));
    roster
}

/// Roster with regular issues 1..=99 plus two plausible half candidates: the
/// provider spells the same non-integer identity both as `1/2` and as `½`.
fn regular_plus_double_half_roster(first_provider_id: i64) -> Vec<Value> {
    let mut roster = regular_only_roster(first_provider_id);
    for (half_id, label) in [
        (first_provider_id + 99, "1/2"),
        (first_provider_id + 100, "½"),
    ] {
        roster.push(json!({
            "issue_id": half_id,
            "issue_number": label,
            "title": format!("Issue {label}"),
            "thread_id": null,
            "thread_title": null,
            "current_mapping_status": "unresolved",
            "provider": "comicvine",
            "external_id": format!("{FRACTION_VOLUME}-issue-half-{half_id}"),
            "classification": "unresolved",
            "_roster_only": true,
            "_provider_metadata": {
                "name": format!("Issue {label}"),
                "issue_number": label,
            },
        }));
    }
    roster
}

/// Seed a thread with 100 issues: numbers 1..=99 plus `1/2`.
async fn seed_fraction_thread(state: &Arc<AppState>, user_id: i32) -> i32 {
    let connection = state.pool.get().await.unwrap();
    let thread_id: i32 = connection
        .query_one(
            "INSERT INTO threads (user_id, title, issues_remaining, queue_position,
                                  status, manual_creator_credits, is_test, is_blocked,
                                  queue_position_is_manual, created_at)
             VALUES ($1, $2, 0, 1, 'active', '[]'::json, false, false, false, NOW())
             RETURNING id",
            &[&user_id, &"Fraction Test (2000)"],
        )
        .await
        .unwrap()
        .get(0);
    for number in 1..=99_i32 {
        connection
            .execute(
                "INSERT INTO issues (thread_id, issue_number, position, status, created_at)
                 VALUES ($1, $2, $3, 'unread', NOW())",
                &[&thread_id, &number.to_string(), &number],
            )
            .await
            .unwrap();
    }
    connection
        .execute(
            "INSERT INTO issues (thread_id, issue_number, position, status, created_at)
             VALUES ($1, $2, $3, 'unread', NOW())",
            &[&thread_id, &"1/2", &100],
        )
        .await
        .unwrap();
    thread_id
}

async fn fraction_issue_ids(state: &Arc<AppState>, thread_id: i32) -> Vec<i32> {
    state
        .pool
        .get()
        .await
        .unwrap()
        .query(
            "SELECT id FROM issues WHERE thread_id = $1 ORDER BY position, id",
            &[&thread_id],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| row.get::<_, i32>(0))
        .collect()
}

/// #6342: issues 1..=99 plus `1/2`; roster has unique regular matches and no
/// half issue. Reports 99 safe exact rows plus the unselected half row, and
/// the approved regular rows commit successfully.
#[tokio::test]
async fn queue_bootstrap_regular_issues_plus_half_without_provider_half() {
    let state = test_support::test_state(2)
        .await
        .expect("disposable PostgreSQL required");
    let _guard = test_support::reset_for_test(&state).await;
    let username = format!("frac-map-{}-{}", std::process::id(), unique_suffix());
    let (token, csrf, user_id) = register_user(&state, &username).await;
    let thread_id = seed_fraction_thread(&state, user_id).await;
    let issue_ids = fraction_issue_ids(&state, thread_id).await;
    let origin_issue_id = issue_ids[0];
    test_support::install_test_volume_roster(
        FRACTION_VOLUME,
        fraction_volume_fixture(),
        regular_only_roster(900_000),
    );

    let body = preview_full(&state, &token, &csrf, FRACTION_VOLUME, origin_issue_id).await;

    assert_eq!(body["scope"]["status"], "available", "{body}");
    assert_eq!(body["counts"]["safe_exact_match"], json!(99), "{body}");
    assert_eq!(body["counts"]["unresolved"], json!(1), "{body}");
    let rows = body["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 100, "{body}");

    // The half row is unresolved and not default_selected.
    let half_row = rows
        .iter()
        .find(|row| row["issue_number"] == "1/2")
        .expect("half row present");
    assert_eq!(half_row["classification"], "unresolved", "{body}");
    assert!(
        !half_row["default_selected"].as_bool().unwrap_or(false),
        "{body}"
    );

    // Approve the 99 safe exact rows (all except the half row).
    let approved: Vec<String> = rows
        .iter()
        .filter(|row| row["default_selected"].as_bool().unwrap_or(false))
        .map(|row| row["row_id"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(approved.len(), 99, "{body}");

    commit_preview(
        &state,
        &token,
        &csrf,
        body["preview_token"].as_str().unwrap(),
        "frac-regular-plus-half-commit",
        approved.clone(),
    )
    .await;

    let connection = state.pool.get().await.unwrap();
    let confirmed: i64 = connection
        .query_one(
            "SELECT count(*) FROM issue_external_identity_mappings m
             JOIN issues i ON i.id = m.issue_id
             WHERE i.thread_id = $1 AND m.status = 'confirmed'",
            &[&thread_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(confirmed, 99, "99 regular rows committed");

    // The half issue must not be confirmed.
    let half_confirmed: bool = connection
        .query_one(
            "SELECT EXISTS (
                SELECT 1 FROM issue_external_identity_mappings m
                JOIN issues i ON i.id = m.issue_id
                WHERE i.thread_id = $1 AND i.issue_number = '1/2'
                  AND m.status = 'confirmed'
             )",
            &[&thread_id],
        )
        .await
        .unwrap()
        .get(0);
    assert!(!half_confirmed, "half row must not be auto-confirmed");

    test_support::clear_test_volume_roster(FRACTION_VOLUME);
}

/// #6342: with a unique provider `½` issue, the local `1/2` row is proposed as
/// a safe exact match and commits alongside the regular rows.
#[tokio::test]
async fn queue_bootstrap_unique_provider_half_proposes_and_commits() {
    let state = test_support::test_state(2)
        .await
        .expect("disposable PostgreSQL required");
    let _guard = test_support::reset_for_test(&state).await;
    let username = format!("frac-half-{}-{}", std::process::id(), unique_suffix());
    let (token, csrf, user_id) = register_user(&state, &username).await;
    let thread_id = seed_fraction_thread(&state, user_id).await;
    let issue_ids = fraction_issue_ids(&state, thread_id).await;
    let origin_issue_id = issue_ids[0];
    test_support::install_test_volume_roster(
        FRACTION_VOLUME,
        fraction_volume_fixture(),
        regular_plus_single_half_roster(901_000),
    );

    let body = preview_full(&state, &token, &csrf, FRACTION_VOLUME, origin_issue_id).await;

    assert_eq!(body["scope"]["status"], "available", "{body}");
    assert_eq!(body["counts"]["safe_exact_match"], json!(100), "{body}");
    let rows = body["rows"].as_array().unwrap();

    // The half row is proposed and default_selected.
    let half_row = rows
        .iter()
        .find(|row| row["issue_number"] == "1/2")
        .expect("half row present");
    assert_eq!(half_row["classification"], "safe_exact_match", "{body}");
    assert!(
        half_row["default_selected"].as_bool().unwrap_or(false),
        "{body}"
    );
    assert!(
        half_row["proposed_mapping"].as_bool().unwrap_or(false),
        "{body}"
    );

    // Approve all 100 rows.
    let approved: Vec<String> = rows
        .iter()
        .map(|row| row["row_id"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(approved.len(), 100, "{body}");

    commit_preview(
        &state,
        &token,
        &csrf,
        body["preview_token"].as_str().unwrap(),
        "frac-unique-half-commit",
        approved.clone(),
    )
    .await;

    let connection = state.pool.get().await.unwrap();
    let confirmed: i64 = connection
        .query_one(
            "SELECT count(*) FROM issue_external_identity_mappings m
             JOIN issues i ON i.id = m.issue_id
             WHERE i.thread_id = $1 AND m.status = 'confirmed'",
            &[&thread_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(confirmed, 100, "all 100 rows committed including half");

    test_support::clear_test_volume_roster(FRACTION_VOLUME);
}

/// #6342: with two plausible half candidates (`1/2` and `½`), the local half
/// row stays unselected and reviewable while the regular rows remain
/// selectable and committable.
#[tokio::test]
async fn queue_bootstrap_two_half_candidates_stays_reviewable() {
    let state = test_support::test_state(2)
        .await
        .expect("disposable PostgreSQL required");
    let _guard = test_support::reset_for_test(&state).await;
    let username = format!("frac-dbl-{}-{}", std::process::id(), unique_suffix());
    let (token, csrf, user_id) = register_user(&state, &username).await;
    let thread_id = seed_fraction_thread(&state, user_id).await;
    let issue_ids = fraction_issue_ids(&state, thread_id).await;
    let origin_issue_id = issue_ids[0];
    test_support::install_test_volume_roster(
        FRACTION_VOLUME,
        fraction_volume_fixture(),
        regular_plus_double_half_roster(902_000),
    );

    let body = preview_full(&state, &token, &csrf, FRACTION_VOLUME, origin_issue_id).await;

    assert_eq!(body["scope"]["status"], "available", "{body}");
    assert_eq!(body["counts"]["safe_exact_match"], json!(99), "{body}");
    assert_eq!(body["counts"]["needs_review_ambiguous"], json!(1), "{body}");
    let rows = body["rows"].as_array().unwrap();

    // The half row is ambiguous and not default_selected.
    let half_row = rows
        .iter()
        .find(|row| row["issue_number"] == "1/2")
        .expect("half row present");
    assert_eq!(
        half_row["classification"], "needs_review_ambiguous",
        "{body}"
    );
    assert!(
        !half_row["default_selected"].as_bool().unwrap_or(false),
        "{body}"
    );

    // Approve only the 99 safe exact rows.
    let approved: Vec<String> = rows
        .iter()
        .filter(|row| row["default_selected"].as_bool().unwrap_or(false))
        .map(|row| row["row_id"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(approved.len(), 99, "{body}");

    commit_preview(
        &state,
        &token,
        &csrf,
        body["preview_token"].as_str().unwrap(),
        "frac-double-half-commit",
        approved.clone(),
    )
    .await;

    let connection = state.pool.get().await.unwrap();
    let confirmed: i64 = connection
        .query_one(
            "SELECT count(*) FROM issue_external_identity_mappings m
             JOIN issues i ON i.id = m.issue_id
             WHERE i.thread_id = $1 AND m.status = 'confirmed'",
            &[&thread_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(confirmed, 99, "99 regular rows committed");

    // The half issue must not be confirmed.
    let half_confirmed: bool = connection
        .query_one(
            "SELECT EXISTS (
                SELECT 1 FROM issue_external_identity_mappings m
                JOIN issues i ON i.id = m.issue_id
                WHERE i.thread_id = $1 AND i.issue_number = '1/2'
                  AND m.status = 'confirmed'
             )",
            &[&thread_id],
        )
        .await
        .unwrap()
        .get(0);
    assert!(
        !half_confirmed,
        "ambiguous half row must not be auto-confirmed"
    );

    test_support::clear_test_volume_roster(FRACTION_VOLUME);
}
