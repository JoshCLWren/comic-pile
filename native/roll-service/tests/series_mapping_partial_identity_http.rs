#![allow(clippy::unwrap_used, clippy::expect_used)]
//! DB-backed HTTP regression coverage for #5434 partial series mapping:
//! fractional identities, title punctuation and explicit volume selection.
//!
//! Every test drives the mounted router against the canonical disposable
//! PostgreSQL schema with a synthetic volume roster and hard-fails without
//! `RUST_ROLL_TEST_DATABASE_URL`. The assertions mirror the issue's
//! acceptance contract: a fractional issue never collapses into a regular
//! one, a punctuation-only title difference never forces a rename, an
//! ambiguous fraction is never silently selected, and a partial commit
//! persists the exact provider ids and covers it approved.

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

const PREVIEW_URI: &str = "/api/v2/seriesMappings:preview";
const COMMIT_URI: &str = "/api/v2/series-mapping-commits";

struct Ctx {
    state: Arc<AppState>,
    token: String,
    csrf: String,
    thread_id: i32,
    issue_ids: Vec<i32>,
    _guard: tokio::sync::MutexGuard<'static, ()>,
}

fn unique_suffix() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos()
}

/// Register through the mounted route so the reader, token and CSRF cookie
/// are the real ones the handlers validate.
async fn register_user(state: &Arc<AppState>, username: &str) -> (String, String) {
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
    (token, csrf)
}

/// Seed an owned thread whose issues carry reader-chosen labels instead of a
/// plain 1..=count run, returning the thread id and issue ids in position
/// order (#5434 fractional fixtures).
async fn seed_thread(
    state: &Arc<AppState>,
    user_id: i32,
    title: &str,
    numbers: &[&str],
) -> (i32, Vec<i32>) {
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
    let mut issue_ids = Vec::with_capacity(numbers.len());
    for (index, number) in numbers.iter().enumerate() {
        let label = (*number).to_string();
        let position = index as i32 + 1;
        let issue_id: i32 = connection
            .query_one(
                "INSERT INTO issues (thread_id, issue_number, position, status, created_at)
                 VALUES ($1, $2, $3, 'unread', NOW()) RETURNING id",
                &[&thread_id, &label, &position],
            )
            .await
            .unwrap()
            .get(0);
        issue_ids.push(issue_id);
    }
    (thread_id, issue_ids)
}

async fn setup(label: &str, thread_title: &str, numbers: &[&str]) -> Ctx {
    let state = test_support::test_state(1)
        .await
        .expect("disposable PostgreSQL required");
    let guard = test_support::reset_for_test(&state).await;
    let username = format!("{label}-{}-{}", std::process::id(), unique_suffix());
    let (token, csrf) = register_user(&state, &username).await;
    let user_id: i32 = state
        .pool
        .get()
        .await
        .unwrap()
        .query_one("SELECT id FROM users WHERE username = $1", &[&username])
        .await
        .unwrap()
        .get(0);
    let (thread_id, issue_ids) = seed_thread(&state, user_id, thread_title, numbers).await;
    Ctx {
        state,
        token,
        csrf,
        thread_id,
        issue_ids,
        _guard: guard,
    }
}

fn volume_fixture(external_id: &str, name: &str, issue_count: i32) -> Value {
    json!({
        "id": external_id,
        "name": name,
        "publisher": {"name": "DC Comics"},
        "start_year": 1980,
        "count_of_issues": issue_count,
        "site_detail_url": format!("https://comicvine.gamespot.com/volume/{external_id}/"),
        "image": null,
    })
}

/// Provider roster entries with distinct provider ids, external ids and
/// covers so tests can assert the exact persisted identity and artwork.
fn roster_fixture(external_id: &str, entries: &[(&str, i64)]) -> Vec<Value> {
    entries
        .iter()
        .map(|(number, provider_id)| {
            json!({
                "issue_id": provider_id,
                "issue_number": number,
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
                    "issue_number": number,
                    "image": {"medium_url": format!("https://comicvine.example/{external_id}/{number}.jpg")},
                },
            })
        })
        .collect()
}

async fn post_json(
    state: &Arc<AppState>,
    token: &str,
    csrf: &str,
    uri: &str,
    body: Value,
) -> (StatusCode, Value) {
    let response = router(state.clone())
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(uri)
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-csrf-token", csrf)
                .header(header::COOKIE, format!("csrf_token={csrf}"))
                .body(Body::from(body.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 4 * 1024 * 1024)
        .await
        .unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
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

fn default_selected_row_ids(body: &Value) -> Vec<String> {
    body["rows"]
        .as_array()
        .expect("preview rows")
        .iter()
        .filter(|row| row["default_selected"] == json!(true))
        .map(|row| row["row_id"].as_str().expect("row id").to_owned())
        .collect()
}

fn confirmed_ids(body: &Value) -> Vec<i32> {
    let mut ids: Vec<i32> = body["confirmed_issue_ids"]
        .as_array()
        .expect("confirmed ids")
        .iter()
        .map(|value| value.as_i64().expect("issue id") as i32)
        .collect();
    ids.sort_unstable();
    ids
}

fn owned_row<'a>(body: &'a Value, issue_id: i32) -> &'a Value {
    body["rows"]
        .as_array()
        .expect("preview rows")
        .iter()
        .find(|row| row["issue_id"] == json!(issue_id))
        .unwrap_or_else(|| panic!("row for issue {issue_id}: {body}"))
}

/// #5434 A39/C: an em-dash local title versus a colon provider title must
/// not block an explicitly selected volume, and a successful commit persists
/// the series identity without ever rewriting the reader's thread title.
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

/// #5434 A34 (forward notation): local #1/2 maps to the unique provider #½
/// with its exact provider id and cover persisted through the real route.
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

/// #5434 A35: two provider candidates for the fraction are never silently
/// selected; the regular siblings stay selectable, committable and the
/// fractional row stays individually actionable.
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
