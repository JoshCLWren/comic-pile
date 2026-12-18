//! Shared fixture/helpers for release-sync graph guard HTTP tests (#7354).

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{config::Config, router, test_support, AppState};
use serde_json::{json, Value};
use std::sync::Arc;
use tower::ServiceExt;

const SYNC_THREAD: i32 = 388601;
const HIST_A_THREAD: i32 = 388602;
const HIST_B_THREAD: i32 = 388603;
const SYNC_ISSUE_1: i32 = 388611;
const SYNC_ISSUE_2: i32 = 388612;
const HIST_ISSUE_A: i32 = 388613;
const HIST_ISSUE_B: i32 = 388614;
const SERIES_IDENTITY: i32 = 388621;
const ISSUE_1_IDENTITY: i32 = 388622;
const ISSUE_2_IDENTITY: i32 = 388623;
const EXCLUDED_VOLUME_ISSUE_IDENTITY: i32 = 388624;
const SYNC_LIST: i32 = 388631;
const HIST_LIST: i32 = 388632;
const SYNC_SOURCE: i32 = 388641;
const EXCLUSION_ID: i32 = 388651;
const VOLUME_ID: i32 = 3876;
pub const READER_LOCK: i32 = 699001;

pub struct Ctx {
    pub state: Arc<AppState>,
    pub token: String,
    pub csrf: String,
    pub user_id: i32,
    pub _guard: tokio::sync::MutexGuard<'static, ()>,
}

pub async fn setup() -> Ctx {
    let url = test_support::database_url().await;
    let state = Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some("synthetic-release-sync-graph-secret".into()),
            "RUST_ROLL_POOL_SIZE" => Some("6".into()),
            "RUST_ROLL_POOL_TIMEOUT_MS" => Some("10000".into()),
            "RUST_ROLL_REQUEST_TIMEOUT_MS" => Some("30000".into()),
            _ => None,
        })
        .unwrap(),
    ));
    let guard = test_support::reset_for_test(&state).await;
    let suffix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let username = format!("release-graph-{suffix}");
    let (token, csrf, user_id) =
        comicpile_roll_service::test_support::seeded_user::seed_user(&state, &username).await;
    Ctx {
        state,
        token,
        csrf,
        user_id,
        _guard: guard,
    }
}

pub fn authed_post(path: &str, token: &str, csrf: &str, body: Value) -> Request<Body> {
    Request::builder()
        .method("POST")
        .uri(path)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header("x-csrf-token", csrf)
        .header("x-requested-with", "XMLHttpRequest")
        .header("origin", "https://example.com")
        .header("cookie", format!("csrf_token={csrf}"))
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body.to_string()))
        .unwrap()
}

pub async fn send(state: &Arc<AppState>, request: Request<Body>) -> (StatusCode, Value) {
    let response = router(state.clone()).oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 2_000_000).await.unwrap();
    let body = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap_or(Value::Null)
    };
    (status, body)
}

pub async fn sync_request(state: Arc<AppState>, token: String, csrf: String) -> (StatusCode, Value) {
    send(
        &state,
        authed_post(
            "/api/v2/releases/sync/runs",
            &token,
            &csrf,
            json!({"as_of": "2024-02-01T00:00:00Z"}),
        ),
    )
    .await
}

pub fn set_roster(roster: Value) -> Option<String> {
    let previous = std::env::var("RUST_ROLL_SYNC_MOCK_ROSTER_JSON").ok();
    std::env::set_var("RUST_ROLL_SYNC_MOCK_ROSTER_JSON", roster.to_string());
    previous
}

pub fn restore_roster(previous: Option<String>) {
    match previous {
        Some(value) => std::env::set_var("RUST_ROLL_SYNC_MOCK_ROSTER_JSON", value),
        None => std::env::remove_var("RUST_ROLL_SYNC_MOCK_ROSTER_JSON"),
    }
}

pub async fn exec(state: &AppState, sql: &str) {
    state
        .pool
        .get()
        .await
        .unwrap()
        .batch_execute(sql)
        .await
        .unwrap();
}

pub async fn texts(state: &AppState, sql: &str) -> Vec<String> {
    state
        .pool
        .get()
        .await
        .unwrap()
        .query(sql, &[])
        .await
        .unwrap()
        .iter()
        .map(|row| row.get::<_, String>(0))
        .collect()
}

pub fn sync_thread() -> i32 {
    SYNC_THREAD
}
pub fn hist_a_thread() -> i32 {
    HIST_A_THREAD
}
pub fn hist_b_thread() -> i32 {
    HIST_B_THREAD
}
pub fn sync_issue_1() -> i32 {
    SYNC_ISSUE_1
}
pub fn sync_issue_2() -> i32 {
    SYNC_ISSUE_2
}
pub fn hist_issue_a() -> i32 {
    HIST_ISSUE_A
}
pub fn hist_issue_b() -> i32 {
    HIST_ISSUE_B
}
pub fn series_identity() -> i32 {
    SERIES_IDENTITY
}
pub fn issue_1_identity() -> i32 {
    ISSUE_1_IDENTITY
}
pub fn issue_2_identity() -> i32 {
    ISSUE_2_IDENTITY
}
pub fn excluded_volume_issue_identity() -> i32 {
    EXCLUDED_VOLUME_ISSUE_IDENTITY
}
pub fn sync_list() -> i32 {
    SYNC_LIST
}
pub fn hist_list() -> i32 {
    HIST_LIST
}
pub fn sync_source() -> i32 {
    SYNC_SOURCE
}
pub fn exclusion_id() -> i32 {
    EXCLUSION_ID
}
pub fn volume_id() -> i32 {
    VOLUME_ID
}

