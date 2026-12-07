//! Shared DB-backed HTTP fixtures for the #5434 series-mapping regressions.
//!
//! Integration test targets are separate crates and cannot reuse code from
//! `src`, so the common reader/thread/roster fixtures live here. Each target
//! declares `mod support;` and imports what it uses.
#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{router, test_support, AppState};
use serde_json::{json, Value};
use std::sync::Arc;
use tower::ServiceExt;

pub const PREVIEW_URI: &str = "/api/v2/seriesMappings:preview";
pub const COMMIT_URI: &str = "/api/v2/series-mapping-commits";
pub const CARDS_URI: &str = "/api/v2/issues/cards";

pub struct Ctx {
    pub state: Arc<AppState>,
    pub token: String,
    pub csrf: String,
    pub thread_id: i32,
    pub issue_ids: Vec<i32>,
    pub _guard: tokio::sync::MutexGuard<'static, ()>,
}

fn unique_suffix() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos()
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
pub async fn seed_thread(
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

pub async fn setup(label: &str, thread_title: &str, numbers: &[&str]) -> Ctx {
    let state = test_support::test_state(1)
        .await
        .expect("disposable PostgreSQL required");
    let guard = test_support::reset_for_test(&state).await;
    let (token, csrf, user_id) = create_reader(&state, label).await;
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

pub fn volume_fixture(external_id: &str, name: &str, issue_count: i32) -> Value {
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

/// Roster entry; only `with_cover` entries carry artwork (#5434 A50).
pub fn roster_entry(external_id: &str, number: &str, provider_id: i64, with_cover: bool) -> Value {
    let mut metadata = json!({
        "name": format!("Issue {number}"),
        "issue_number": number,
    });
    if with_cover {
        metadata["image"] = json!({
            "medium_url": format!("https://comicvine.example/{external_id}/{number}.jpg")
        });
    }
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
        "_provider_metadata": metadata,
    })
}

/// Roster entries with distinct ids and covers for persistence asserts.
pub fn roster_fixture(external_id: &str, entries: &[(&str, i64)]) -> Vec<Value> {
    entries
        .iter()
        .map(|(number, provider_id)| roster_entry(external_id, number, *provider_id, true))
        .collect()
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

/// POST the Queue bootstrap preview exactly as `useQueueSeriesMapping` does.
pub async fn preview(ctx: &Ctx, external_id: &str) -> (StatusCode, Value) {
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

pub async fn commit(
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

pub async fn cards(ctx: &Ctx, issue_ids: Vec<i32>) -> (StatusCode, Value) {
    post_json(
        &ctx.state,
        &ctx.token,
        &ctx.csrf,
        CARDS_URI,
        json!({ "issue_ids": issue_ids }),
    )
    .await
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

/// Owned rows the preview did not safely map (#5434 A27).
pub fn unmatched_owned_row_ids(body: &Value) -> Vec<i32> {
    let mut ids: Vec<i32> = body["rows"]
        .as_array()
        .expect("preview rows")
        .iter()
        .filter(|row| row.get("_roster_only").and_then(Value::as_bool) != Some(true))
        .filter(|row| {
            !matches!(
                row["classification"].as_str(),
                Some("safe_exact_match" | "already_confirmed")
            )
        })
        .map(|row| row["issue_id"].as_i64().expect("owned issue id") as i32)
        .collect();
    ids.sort_unstable();
    ids
}

pub fn owned_row(body: &Value, issue_id: i32) -> &Value {
    body["rows"]
        .as_array()
        .expect("preview rows")
        .iter()
        .find(|row| row["issue_id"] == json!(issue_id))
        .unwrap_or_else(|| panic!("row for issue {issue_id}: {body}"))
}

pub fn safe_row_for(body: &Value, issue_id: i32) -> String {
    body["rows"]
        .as_array()
        .expect("preview rows")
        .iter()
        .find(|row| row["issue_id"] == json!(issue_id) && row["default_selected"] == json!(true))
        .unwrap_or_else(|| panic!("safe row for issue {issue_id}: {body}"))
        .get("row_id")
        .and_then(Value::as_str)
        .expect("row id")
        .to_owned()
}

pub fn card_item(body: &Value, issue_id: i32) -> &Value {
    body["items"]
        .as_array()
        .expect("card items")
        .iter()
        .find(|item| item["issue_id"] == json!(issue_id))
        .unwrap_or_else(|| panic!("card for issue {issue_id}: {body}"))
}
