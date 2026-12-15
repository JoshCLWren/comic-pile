#![allow(clippy::unwrap_used, clippy::expect_used)]
//! DB-backed regression for `POST /api/v2/threads:batchGet` (#6684).
//!
//! The Roll snooze shelf used to fall back to `GET /api/v2/threads?page_size=200`
//! whenever a snoozed series was absent from cached Queue data. This batch
//! read replaces that scan with one bounded, owner-scoped, exact-ID summary
//! statement returning only id, title and the canonical representative cover
//! (next-unread confirmed issue, else first confirmed cover — the
//! `threads_maintenance` rule). Every test drives the mounted router against
//! the canonical disposable PostgreSQL schema and hard-fails without
//! `RUST_ROLL_TEST_DATABASE_URL`.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{config::Config, router, test_support, AppState};
use serde_json::{json, Value};
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};
use tower::ServiceExt;

static NEXT_TEST_CLIENT: AtomicUsize = AtomicUsize::new(1);

fn unique_suffix() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos()
}

struct Ctx {
    state: Arc<AppState>,
    token: String,
    csrf: String,
    user_id: i32,
    _guard: tokio::sync::MutexGuard<'static, ()>,
}

async fn setup(prefix: &str) -> Ctx {
    let url = comicpile_roll_service::test_support::database_url().await;
    let state = Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some("synthetic-thread-summaries-secret".into()),
            "RUST_ROLL_POOL_SIZE" => Some("2".into()),
            // Fixture-only budget (cf. #7068): register runs a debug-build
            // bcrypt hash inside the request budget, which can exceed the
            // production timeouts under CI parallel load.
            "RUST_ROLL_POOL_TIMEOUT_MS" => Some("10000".into()),
            "RUST_ROLL_REQUEST_TIMEOUT_MS" => Some("30000".into()),
            _ => None,
        })
        .unwrap(),
    ));
    let guard = comicpile_roll_service::test_support::reset_for_test(&state).await;
    let username = format!("{prefix}-{}-{}", std::process::id(), unique_suffix());
    let (token, csrf, user_id) = register_user(&state, &username).await;
    Ctx {
        state,
        token,
        csrf,
        user_id,
        _guard: guard,
    }
}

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

fn authed_json(path: &str, token: &str, csrf: &str, payload: Value) -> Request<Body> {
    Request::builder()
        .method("POST")
        .uri(path)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header(header::CONTENT_TYPE, "application/json")
        .header("x-csrf-token", csrf)
        .header(header::COOKIE, format!("csrf_token={csrf}"))
        .body(Body::from(payload.to_string()))
        .unwrap()
}

/// POST and return (status, parsed body, raw byte length).
async fn call_batch(
    ctx: &Ctx,
    token: &str,
    csrf: &str,
    payload: Value,
) -> (StatusCode, Value, usize) {
    let response = router(ctx.state.clone())
        .oneshot(authed_json(
            "/api/v2/threads:batchGet",
            token,
            csrf,
            payload,
        ))
        .await
        .unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 256 * 1024).await.unwrap();
    let len = bytes.len();
    let body: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, body, len)
}

async fn seed_thread(
    state: &Arc<AppState>,
    user_id: i32,
    title: &str,
    status: &str,
    queue_position: i32,
) -> i32 {
    state
        .pool
        .get()
        .await
        .unwrap()
        .query_one(
            "INSERT INTO threads (user_id, title, issues_remaining, queue_position,
                                  status, manual_creator_credits, is_test, is_blocked,
                                  queue_position_is_manual, created_at)
             VALUES ($1, $2, 0, $3, $4, '[]'::json, false, false, false, NOW())
             RETURNING id",
            &[&user_id, &title, &queue_position, &status],
        )
        .await
        .unwrap()
        .get(0)
}

async fn seed_issue(
    state: &Arc<AppState>,
    thread_id: i32,
    number: &str,
    position: i32,
    status: &str,
) -> i32 {
    state
        .pool
        .get()
        .await
        .unwrap()
        .query_one(
            "INSERT INTO issues (thread_id, issue_number, status, position, created_at)
             VALUES ($1, $2, $3, $4, NOW()) RETURNING id",
            &[&thread_id, &number, &status, &position],
        )
        .await
        .unwrap()
        .get(0)
}

