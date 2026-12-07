#![allow(clippy::unwrap_used, clippy::expect_used)]
//! DB-backed HTTP regression for issue #6342: fractional issue labels in
//! Queue bootstrap preview.
//!
//! The Queue bootstrap preview uses issue labels from ComicVine, which may
//! include fractional labels like "1/2" and "½". These must be normalized
//! to match the shared `normalize_issue_label` function from
//! `catalog_commit/issue_label.rs` so that `1/1/2` pairs with `½`.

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

/// ComicVine API key used for testing (synthetic).
const QUEUE_MAPPING_API_KEY: &str = "TESTKEY123";

struct ComicVineKeyEnv {
    previous: Option<String>,
}

impl ComicVineKeyEnv {
    fn install() -> Self {
        let previous = std::env::var("COMICVINE_API_KEY").ok();
        std::env::set_var("COMICVINE_API_KEY", QUEUE_MAPPING_API_KEY);
        Self { previous }
    }
}

impl Drop for ComicVineKeyEnv {
    fn drop(&mut self) {
        match &self.previous {
            Some(value) => std::env::set_var("COMICVINE_API_KEY", value),
            None => std::env::remove_var("COMICVINE_API_KEY"),
        }
    }
}

async fn setup_half_mapping(state: &Arc<AppState>) {
    let connection = state.pool.get().await.expect("connection");
    connection
        .batch_execute(
            r#"
            INSERT INTO users (id, username, created_at, is_admin)
            VALUES (9002, 'map-series-half-preview', now(), false);
            INSERT INTO threads
                (id, user_id, title, issues_remaining, queue_position, status,
                 total_issues, created_at, is_blocked, is_test, manual_creator_credits,
                 queue_position_is_manual)
            VALUES (561078, 9002, 'Half Volume (2024)', 0, 1, 'active', 100, now(),
                    false, false, '[]', false);
            INSERT INTO issues
                (id, thread_id, issue_number, status, created_at, position)
            SELECT 5611000 + n, 561078, n::text, 'unread', now(), n
            FROM generate_series(1, 99) AS n;
            INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
            VALUES (5611100, 561078, '1/2', 'unread', now(), 100);
            "#,
        )
        .await
        .expect("seed half mapping thread");
}

fn half_provider_payloads() -> (Value, Value) {
    let volume = json!({
        "status_code": 1,
        "results": {
            "id": 5610778,
            "name": "Half Volume",
            "publisher": {"name": "DC Comics"},
            "start_year": 2024,
            "count_of_issues": 100,
            "site_detail_url": "https://comicvine.gamespot.com/volume/4050-5610778/",
            "image": null,
        },
    });
    let mut issues: Vec<Value> = (1..=99_i32)
        .map(|n| {
            json!({
                "id": 5611500 + n,
                "issue_number": n.to_string(),
                "name": format!("Issue {n}"),
                "volume": {"id": 5610778},
            })
        })
        .collect();
    issues.push(json!({
        "id": 5611600,
        "issue_number": "1/2",
        "name": "Issue 1/2",
        "volume": {"id": 5610778},
    }));
    let issues = json!({
        "status_code": 1,
        "number_of_total_results": 100,
        "results": issues,
    });
    (volume, issues)
}

fn half_provider_payloads_with_two_halves() -> (Value, Value) {
    let (volume, issues) = half_provider_payloads();
    let issues = issues
        .get("results")
        .and_then(Value::as_array)
        .map(|arr| {
            let mut out = arr.clone();
            out.push(json!({
                "id": 5611601,
                "issue_number": "½",
                "name": "Issue 1/2 (second)",
                "volume": {"id": 5610778},
            }));
            json!(out)
        })
        .expect("results array");
    let issues = json!({
        "status_code": 1,
        "number_of_total_results": 101,
        "results": issues,
    });
    (volume, issues)
}

