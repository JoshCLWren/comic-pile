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

/// The reported production title: the series was created by adopting it from a
/// CBL list, so ComicPile named it, not the reader.
const ADOPTION_TITLE: &str = "CBL: Cosmic Odyssey (1988)";
/// The real ComicVine volume name for that series.
const VOLUME_NAME: &str = "Cosmic Odyssey";
/// A second adoption of the same series keeps the year and adds a run marker.
const ADOPTION_RUN_TITLE: &str = "CBL: Cosmic Odyssey (1988) (run 2)";
const ISSUE_COUNT: i32 = 4;

struct Ctx {
    state: Arc<AppState>,
    token: String,
    csrf: String,
    user_id: i32,
    _guard: tokio::sync::MutexGuard<'static, ()>,
}

fn unique_suffix() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos()
}

async fn setup(thread_title: &str) -> Ctx {
    let state = test_support::test_state(1)
        .await
        .expect("disposable PostgreSQL required");
    let guard = test_support::reset_for_test(&state).await;
    let username = format!("adoption-map-{}-{}", std::process::id(), unique_suffix());
    let (token, csrf, user_id) = register_user(&state, &username).await;
    seed_adoption_series(&state, user_id, thread_title).await;
    Ctx {
        state,
        token,
        csrf,
        user_id,
        _guard: guard,
    }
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
        .filter_map(|cookie| cookie.to_str().ok())
        .find_map(|cookie| cookie.strip_prefix("csrf_token="))
        .and_then(|cookie| cookie.split(';').next())
        .unwrap_or_else(|| panic!("csrf cookie missing (status {status})"))
        .to_owned();
    let bytes = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let token = body["access_token"].as_str().unwrap().to_owned();
    let user_id: i32 = state
        .pool
        .get()
        .await
        .unwrap()
        .query_one("SELECT id FROM users WHERE username = $1", &[&username])
        .await
        .unwrap()
        .get(0);
    (token, csrf, user_id)
}

/// An owned thread carrying one unread issue per roster entry, exactly as a
/// restored CBL adoption leaves the queue.
async fn seed_adoption_series(state: &Arc<AppState>, user_id: i32, title: &str) -> i32 {
    let connection = state.pool.get().await.unwrap();
    let thread_id: i32 = connection
        .query_one(
            "INSERT INTO threads (user_id, title, issues_remaining, queue_position,
                                  status, manual_creator_credits, is_test, is_blocked,
                                  queue_position_is_manual, created_at)
             VALUES ($1, $2, 0, 1, 'active', '[]'::json, false, false, false, NOW())
             RETURNING id",
            &[&user_id, &title],
        )
        .await
        .unwrap()
        .get(0);
    for number in 1..=ISSUE_COUNT {
        connection
            .execute(
                "INSERT INTO issues (thread_id, issue_number, position, status, created_at)
                 VALUES ($1, $2, $3, 'unread', NOW())",
                &[&thread_id, &number.to_string(), &number],
            )
            .await
            .unwrap();
    }
    thread_id
}

/// The provider volume and its issue roster, the shape `catalog_volume_roster`
/// returns to the plan builder.
fn volume_fixture(external_id: &str, name: &str) -> Value {
    json!({
        "id": external_id,
        "name": name,
        "publisher": {"name": "DC Comics"},
        "start_year": 1988,
        "count_of_issues": ISSUE_COUNT,
        "site_detail_url": format!("https://comicvine.gamespot.com/volume/{external_id}/"),
        "image": null,
    })
}

fn roster_fixture(external_id: &str, first_provider_id: i64) -> Vec<Value> {
    (1..=ISSUE_COUNT)
        .map(|number| {
            json!({
                "issue_id": first_provider_id + i64::from(number) - 1,
                "issue_number": number.to_string(),
                "title": format!("Issue {number}"),
                "thread_id": null,
                "thread_title": null,
                "current_mapping_status": "unresolved",
                "provider": "comicvine",
                "external_id": format!("{external_id}-issue-{number}"),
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

/// POST the Queue bootstrap preview exactly as `useQueueSeriesMapping` does.
async fn preview(ctx: &Ctx, external_id: &str, origin_issue_id: i32) -> Value {
    let response = router(ctx.state.clone())
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v2/seriesMappings:preview")
                .header(header::AUTHORIZATION, format!("Bearer {}", ctx.token))
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-csrf-token", &ctx.csrf)
                .header(header::COOKIE, format!("csrf_token={}", ctx.csrf))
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

async fn first_issue_id(state: &Arc<AppState>, thread_id: i32) -> i32 {
    state
        .pool
        .get()
        .await
        .unwrap()
        .query_one(
            "SELECT id FROM issues WHERE thread_id = $1 ORDER BY position LIMIT 1",
            &[&thread_id],
        )
        .await
        .unwrap()
        .get(0)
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

/// A repeated adoption of the same series carries the extra " (run N)" marker.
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

/// The identity gate itself must survive: tolerating the adoption prefix must
/// not make any volume acceptable for the series.
#[tokio::test]
async fn unrelated_volume_is_still_refused_for_an_adoption_titled_series() {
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

    assert_eq!(body["scope"]["status"], "unavailable", "{body}");
    assert_eq!(
        body["scope"]["basis"], "queue_thread_bootstrap_volume_identity_mismatch",
        "{body}"
    );
    assert!(body["preview_token"].is_null(), "{body}");
    assert_eq!(body["rows"], json!([]), "{body}");
    assert_eq!(body["counts"]["safe_exact_match"], json!(0), "{body}");
    test_support::clear_test_volume_roster(volume);
}

async fn adoption_thread_id(ctx: &Ctx) -> i32 {
    ctx.state
        .pool
        .get()
        .await
        .unwrap()
        .query_one("SELECT id FROM threads WHERE user_id = $1", &[&ctx.user_id])
        .await
        .unwrap()
        .get(0)
}

/// A preview is read-only: approving a scope never happens here, and nothing
/// may be written on the reader's behalf.
async fn assert_no_mapping_writes(ctx: &Ctx) {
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

// Move the new #6342 fraction/bootstrap tests (added block starting at line 364) into a separate test file so each file stays at or under 500 lines.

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
            "external_id": format!("{FRACTION_VOLUME}-issue-half-{half_id}"),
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
