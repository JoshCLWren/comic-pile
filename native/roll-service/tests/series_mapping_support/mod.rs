//! Shared DB-backed fixtures for the series-mapping preview/commit HTTP tests.
//!
//! Each integration-test crate includes this module with
//! `mod series_mapping_support;`. Route requests and behavior assertions stay
//! in the owning test file; only the authenticated reader, owned-thread,
//! provider-roster and persisted-identity scaffolding lives here so every
//! regression drives exactly the same mounted-router path.
#![allow(dead_code)] // helpers are shared by independent test binaries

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

pub struct Ctx {
    pub state: Arc<AppState>,
    pub token: String,
    pub csrf: String,
    pub user_id: i32,
    pub thread_id: i32,
    pub issue_ids: Vec<i32>,
    pub _guard: tokio::sync::MutexGuard<'static, ()>,
}

pub fn unique_suffix() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos()
}

/// Register through the mounted route so the reader, token and CSRF cookie are
/// the real ones the preview handler validates.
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

/// Create an authenticated test reader directly with a minted access token.
pub async fn create_reader(state: &Arc<AppState>, label: &str) -> (String, String, i32) {
    let username = format!("{label}-{}-{}", std::process::id(), unique_suffix());
    let connection = state.pool.get().await.unwrap();
    connection
        .execute(
            "INSERT INTO users (username, created_at) VALUES ($1, NOW())",
            &[&username],
        )
        .await
        .unwrap();
    let user_id: i32 = connection
        .query_one("SELECT id FROM users WHERE username = $1", &[&username])
        .await
        .unwrap()
        .get(0);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let key =
        jsonwebtoken::EncodingKey::from_secret(test_support::TEST_JWT_SECRET.as_bytes()).unwrap();
    let token = jsonwebtoken::encode(
        &jsonwebtoken::Header::new(jsonwebtoken::Algorithm::HS256),
        &json!({
            "sub": username,
            "jti": format!("jti-{}", unique_suffix()),
            "type": "access",
            "exp": now + 3600
        }),
        &key,
    )
    .unwrap();
    (token, format!("csrf-{}", unique_suffix()), user_id)
}

