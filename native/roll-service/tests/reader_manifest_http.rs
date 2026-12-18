#![allow(clippy::unwrap_used, clippy::expect_used)]
//! DB-backed HTTP coverage for `GET /api/v2/readerManifest` (#7262).

use axum::{
    body::{to_bytes, Body},
    http::{header, HeaderMap, Request, StatusCode},
};
use comicpile_roll_service::{router, test_support, AppState};
use serde_json::{json, Value};
use std::sync::Arc;
use tower::ServiceExt;

fn unique_suffix() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos()
}

struct Ctx {
    state: Arc<AppState>,
    token: String,
    user_id: i32,
    username: String,
    _guard: tokio::sync::MutexGuard<'static, ()>,
}

async fn setup(prefix: &str) -> Ctx {
    let state = test_support::test_state_with_register_budget(2)
        .await
        .expect("test state");
    let guard = test_support::reset_for_test(&state).await;
    let username = format!("{prefix}-{}-{}", std::process::id(), unique_suffix());
    let (token, _csrf, user_id) = test_support::seeded_user::seed_user(&state, &username).await;
    Ctx {
        state,
        token,
        user_id,
        username,
        _guard: guard,
    }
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
            "INSERT INTO threads (user_id, title, format, issues_remaining, queue_position,
                                  status, manual_creator_credits, is_test, is_blocked,
                                  queue_position_is_manual, created_at)
             VALUES ($1, $2, 'Comic', 0, $3, $4, '[]'::json, false, false, false, NOW())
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
    merged_into: Option<i32>,
) -> i32 {
    state
        .pool
        .get()
        .await
        .unwrap()
        .query_one(
            "INSERT INTO issues (thread_id, issue_number, status, position, created_at,
                                 merged_into_issue_id)
             VALUES ($1, $2, $3, $4, NOW(), $5) RETURNING id",
            &[&thread_id, &number, &status, &position, &merged_into],
        )
        .await
        .unwrap()
        .get(0)
}

async fn call_manifest(
    ctx: &Ctx,
    authenticated: bool,
    if_none_match: Option<&str>,
) -> (StatusCode, HeaderMap, Vec<u8>) {
    let mut builder = Request::builder()
        .method("GET")
        .uri("/api/v2/readerManifest");
    if authenticated {
        builder = builder.header(header::AUTHORIZATION, format!("Bearer {}", ctx.token));
    }
    if let Some(etag) = if_none_match {
        builder = builder.header(header::IF_NONE_MATCH, etag);
    }
    let response = router(ctx.state.clone())
        .oneshot(builder.body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
    (status, headers, bytes.to_vec())
}

#[tokio::test]
async fn reader_manifest_returns_all_owned_threads_and_issues_with_etag_304() {
    let ctx = setup("manifest").await;
    let active = seed_thread(&ctx.state, ctx.user_id, "Active Series", "active", 1).await;
    // Insert positions out of order so the response must prove its ORDER BY.
    let second = seed_issue(&ctx.state, active, "2", 2, "unread", None).await;
    let first = seed_issue(&ctx.state, active, "1", 1, "read", None).await;
    let _merged = seed_issue(&ctx.state, active, "1-dup", 3, "read", Some(first)).await;
    let completed = seed_thread(&ctx.state, ctx.user_id, "Completed Series", "completed", 0).await;
    let done_issue = seed_issue(&ctx.state, completed, "7", 1, "read", None).await;
    let excluded = seed_thread(&ctx.state, ctx.user_id, "Excluded Series", "excluded", 0).await;

    let other_name = format!("other-{}", unique_suffix());
    let (_other_token, _other_csrf, other_user) =
        test_support::seeded_user::seed_user(&ctx.state, &other_name).await;
    let foreign = seed_thread(&ctx.state, other_user, "Foreign Series", "active", 1).await;
    let _foreign_issue = seed_issue(&ctx.state, foreign, "99", 1, "unread", None).await;

    let (status, headers, bytes) = call_manifest(&ctx, true, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers[header::CACHE_CONTROL], "private, no-cache");
    let etag = headers[header::ETAG].to_str().unwrap().to_string();
    assert!(etag.starts_with("W/\""));
    let body: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(
        body["user"],
        json!({"id": ctx.user_id, "username": ctx.username})
    );
    let threads = body["threads"].as_array().unwrap();
    assert_eq!(
        threads
            .iter()
            .map(|thread| thread["id"].as_i64().unwrap())
            .collect::<Vec<_>>(),
        vec![active as i64, completed as i64, excluded as i64]
    );
    assert_eq!(
        threads[0],
        json!({
            "id": active,
            "title": "Active Series",
            "format": "Comic",
            "status": "active",
            "issues": [
                {"id": first, "thread_id": active, "issue_number": "1", "position": 1, "status": "read"},
                {"id": second, "thread_id": active, "issue_number": "2", "position": 2, "status": "unread"}
            ]
        })
    );
    assert_eq!(
        threads[1],
        json!({
            "id": completed,
            "title": "Completed Series",
            "format": "Comic",
            "status": "completed",
            "issues": [
                {"id": done_issue, "thread_id": completed, "issue_number": "7", "position": 1, "status": "read"}
            ]
        })
    );
    assert_eq!(
        threads[2],
        json!({
            "id": excluded,
            "title": "Excluded Series",
            "format": "Comic",
            "status": "excluded",
            "issues": []
        })
    );
    assert!(!String::from_utf8_lossy(&bytes).contains("Foreign Series"));

    let (not_modified, headers, body) = call_manifest(&ctx, true, Some(&etag)).await;
    assert_eq!(not_modified, StatusCode::NOT_MODIFIED);
    assert_eq!(headers[header::ETAG], etag.as_str());
    assert!(body.is_empty());

    ctx.state
        .pool
        .get()
        .await
        .unwrap()
        .execute(
            "UPDATE issues SET status = 'read' WHERE id = $1",
            &[&second],
        )
        .await
        .unwrap();
    let (changed, changed_headers, changed_body) = call_manifest(&ctx, true, Some(&etag)).await;
    assert_eq!(changed, StatusCode::OK);
    assert_ne!(changed_headers[header::ETAG], etag.as_str());
    let changed_json: Value = serde_json::from_slice(&changed_body).unwrap();
    assert_eq!(
        changed_json["threads"][0]["issues"][1]["status"],
        json!("read")
    );
}

#[tokio::test]
async fn reader_manifest_rejects_unauthenticated_requests_and_handles_empty_readers() {
    let ctx = setup("manifest-empty").await;
    let (status, headers, _body) = call_manifest(&ctx, false, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(headers[header::WWW_AUTHENTICATE], "Bearer");

    let (status, headers, body) = call_manifest(&ctx, true, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers[header::CACHE_CONTROL], "private, no-cache");
    assert!(headers.contains_key(header::ETAG));
    let parsed: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(
        parsed,
        json!({
            "user": {"id": ctx.user_id, "username": ctx.username},
            "threads": []
        })
    );
}