async fn set_frontier(state: &Arc<AppState>, thread_id: i32, next_unread_issue_id: Option<i32>) {
    state
        .pool
        .get()
        .await
        .unwrap()
        .execute(
            "UPDATE threads SET next_unread_issue_id = $2, reading_progress = 'in_progress'
             WHERE id = $1",
            &[&thread_id, &next_unread_issue_id],
        )
        .await
        .unwrap();
}

async fn seed_confirmed_cover(
    state: &Arc<AppState>,
    issue_id: i32,
    external_id: &str,
    cover_url: Option<&str>,
) {
    let metadata = match cover_url {
        Some(url) => json!({"image": {"original_url": url}}),
        None => json!({"issue_number": "1"}),
    };
    let identity: i32 = state
        .pool
        .get()
        .await
        .unwrap()
        .query_one(
            "INSERT INTO external_identities (provider, entity_type, external_id, metadata_json, \
             created_at, updated_at) VALUES ('comicvine', 'issue', $1, $2, NOW(), NOW()) RETURNING id",
            &[&external_id, &metadata],
        )
        .await
        .unwrap()
        .get(0);
    state
        .pool
        .get()
        .await
        .unwrap()
        .execute(
            "INSERT INTO issue_external_identity_mappings (issue_id, external_identity_id, status, \
             created_at, updated_at, evidence_json) VALUES ($1, $2, 'confirmed', NOW(), NOW(), '{}'::json)",
            &[&issue_id, &identity],
        )
        .await
        .unwrap();
}

fn summary_ids(body: &Value) -> Vec<i64> {
    body["threads"]
        .as_array()
        .expect("threads array")
        .iter()
        .map(|thread| thread["id"].as_i64().expect("thread id"))
        .collect()
}