async fn prime_half_provider_cache(state: &Arc<AppState>, payloads: (Value, Value)) {
    let fake = state.recording_fake().expect("recording provider fake");
    let (volume, issues) = payloads;
    for payload in [volume, issues] {
        fake.push_ok(
            StatusCode::OK,
            header::HeaderMap::new(),
            Body::from(serde_json::to_vec(&payload).expect("provider payload JSON")),
        );
    }
    state
        .comicvine_limits
        .call(
            &state.outbound,
            "volume/4050-5610778",
            "",
            QUEUE_MAPPING_API_KEY,
        )
        .await
        .expect("cache provider volume");
    state
        .comicvine_limits
        .call(
            &state.outbound,
            "issues",
            "&filter=volume:5610778&limit=100&offset=0",
            QUEUE_MAPPING_API_KEY,
        )
        .await
        .expect("cache provider roster");
    assert_eq!(fake.calls().len(), 2, "prime both provider cache entries");
    fake.clear();
}

fn unique_suffix() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos()
}

async fn register_user(state: &Arc<AppState>, username: &str) -> (String, String, i32) {
    let response = router(state.clone())
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v2/auth/register")
                .header("x-forwarded-for", format!("2001:db8::{:x}", NEXT_TEST_CLIENT.fetch_add(1, Ordering::Relaxed)))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(json!({"username": username, "email": format!("{username}@example.com"), "password": "correct-horse-battery"}).to_string()))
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
        .expect("csrf cookie")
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

