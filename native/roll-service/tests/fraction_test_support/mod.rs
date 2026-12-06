//! Shared test support for fractional issue label tests (#6342).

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
pub fn fraction_volume_fixture() -> Value {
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
pub fn regular_only_roster(first_provider_id: i64) -> Vec<Value> {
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
pub fn regular_plus_single_half_roster(first_provider_id: i64) -> Vec<Value> {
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
pub fn regular_plus_double_half_roster(first_provider_id: i64) -> Vec<Value> {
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
pub async fn seed_fraction_thread(state: &Arc<AppState>, user_id: i32) -> i32 {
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
pub async fn fraction_issue_ids(state: &Arc<AppState>, thread_id: i32) -> Vec<i32> {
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

/// Posts a Queue bootstrap preview through the mounted router.
pub async fn preview_full(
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
pub async fn commit_preview(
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

/// Register through the mounted route.
pub async fn register_user(state: &Arc<AppState>, username: &str) -> (String, String, i32) {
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