// Re-export the reader advisory lock constant used by the test fixture
pub use READER_LOCK as reader_lock;

/// One strict Reading List, a read #1, its release subscription and the
/// confirmed ComicVine series/issue mappings. `issue_two` optionally seeds a
/// pre-existing #2 at position 1 for the projected-cycle test.
pub async fn seed_sync_fixture(state: &AppState, user_id: i32, issue_two: bool) {
    let first_position = if issue_two { 2 } else { 1 };
    let issue_two_sql = if issue_two {
        format!(
            "INSERT INTO issues (id, thread_id, issue_number, status, created_at, position) \
             VALUES ({SYNC_ISSUE_2}, {SYNC_THREAD}, '2', 'unread', NOW(), 1); \
             INSERT INTO issue_external_identity_mappings \
               (issue_id, external_identity_id, status, evidence_json, created_at, updated_at) \
             VALUES ({SYNC_ISSUE_2}, {ISSUE_2_IDENTITY}, 'confirmed', '{{}}'::json, NOW(), NOW());"
        )
    } else {
        String::new()
    };
    exec(
        state,
        &format!(
            "INSERT INTO threads \
               (id, user_id, title, issues_remaining, queue_position, status, \
                total_issues, next_unread_issue_id, reading_progress, last_rating) \
              VALUES ({SYNC_THREAD}, {user_id}, 'Release sync', 0, 1, 'active', 1, NULL, 'completed', 4.5); \
              INSERT INTO issues (id, thread_id, issue_number, status, read_at, created_at, position) \
              VALUES ({SYNC_ISSUE_1}, {SYNC_THREAD}, '1', 'read', '2024-01-01T00:00:00Z', NOW(), {first_position}); \
              INSERT INTO external_identities \
                (id, provider, entity_type, external_id, metadata_json, created_at, updated_at) \
              VALUES ({SERIES_IDENTITY}, 'comicvine', 'series', '4050-{VOLUME_ID}', '{{}}'::json, NOW(), NOW()), \
                     ({ISSUE_1_IDENTITY}, 'comicvine', 'issue', '9101', '{{}}'::json, NOW(), NOW()), \
                     ({ISSUE_2_IDENTITY}, 'comicvine', 'issue', '9102', '{{}}'::json, NOW(), NOW()); \
              INSERT INTO thread_external_series_mappings \
                (thread_id, external_identity_id, status, created_at, updated_at) \
              VALUES ({SYNC_THREAD}, {SERIES_IDENTITY}, 'confirmed', NOW(), NOW()); \
              INSERT INTO issue_external_identity_mappings \
                (issue_id, external_identity_id, status, evidence_json, created_at, updated_at) \
              VALUES ({SYNC_ISSUE_1}, {ISSUE_1_IDENTITY}, 'confirmed', '{{}}'::json, NOW(), NOW()); \
              INSERT INTO custom_cbl_lists \
                (id, user_id, name, description, mode, created_at, updated_at) \
              VALUES ({SYNC_LIST}, {user_id}, 'Release Sync List', NULL, 'strict', NOW(), NOW()); \
              INSERT INTO custom_cbl_entries \
                (list_id, issue_id, position, created_at, is_checkpoint, gate, skipped) \
              VALUES ({SYNC_LIST}, {SYNC_ISSUE_1}, 7, NOW(), FALSE, 'none', FALSE); \
              INSERT INTO reading_plan_release_sources \
                (id, plan_id, custom_cbl_list_id, thread_id, external_identity_id, \
                 enabled, created_at, updated_at) \
              VALUES ({SYNC_SOURCE}, NULL, {SYNC_LIST}, {SYNC_THREAD}, {SERIES_IDENTITY}, TRUE, NOW(), NOW()); \
              {issue_two_sql}"
        ),
    )
    .await;
}

/// An unrelated, pre-existing cycle: historical strict list A -> B plus a
/// reader prerequisite B -> A. Release sync must not veto this unrelated cycle.
pub async fn seed_historical_cycle(state: &AppState, user_id: i32) {
    exec(
        state,
        &format!(
            "INSERT INTO threads \
               (id, user_id, title, issues_remaining, queue_position, status, \
                total_issues, reading_progress) \
              VALUES ({HIST_A_THREAD}, {user_id}, 'Historical A', 1, 2, 'active', 1, 'not_started'), \
                     ({HIST_B_THREAD}, {user_id}, 'Historical B', 1, 3, 'active', 1, 'not_started'); \
              INSERT INTO issues (id, thread_id, issue_number, status, created_at, position) \
              VALUES ({HIST_ISSUE_A}, {HIST_A_THREAD}, '1', 'unread', NOW(), 1), \
                     ({HIST_ISSUE_B}, {HIST_B_THREAD}, '1', 'unread', NOW(), 1); \
              INSERT INTO custom_cbl_lists \
                (id, user_id, name, description, mode, created_at, updated_at) \
              VALUES ({HIST_LIST}, {user_id}, 'Historical Cycle', NULL, 'strict', NOW(), NOW()); \
              INSERT INTO custom_cbl_entries \
                (list_id, issue_id, position, created_at, is_checkpoint, gate, skipped) \
              VALUES ({HIST_LIST}, {HIST_ISSUE_A}, 0, NOW(), FALSE, 'none', FALSE), \
                     ({HIST_LIST}, {HIST_ISSUE_B}, 1, NOW(), FALSE, 'none', FALSE); \
              INSERT INTO dependencies (source_issue_id, target_issue_id, origin, created_at) \
              VALUES ({HIST_ISSUE_B}, {HIST_ISSUE_A}, 'reader', NOW());"
        ),
    )
    .await;
}