/// Seed a thread whose issues carry reader-chosen labels (#5434 fixtures).
pub async fn seed_series(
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

/// A fresh reader with an owned thread, exactly as a Queue mapping session
/// starts: minted token, CSRF cookie and reader-chosen issue labels.
pub async fn setup_mapping(label: &str, thread_title: &str, numbers: &[&str]) -> Ctx {
    let state = test_support::test_state_with_register_budget(1)
        .await
        .expect("disposable PostgreSQL required");
    let guard = test_support::reset_for_test(&state).await;
    let (token, csrf, user_id) = create_reader(&state, label).await;
    let (thread_id, issue_ids) = seed_series(&state, user_id, thread_title, numbers).await;
    Ctx {
        state,
        token,
        csrf,
        user_id,
        thread_id,
        issue_ids,
        _guard: guard,
    }
}

/// A fresh reader whose thread is titled exactly as a CBL adoption leaves it.
pub async fn setup_adoption(thread_title: &str, issue_count: i32) -> Ctx {
    let state = test_support::test_state_with_register_budget(1)
        .await
        .expect("disposable PostgreSQL required");
    let guard = test_support::reset_for_test(&state).await;
    let username = format!("adoption-map-{}-{}", std::process::id(), unique_suffix());
    let (token, csrf, user_id) = register_user(&state, &username).await;
    let numbers: Vec<String> = (1..=issue_count).map(|number| number.to_string()).collect();
    let numbers: Vec<&str> = numbers.iter().map(String::as_str).collect();
    let (thread_id, issue_ids) = seed_series(&state, user_id, thread_title, &numbers).await;
    Ctx {
        state,
        token,
        csrf,
        user_id,
        thread_id,
        issue_ids,
        _guard: guard,
    }
}

/// The provider volume and its issue roster, the shape `catalog_volume_roster`
/// returns to the plan builder.
pub fn volume_fixture(external_id: &str, name: &str, start_year: i32, issue_count: i32) -> Value {
    json!({
        "id": external_id,
        "name": name,
        "publisher": {"name": "DC Comics"},
        "start_year": start_year,
        "count_of_issues": issue_count,
        "site_detail_url": format!("https://comicvine.gamespot.com/volume/{external_id}/"),
        "image": null,
    })
}

/// Roster entries with distinct ids and covers for persistence assertions.
pub fn roster_fixture(external_id: &str, entries: &[(&str, i64)]) -> Vec<Value> {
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

pub fn install_roster(volume: &str, name: &str, start_year: i32, entries: &[(&str, i64)]) {
    test_support::install_test_volume_roster(
        volume,
        volume_fixture(volume, name, start_year, entries.len() as i32),
        roster_fixture(volume, entries),
    );
}

pub fn clear_roster(volume: &str) {
    test_support::clear_test_volume_roster(volume);
}

pub async fn post_json(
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

pub async fn first_issue_id(state: &Arc<AppState>, thread_id: i32) -> i32 {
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

pub fn confirmed_ids(body: &Value) -> Vec<i32> {
    let mut ids: Vec<i32> = body["confirmed_issue_ids"]
        .as_array()
        .expect("confirmed ids")
        .iter()
        .map(|value| value.as_i64().expect("issue id") as i32)
        .collect();
    ids.sort_unstable();
    ids
}

pub fn default_selected_row_ids(body: &Value) -> Vec<String> {
    body["rows"]
        .as_array()
        .expect("preview rows")
        .iter()
        .filter(|row| row["default_selected"] == json!(true))
        .map(|row| row["row_id"].as_str().expect("row id").to_owned())
        .collect()
}

pub async fn thread_title(state: &Arc<AppState>, thread_id: i32) -> String {
    state
        .pool
        .get()
        .await
        .unwrap()
        .query_one("SELECT title FROM threads WHERE id = $1", &[&thread_id])
        .await
        .unwrap()
        .get(0)
}

pub async fn series_link_saved(state: &Arc<AppState>, thread_id: i32, external_id: &str) -> bool {
    state
        .pool
        .get()
        .await
        .unwrap()
        .query_one(
            "SELECT EXISTS (
                SELECT 1 FROM thread_external_series_mappings tsm
                JOIN external_identities e ON e.id = tsm.external_identity_id
                WHERE tsm.thread_id = $1 AND tsm.status = 'confirmed'
                  AND e.entity_type = 'series' AND e.external_id = $2
             )",
            &[&thread_id, &external_id],
        )
        .await
        .unwrap()
        .get(0)
}

pub async fn unread_count(state: &Arc<AppState>, thread_id: i32) -> i64 {
    state
        .pool
        .get()
        .await
        .unwrap()
        .query_one(
            "SELECT count(*) FROM issues WHERE thread_id = $1 AND status = 'unread'",
            &[&thread_id],
        )
        .await
        .unwrap()
        .get(0)
}

/// The persisted provider identity and cover for one issue, if confirmed.
pub async fn confirmed_identity(
    state: &Arc<AppState>,
    issue_id: i32,
) -> Option<(String, Option<String>)> {
    state
        .pool
        .get()
        .await
        .unwrap()
        .query_opt(
            "SELECT e.external_id,
                    COALESCE(
                        e.metadata_json->>'primary_image',
                        e.metadata_json->'raw_provider_payload'->'image'->>'medium_url'
                    )
             FROM issue_external_identity_mappings m
             JOIN external_identities e ON e.id = m.external_identity_id
             WHERE m.issue_id = $1 AND m.status = 'confirmed'",
            &[&issue_id],
        )
        .await
        .unwrap()
        .map(|row| (row.get(0), row.get(1)))
}

pub async fn confirmed_external_id(state: &Arc<AppState>, issue_id: i32) -> Option<String> {
    confirmed_identity(state, issue_id)
        .await
        .map(|(external_id, _)| external_id)
}

/// Every confirmed provider identity of a thread, ordered by external id.
pub async fn confirmed_external_ids(state: &Arc<AppState>, thread_id: i32) -> Vec<String> {
    let mut ids: Vec<String> = state
        .pool
        .get()
        .await
        .unwrap()
        .query(
            "SELECT e.external_id
             FROM issue_external_identity_mappings m
             JOIN external_identities e ON e.id = m.external_identity_id
             JOIN issues i ON i.id = m.issue_id
             WHERE i.thread_id = $1 AND m.status = 'confirmed'
             ORDER BY i.issue_number",
            &[&thread_id],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| row.get::<_, String>(0))
        .collect();
    ids.sort_unstable();
    ids
}

/// How many issues are confirmed against one provider external id.
pub async fn confirmed_identity_count(state: &Arc<AppState>, external_id: &str) -> i64 {
    state
        .pool
        .get()
        .await
        .unwrap()
        .query_one(
            "SELECT count(*) FROM issue_external_identity_mappings m
             JOIN external_identities e ON e.id = m.external_identity_id
             WHERE m.status = 'confirmed' AND e.external_id = $1",
            &[&external_id],
        )
        .await
        .unwrap()
        .get(0)
}

/// A preview is read-only: approving a scope never happens here, and nothing
/// may be written on the reader's behalf.
pub async fn assert_no_mapping_writes(state: &Arc<AppState>) {
    let connection = state.pool.get().await.unwrap();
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
