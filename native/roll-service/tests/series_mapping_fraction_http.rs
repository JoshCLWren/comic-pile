#![allow(clippy::unwrap_used, clippy::expect_used)]
//! DB-backed HTTP regression for fractional issue labels in series-mapping plans (#6342).
//!
//! Series-mapping plans now normalize owned issue numbers with a shared label
//! normalizer that treats `1/2` and `½` as the same non-integer identity, keeps
//! `1`, `1.MU`, `Annual 1` and `1/2` as four distinct identities, and returns
//! an empty key only for genuinely unidentifiable labels.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{router, test_support, AppState};
use serde_json::{json, Value};
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};
use tower::ServiceExt;

static NEXT_TEST_CLIENT: AtomicUsize = AtomicUsize::new(1);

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

/// Roster with regular issues 1..=99 plus one `1/2` issue.
fn regular_plus_single_half_roster(first_provider_id: i64) -> Vec<Value> {
    let mut roster = regular_only_roster(first_provider_id);
    roster.push(json!({
        "issue_id": first_provider_id + 99,
        "issue_number": "1/2",
        "title": "Issue 1/2",
        "thread_id": null,
        "thread_title": null,
        "current_mapping_status": "unresolved",
        "provider": "comicvine",
        "external_id": format!("{FRACTION_VOLUME}-issue-half"),
        "classification": "unresolved",
        "_roster_only": true,
        "_provider_metadata": {
            "name": "Issue 1/2",
            "issue_number": "1/2",
        },
    }));
    roster
}

/// Roster with regular issues 1..=99 plus two distinct `1/2` candidates.
fn regular_plus_double_half_roster(first_provider_id: i64) -> Vec<Value> {
    let mut roster = regular_only_roster(first_provider_id);
    for half_id in [first_provider_id + 99, first_provider_id + 100] {
        roster.push(json!({
            "issue_id": half_id,
            "issue_number": "1/2",
            "title": "Issue 1/2",
            "thread_id": null,
            "thread_title": null,
            "current_mapping_status": "unresolved",
            "provider": "comicvine",
            "external_id": format!("{FRACTION_VOLUME}-issue-half-{}", half_id),
            "classification": "unresolved",
            "_roster_only": true,
            "_provider_metadata": {
                "name": "Issue 1/2",
                "issue_number": "1/2",
            },
        }));
    }
    roster
}

/// Seed a thread with 100 issues: regular 1..=99 plus `1/2`.
async fn seed_fraction_thread(state: &Arc<AppState>, user_id: i32) -> i32 {
    let connection = state.pool.get().await.unwrap();
    let thread_id = 900_000 + NEXT_TEST_CLIENT.fetch_add(1, Ordering::Relaxed) as i32;
    connection
        .execute(
            "INSERT INTO threads
                (id, user_id, title, issues_remaining, queue_position, status,
                 total_issues, created_at, is_blocked, is_test, manual_creator_credits,
                 queue_position_is_manual)
             VALUES ($1, $2, $3, 0, 1, 'active', 100, now(), false, false, '[]', false)",
            &[&thread_id, &user_id, &FRACTION_VOLUME_NAME.to_string()],
        )
        .await
        .unwrap();
    for n in 1..=99 {
        connection
            .execute(
                "INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
                 VALUES ($1, $2, $3, 'unread', now(), $4)",
                &[&(thread_id * 1000 + n), &thread_id, &n.to_string(), &n],
            )
            .await
            .unwrap();
    }
    // Add the `1/2` issue as position 100.
    connection
        .execute(
            "INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
             VALUES ($1, $2, '1/2', 'unread', now(), 100)",
            &[&(thread_id * 1000 + 100), &thread_id],
        )
        .await
        .unwrap();
    thread_id
}

/// Collect the owned issue IDs for a fraction thread.
async fn fraction_issue_ids(state: &Arc<AppState>, thread_id: i32) -> Vec<i32> {
    let connection = state.pool.get().await.unwrap();
    connection
        .query(
            "SELECT id FROM issues WHERE thread_id = $1 ORDER BY position",
            &[&thread_id],
        )
        .await
        .unwrap()
        .into_iter()
        .map(|row| row.get(0))
        .collect()
}