#[tokio::test]
async fn batch_get_returns_owned_summaries_in_requested_order_with_queue_cover_rule() {
    let ctx = setup("batchget-order").await;

    // Next-unread cover wins over an earlier read issue's cover (#6204 rule).
    let next_wins = seed_thread(&ctx.state, ctx.user_id, "Next Wins", "active", 300).await;
    let read_covered = seed_issue(&ctx.state, next_wins, "1", 1, "read").await;
    let next_issue = seed_issue(&ctx.state, next_wins, "2", 2, "unread").await;
    set_frontier(&ctx.state, next_wins, Some(next_issue)).await;
    seed_confirmed_cover(
        &ctx.state,
        read_covered,
        "batch-read-cover-id",
        Some("https://cv.example/read.jpg"),
    )
    .await;
    seed_confirmed_cover(
        &ctx.state,
        next_issue,
        "batch-next-cover-id",
        Some("https://cv.example/next.jpg"),
    )
    .await;

    // Next unread has no cover: fall back to the first covered issue.
    let fallback = seed_thread(&ctx.state, ctx.user_id, "Fallback Wins", "active", 301).await;
    let fallback_next = seed_issue(&ctx.state, fallback, "1", 1, "unread").await;
    let fallback_first = seed_issue(&ctx.state, fallback, "2", 2, "unread").await;
    set_frontier(&ctx.state, fallback, Some(fallback_next)).await;
    seed_confirmed_cover(&ctx.state, fallback_next, "batch-next-nocover-id", None).await;
    seed_confirmed_cover(
        &ctx.state,
        fallback_first,
        "batch-first-cover-id",
        Some("https://cv.example/first.jpg"),
    )
    .await;

    // No confirmed cover anywhere: series_cover_image_url stays null.
    let no_cover = seed_thread(&ctx.state, ctx.user_id, "No Cover", "active", 302).await;
    let no_cover_issue = seed_issue(&ctx.state, no_cover, "1", 1, "unread").await;
    set_frontier(&ctx.state, no_cover, Some(no_cover_issue)).await;

    let (status, body, byte_len) = call_batch(
        &ctx,
        &ctx.token,
        &ctx.csrf,
        json!({"thread_ids": [no_cover, next_wins, next_wins, fallback]}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    // One narrow response for three summaries — orders of magnitude below the
    // 1.70 MB / 200-row Queue page it replaces (#6684 production evidence).
    println!("batchGet fixture response bytes: {byte_len}");
    assert!(
        byte_len < 1024,
        "fixture response too large: {byte_len} bytes"
    );
    assert_eq!(
        summary_ids(&body),
        vec![
            i64::from(no_cover),
            i64::from(next_wins),
            i64::from(fallback)
        ],
        "{body:?}"
    );
    let threads = body["threads"].as_array().unwrap();
    for thread in threads {
        let mut keys: Vec<&str> = thread
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            vec!["id", "series_cover_image_url", "title"],
            "summary must expose only id/title/cover: {thread:?}"
        );
    }
    assert_eq!(threads[0]["title"], json!("No Cover"));
    assert!(
        threads[0]["series_cover_image_url"].is_null(),
        "{threads:?}"
    );
    assert_eq!(
        threads[1]["series_cover_image_url"],
        json!("https://cv.example/next.jpg")
    );
    assert_eq!(
        threads[2]["series_cover_image_url"],
        json!("https://cv.example/first.jpg")
    );
}

#[tokio::test]
async fn batch_get_omits_unowned_and_missing_ids() {
    let ctx = setup("batchget-owner").await;
    let own = seed_thread(&ctx.state, ctx.user_id, "Own Series", "active", 1).await;

    let (other_token, other_csrf, other_user_id) = register_user(
        &ctx.state,
        &format!("batchget-other-{}-{}", std::process::id(), unique_suffix()),
    )
    .await;
    let other = seed_thread(&ctx.state, other_user_id, "Other Series", "active", 1).await;
    assert_eq!(other_token.is_empty(), other_csrf.is_empty());

    let (status, body, _) = call_batch(
        &ctx,
        &ctx.token,
        &ctx.csrf,
        json!({"thread_ids": [other, 999_999, own]}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(summary_ids(&body), vec![i64::from(own)], "{body:?}");
    assert_eq!(body["threads"][0]["title"], json!("Own Series"));
}

#[tokio::test]
async fn batch_get_returns_corrected_cover_after_mapping_is_seeded() {
    let ctx = setup("batchget-corrected").await;
    let thread_id = seed_thread(&ctx.state, ctx.user_id, "Corrected", "active", 1).await;
    let issue = seed_issue(&ctx.state, thread_id, "1", 1, "unread").await;
    set_frontier(&ctx.state, thread_id, Some(issue)).await;

    let payload = json!({"thread_ids": [thread_id]});
    let (status, before, _) = call_batch(&ctx, &ctx.token, &ctx.csrf, payload.clone()).await;
    assert_eq!(status, StatusCode::OK, "{before:?}");
    assert!(before["threads"][0]["series_cover_image_url"].is_null());

    seed_confirmed_cover(
        &ctx.state,
        issue,
        "batch-corrected-cover-id",
        Some("https://cv.example/corrected.jpg"),
    )
    .await;

    let (status, after, _) = call_batch(&ctx, &ctx.token, &ctx.csrf, payload).await;
    assert_eq!(status, StatusCode::OK, "{after:?}");
    assert_eq!(
        after["threads"][0]["series_cover_image_url"],
        json!("https://cv.example/corrected.jpg")
    );
}

#[tokio::test]
async fn batch_get_rejects_empty_and_over_bound_batches() {
    let ctx = setup("batchget-bounds").await;

    let (status, body, _) =
        call_batch(&ctx, &ctx.token, &ctx.csrf, json!({"thread_ids": []})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body:?}");

    let (status, body, _) =
        call_batch(&ctx, &ctx.token, &ctx.csrf, json!({"thread_ids": [0, -3]})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body:?}");

    let over_bound: Vec<i32> = (1..=201).collect();
    let (status, body, _) = call_batch(
        &ctx,
        &ctx.token,
        &ctx.csrf,
        json!({"thread_ids": over_bound}),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body:?}");
}