/// #6342 acceptance: issues 1..=99 plus `1/2`, roster with unique regular
/// issues and no half issue → 99 safe exact rows plus the unselected half
/// row; the approved regular rows commit.
#[tokio::test]
async fn queue_bootstrap_half_preview_reports_99_safe_plus_unselected_half() {
    let state = test_support::test_state(2).await.expect("disposable PostgreSQL required");
    let _guard = test_support::reset_for_test(&state).await;
    {
        let connection = state.pool.get().await.expect("connection");
        connection
            .batch_execute(
                r#"
                INSERT INTO users (id, username, created_at, is_admin)
                VALUES (9002, 'map-series-half-preview', now(), false);
                INSERT INTO threads
                    (id, user_id, title, issues_remaining, queue_position, status,
                     total_issues, created_at, is_blocked, is_test, manual_creator_credits,
                     queue_position_is_manual)
                VALUES (561078, 9002, 'Half Volume (2024)', 0, 1, 'active', 100, now(),
                        false, false, '[]', false);
                INSERT INTO issues
                    (id, thread_id, issue_number, status, created_at, position)
                SELECT 5611000 + n, 561078, n::text, 'unread', now(), n
                FROM generate_series(1, 99) AS n;
                INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
                VALUES (5611100, 561078, '1/2', 'unread', now(), 100);
                "#,
            )
            .await
            .expect("seed half mapping thread");
    }
    let _env = ComicVineKeyEnv::install();

    // Prime the provider cache
    let fake = state.recording_fake().expect("recording provider fake");
    let (volume, issues) = half_provider_payloads();
    for payload in [volume, issues] {
        fake.push_ok(
            StatusCode::OK,
            header::HeaderMap::new(),
            Body::from(serde_json::to_vec(&payload).expect("provider payload JSON")),
        );
    }
    state
        .comicvine_limits
        .call(
            &state.outbound,
            "volume/4050-5610778",
            "",
            QUEUE_MAPPING_API_KEY,
        )
        .await
        .expect("cache provider volume");
    state
        .comicvine_limits
        .call(
            &state.outbound,
            "issues",
            "&filter=volume:5610778&limit=100&offset=0",
            QUEUE_MAPPING_API_KEY,
        )
        .await
        .expect("cache provider roster");
    assert_eq!(fake.calls().len(), 2, "prime both provider cache entries");
    fake.clear();

    // Make a user and get auth token
    let username = format!("half-preview-test-{}-{}", std::process::id(), unique_suffix());
    let (token, csrf, _user_id) = register_user(&state, &username).await;

    // Load the preview through the HTTP router
    let preview_resp = router(state.clone())
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v2/seriesMappings:preview")
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-csrf-token", &csrf)
                .body(Body::from(json!({
                    "origin_issue_id": 5611001,
                    "provider": "comicvine",
                    "provider_series_external_id": "5610778",
                    "scope_mode": "queue_thread_bootstrap"
                }))
                .to_string())
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(preview_resp.status(), StatusCode::OK);
    let bytes = to_bytes(preview_resp.into_body(), 256 * 1024).await.unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap();
    let response: comicpile_roll_service::SeriesMappingPreviewResponse =
        serde_json::from_value(body).expect("response JSON");

    assert_eq!(response.scope.status, "available");
    assert_eq!(response.counts.safe_exact_match, 99);
    assert_eq!(response.rows.len(), 100);

    let half = response
        .rows
        .iter()
        .find(|row| row.issue_number == "1/2")
        .expect("half row present");
    assert_eq!(half.classification, "unresolved");
    assert!(!half.default_selected);
    assert!(!half.proposed_mapping);

    // Commit the preview
    let approved: Vec<String> = response
        .rows
        .iter()
        .filter(|row| row.default_selected)
        .map(|row| row.row_id.clone())
        .collect();
    let preview_token = response.preview_token.expect("available preview token");

    let commit_resp = router(state.clone())
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v2/series-mapping-commits")
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-csrf-token", &csrf)
                .body(Body::from(json!({
                    "preview_token": preview_token,
                    "idempotency_key": "queue-half-preview-99",
                    "approved_row_ids": approved
                })
                .to_string())
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(commit_resp.status(), StatusCode::OK);
    let bytes = to_bytes(commit_resp.into_body(), 256 * 1024).await.unwrap();
    let commit_body: Value = serde_json::from_slice(&bytes).unwrap();
    let committed: comicpile_roll_service::catalog_commit::CommitResponse =
        serde_json::from_value(commit_body).expect("commit response JSON");

    assert_eq!(committed.confirmed_issue_ids.len(), 99);
    assert!(committed.needs_review_issue_ids.is_empty());

    let connection = state.pool.get().await.expect("connection");
    let confirmed: i64 = connection
        .query_one(
            "SELECT count(*) FROM issue_external_identity_mappings m
             JOIN issues i ON i.id = m.issue_id
             WHERE i.thread_id = 561078 AND m.status = 'confirmed'",
            &[],
        )
        .await
        .expect("reload confirmed mappings")
        .get(0);
    assert_eq!(confirmed, 99);
}

/// #6342 acceptance: with a unique provider half issue the half row is
/// proposed and commits.
#[tokio::test]
async fn queue_bootstrap_unique_provider_half_preview_proposes_and_commits() {
    let state = test_support::test_state(2).await.expect("disposable PostgreSQL required");
    let _guard = test_support::reset_for_test(&state).await;

    // Seed the half mapping thread
    let connection = state.pool.get().await.expect("connection");
    connection
        .batch_execute(
            r#"
            INSERT INTO users (id, username, created_at, is_admin)
            VALUES (9002, 'map-series-half-preview', now(), false);
            INSERT INTO threads
                (id, user_id, title, issues_remaining, queue_position, status,
                 total_issues, created_at, is_blocked, is_test, manual_creator_credits,
                 queue_position_is_manual)
            VALUES (561078, 9002, 'Half Volume (2024)', 0, 1, 'active', 100, now(),
                    false, false, '[]', false);
            INSERT INTO issues
                (id, thread_id, issue_number, status, created_at, position)
            SELECT 5611000 + n, 561078, n::text, 'unread', now(), n
            FROM generate_series(1, 99) AS n;
            INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
            VALUES (5611100, 561078, '1/2', 'unread', now(), 100);
            "#,
        )
        .await
        .expect("seed half mapping thread");

    let _env = ComicVineKeyEnv::install();

    // Prime the provider cache with a unique half issue
    let payloads = half_provider_payloads();
    let roster = payloads
        .1
        .get("results")
        .and_then(Value::as_array)
        .cloned()
        .expect("results array");
    let mut issues: Vec<Value> = roster;
    issues.push(json!({
        "id": 5611600,
        "issue_number": "1/2",
        "name": "Issue 1/2",
        "volume": {"id": 5610778},
    }));
    let issues = json!({
        "status_code": 1,
        "number_of_total_results": 101,
        "results": issues,
    });

    let fake = state.recording_fake().expect("recording provider fake");
    for payload in [payloads.0, issues] {
        fake.push_ok(
            StatusCode::OK,
            header::HeaderMap::new(),
            Body::from(serde_json::to_vec(&payload).expect("provider payload JSON")),
        );
    }
    state
        .comicvine_limits
        .call(
            &state.outbound,
            "volume/4050-5610778",
            "",
            QUEUE_MAPPING_API_KEY,
        )
        .await
        .expect("cache provider volume");
    state
        .comicvine_limits
        .call(
            &state.outbound,
            "issues",
            "&filter=volume:5610778&limit=100&offset=0",
            QUEUE_MAPPING_API_KEY,
        )
        .await
        .expect("cache provider roster");
    assert_eq!(fake.calls().len(), 2, "prime both provider cache entries");
    fake.clear();

    // Make a user and get auth token
    let username = format!("half-preview-unique-test-{}-{}", std::process::id(), unique_suffix());
    let (token, csrf, _user_id) = register_user(&state, &username).await;

    // Load the preview through the HTTP router
    let preview_resp = router(state.clone())
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v2/seriesMappings:preview")
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-csrf-token", &csrf)
                .body(Body::from(json!({
                    "origin_issue_id": 5611001,
                    "provider": "comicvine",
                    "provider_series_external_id": "5610778",
                    "scope_mode": "queue_thread_bootstrap"
                }))
                .to_string())
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(preview_resp.status(), StatusCode::OK);
    let bytes = to_bytes(preview_resp.into_body(), 256 * 1024).await.unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap();
    let response: comicpile_roll_service::SeriesMappingPreviewResponse =
        serde_json::from_value(body).expect("response JSON");

    assert_eq!(response.scope.status, "available");
    assert_eq!(response.counts.safe_exact_match, 100);

    let half = response
        .rows
        .iter()
        .find(|row| row.issue_number == "1/2")
        .expect("half row present");
    assert_eq!(half.classification, "safe_exact_match");
    assert!(half.default_selected);

    // Commit the preview
    let approved: Vec<String> = response
        .rows
        .iter()
        .filter(|row| row.default_selected)
        .map(|row| row.row_id.clone())
        .collect();
    let preview_token = response.preview_token.expect("available preview token");

    let commit_resp = router(state.clone())
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v2/series-mapping-commits")
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-csrf-token", &csrf)
                .body(Body::from(json!({
                    "preview_token": preview_token,
                    "idempotency_key": "queue-half-preview-unique",
                    "approved_row_ids": approved
                })
                .to_string())
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(commit_resp.status(), StatusCode::OK);
    let bytes = to_bytes(commit_resp.into_body(), 256 * 1024).await.unwrap();
    let commit_body: Value = serde_json::from_slice(&bytes).unwrap();
    let committed: comicpile_roll_service::catalog_commit::CommitResponse =
        serde_json::from_value(commit_body).expect("commit response JSON");

    assert_eq!(committed.confirmed_issue_ids.len(), 100);
}

/// #6342 acceptance: with two plausible half candidates the half row stays
/// unselected and reviewable while the regular rows remain selectable and
/// committable.
#[tokio::test]
async fn queue_bootstrap_two_half_candidates_stay_reviewable_preview() {
    let state = test_support::test_state(2).await.expect("disposable PostgreSQL required");
    let _guard = test_support::reset_for_test(&state).await;

    // Seed the half mapping thread
    let connection = state.pool.get().await.expect("connection");
    connection
        .batch_execute(
            r#"
            INSERT INTO users (id, username, created_at, is_admin)
            VALUES (9002, 'map-series-half-preview', now(), false);
            INSERT INTO threads
                (id, user_id, title, issues_remaining, queue_position, status,
                 total_issues, created_at, is_blocked, is_test, manual_creator_credits,
                 queue_position_is_manual)
            VALUES (561078, 9002, 'Half Volume (2024)', 0, 1, 'active', 100, now(),
                    false, false, '[]', false);
            INSERT INTO issues
                (id, thread_id, issue_number, status, created_at, position)
            SELECT 5611000 + n, 561078, n::text, 'unread', now(), n
            FROM generate_series(1, 99) AS n;
            INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
            VALUES (5611100, 561078, '1/2', 'unread', now(), 100);
            "#,
        )
        .await
        .expect("seed half mapping thread");

    let _env = ComicVineKeyEnv::install();

    // Prime the provider cache with two half issues
    let payloads = half_provider_payloads_with_two_halves();

    let fake = state.recording_fake().expect("recording provider fake");
    for payload in [payloads.0, payloads.1] {
        fake.push_ok(
            StatusCode::OK,
            header::HeaderMap::new(),
            Body::from(serde_json::to_vec(&payload).expect("provider payload JSON")),
        );
    }
    state
        .comicvine_limits
        .call(
            &state.outbound,
            "volume/4050-5610778",
            "",
            QUEUE_MAPPING_API_KEY,
        )
        .await
        .expect("cache provider volume");
    state
        .comicvine_limits
        .call(
            &state.outbound,
            "issues",
            "&filter=volume:5610778&limit=100&offset=0",
            QUEUE_MAPPING_API_KEY,
        )
        .await
        .expect("cache provider roster");
    assert_eq!(fake.calls().len(), 2, "prime both provider cache entries");
    fake.clear();

    // Make a user and get auth token
    let username = format!("half-preview-two-test-{}-{}", std::process::id(), unique_suffix());
    let (token, csrf, _user_id) = register_user(&state, &username).await;

    // Load the preview through the HTTP router
    let preview_resp = router(state.clone())
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v2/seriesMappings:preview")
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-csrf-token", &csrf)
                .body(Body::from(json!({
                    "origin_issue_id": 5611001,
                    "provider": "comicvine",
                    "provider_series_external_id": "5610778",
                    "scope_mode": "queue_thread_bootstrap"
                }))
                .to_string())
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(preview_resp.status(), StatusCode::OK);
    let bytes = to_bytes(preview_resp.into_body(), 256 * 1024).await.unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap();
    let response: comicpile_roll_service::SeriesMappingPreviewResponse =
        serde_json::from_value(body).expect("response JSON");

    assert_eq!(response.scope.status, "available");
    assert_eq!(response.counts.safe_exact_match, 99);
    assert_eq!(response.counts.needs_review_ambiguous, 1);

    let half = response
        .rows
        .iter()
        .find(|row| row.issue_number == "1/2")
        .expect("half row present");
    assert_eq!(half.classification, "needs_review_ambiguous");
    assert!(!half.default_selected);

    // Commit the preview
    let approved: Vec<String> = response
        .rows
        .iter()
        .filter(|row| row.default_selected)
        .map(|row| row.row_id.clone())
        .collect();
    let preview_token = response.preview_token.expect("available preview token");

    let commit_resp = router(state.clone())
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v2/series-mapping-commits")
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-csrf-token", &csrf)
                .body(Body::from(json!({
                    "preview_token": preview_token,
                    "idempotency_key": "queue-half-preview-ambiguous",
                    "approved_row_ids": approved
                })
                .to_string())
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(commit_resp.status(), StatusCode::OK);
    let bytes = to_bytes(commit_resp.into_body(), 256 * 1024).await.unwrap();
    let commit_body: Value = serde_json::from_slice(&bytes).unwrap();
    let committed: comicpile_roll_service::catalog_commit::CommitResponse =
        serde_json::from_value(commit_body).expect("commit response JSON");

    assert_eq!(committed.confirmed_issue_ids.len(), 99);
}