/// Posts a Queue bootstrap preview through the mounted router, mirroring
/// `useQueueSeriesMapping`.
async fn preview_full(
    state: &Arc<AppState>,
    token: &str,
    csrf: &str,
    external_id: &str,
    origin_issue_id: i32,
) -> Value {
    let response = router(state.clone())
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v2/seriesMappings:preview")
                .header(header::AUTHORIZATION, format!("Bearer {}", token))
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-csrf-token", csrf)
                .header(header::COOKIE, format!("csrf_token={}", csrf))
                .body(Body::from(
                    json!({
                        "origin_issue_id": origin_issue_id,
                        "provider": "comicvine",
                        "provider_series_external_id": external_id,
                        "scope_mode": "queue_thread_bootstrap",
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    assert_eq!(status, StatusCode::OK, "{body}");
    body
}

/// Commits a preview through the mounted commit handler.
async fn commit_preview(
    state: &Arc<AppState>,
    token: &str,
    csrf: &str,
    preview_token: &str,
    idempotency_key: &str,
    approved_row_ids: Vec<String>,
) {
    let response = router(state.clone())
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v2/series-mapping-commits")
                .header(header::AUTHORIZATION, format!("Bearer {}", token))
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-csrf-token", csrf)
                .header(header::COOKIE, format!("csrf_token={}", csrf))
                .body(Body::from(
                    json!({
                        "preview_token": preview_token,
                        "idempotency_key": idempotency_key,
                        "approved_row_ids": approved_row_ids,
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    assert_eq!(status, StatusCode::OK, "commit must succeed: {body}");
    assert_eq!(body["series_mapping"]["status"], "confirmed", "{body}");
}

/// Register through the mounted route so the reader, token and CSRF cookie are
/// the real ones the preview handler validates.
async fn register_user(state: &Arc<AppState>, username: &str) -> (String, String, i32) {
    let response = router(state.clone())
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v2/auth/register")
                .header(
                    "x-forwarded-for",
                    format!(
                        "2001:db8::{:x}",
                        NEXT_TEST_CLIENT.fetch_add(1, Ordering::Relaxed)
                    ),
                )
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "username": username,
                        "email": format!("{username}@example.com"),
                        "password": "correct-horse-battery"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let csrf = response
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .find_map(|v| v.to_str().ok())
        .and_then(|cookie| cookie.split_once("csrf_token="))
        .map(|(_, rest)| rest.split(';').next().unwrap().to_string())
        .expect("csrf_token cookie");
    let bytes = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(status, StatusCode::OK, "register: {body}");
    let token = body["access_token"].as_str().unwrap().to_string();
    let user_id = body["user"]["id"].as_i64().unwrap() as i32;
    (token, csrf, user_id)
}

/// #6342: preview for a thread with regular issues 1..=99 plus `1/2`, against
/// a roster with unique matching regular issues and no half issue, reports
/// 99 safe exact rows plus the unselected half row; the approved regular rows
/// commit successfully.
#[tokio::test]
async fn queue_bootstrap_regular_issues_plus_half_without_provider_half() {
    let state = test_support::test_state(2)
        .await
        .expect("disposable PostgreSQL required");
    let _guard = test_support::reset_for_test(&state).await;
    let username = format!("frac-reg-{}-{}", std::process::id(), unique_suffix());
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

/// #6342: with a unique provider `1/2` issue, the half row is proposed as a
/// safe exact match and commits alongside the regular rows.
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

/// #6342: with two plausible `1/2` candidates, the half row stays unselected
/// and reviewable while the regular rows remain selectable and committable.
#[tokio::test]
async fn queue_bootstrap_two_half_candidates_stays_reviewable() {
    let state = test_support::test_state(2)
        .await
        .expect("disposable PostgreSQL required");
    let _guard = test_support::reset_for_test(&state).await;
    let username = format!("frac-dbl-{}-{}", std::process::id(), unique_suffix());
    let (token, csrf, user_id) = register_user(&state, &username).await;
    let thread_id = seed_fraction_thread(&state, user_id).await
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