//! Shared HTTP helpers for series mapping adoption tests.
//! Moved from series_mapping_adoption_http.rs to keep files under the 500-line ratchet limit.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{router, test_support, AppState};
use serde_json::{json, Value};
use std::sync::Arc;
use tower::ServiceExt;

/// Registered reader, csrf token and user_id for a test.
pub struct Ctx {
    pub state: Arc<AppState>,
    pub token: String,
    pub csrf: String,
    pub user_id: i32,
    _guard: tokio::sync::MutexGuard<'static, ()>,
}

/// Create an authenticated test reader and seed an adoption-thread.
pub async fn setup(thread_title: &str) -> Ctx {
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
                        NEXT_TEST_CLIENT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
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
    assert_eq!(status, StatusCode::OK, "{body}");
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

/// Seed a thread carrying one unread issue per roster entry, exactly as a
/// restored CBL adoption leaves the queue.
async fn seed_adoption_series(state: &Arc<AppState>, user_id: i32, thread_title: &str) -> i32 {
    let connection = state.pool.get().await.unwrap();
    let thread_id: i32 = connection
        .query_one(
            "INSERT INTO threads (user_id, title, issues_remaining, queue_position,
                                  status, manual_creator_credits, is_test, is_blocked,
                                  queue_position_is_manual, created_at)
             VALUES ($1, $2, 0, 1, 'active', '[]'::json, false, false, false, NOW())
             RETURNING id",
            &[&user_id, &thread_title],
        )
        .await
        .unwrap()
        .get(0);
    for number in 1..=4 {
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

/// The reported production title: the series was created by adopting it from a
/// CBL list, so ComicPile named it, not the reader.
pub const ADOPTION_TITLE: &str = "CBL: Cosmic Odyssey (1988)";
/// The real ComicVine volume name for that series.
pub const VOLUME_NAME: &str = "Cosmic Odyssey";
/// A second adoption of the same series keeps the year and adds a run marker.
pub const ADOPTION_RUN_TITLE: &str = "CBL: Cosmic Odyssey (1988) (run 2)";
/// Issue count constant.
pub const ISSUE_COUNT: i32 = 4;

/// POST the Queue bootstrap preview exactly as `useQueueSeriesMapping` does.
pub async fn preview(ctx: &Ctx, external_id: &str, origin_issue_id: i32) -> Value {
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

/// A repeated adoption of the same series keeps the extra " (run N)" marker.
pub const fn adoption_run_title() -> &'static str {
    ADOPTION_RUN_TITLE
}

/// First issue ID from the test's thread.
pub fn first_issue_id(state: &Arc<AppState>, thread_id: i32) -> i32 {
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

/// Thread ID from the test's thread.
pub fn adoption_thread_id(ctx: &Ctx) -> i32 {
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

/// POST the commit endpoint.
pub async fn commit(ctx: &Ctx, token: &str, key: &str, ids: Vec<String>) -> (StatusCode, Value) {
    let response = router(ctx.state.clone())
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v2/series-mapping-commits")
                .header(header::AUTHORIZATION, format!("Bearer {}", ctx.token))
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-csrf-token", &ctx.csrf)
                .header(header::COOKIE, format!("csrf_token={}", ctx.csrf))
                .body(Body::from(
                    json!({
                        "preview_token": token,
                        "idempotency_key": key,
                        "approved_row_ids": ids,
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

/// Clear test volume roster.
pub fn clear_test_volume_roster(volume: &str) {
    // Delegated to test_support; implementations vary by test file.
    test_support::clear_test_volume_roster(volume)
}

/// Roster entries with distinct ids and covers for persistence asserts.
pub fn roster_fixture(external_id: &str, first_provider_id: i64) -> Vec<Value> {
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

/// The provider volume and its issue roster, the shape `catalog_volume_roster`
/// returns to the plan builder.
pub fn volume_fixture(external_id: &str, name: &str, issue_count: i32) -> Value {
    json!({
        "id": external_id,
        "name": name,
        "publisher": {"name": "DC Comics"},
        "start_year": 1988,
        "count_of_issues": issue_count,
        "site_detail_url": format!("https://comicvine.gamespot.com/volume/{external_id}/"),
        "image": null,
    })
}
