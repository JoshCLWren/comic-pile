#![allow(clippy::unwrap_used, clippy::expect_used)]

//! Regression coverage for #6242: Edit Series add-issues alias offers must be
//! limited to the same comic (same provider volume), so an unrelated series
//! with the same issue number cannot block or silently swallow the create.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{config::Config, router, AppState};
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

async fn setup_user(
    prefix: &str,
) -> (
    Arc<AppState>,
    String,
    String,
    i32,
    tokio::sync::MutexGuard<'static, ()>,
) {
    let url = comicpile_roll_service::test_support::database_url().await;
    let state = Arc::new(
        AppState::new(
            Config::from_lookup(|key| match key {
                "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
                "RUST_ROLL_JWT_SECRET" => Some("synthetic-roll-routes-secret".into()),
                "RUST_ROLL_POOL_SIZE" => Some("2".into()),
                // Fixture-only budget (cf. #7068): register runs a debug-build
                // bcrypt hash inside the request budget, which can exceed the
                // production timeouts under CI parallel load.
                "RUST_ROLL_POOL_TIMEOUT_MS" => Some("10000".into()),
                "RUST_ROLL_REQUEST_TIMEOUT_MS" => Some("30000".into()),
                _ => None,
            })
            .unwrap(),
        )
        .unwrap(),
    );
    let guard = comicpile_roll_service::test_support::reset_for_test(&state).await;
    let username = format!("{prefix}-{}-{}", std::process::id(), unique_suffix());
    let (token, csrf, user_id) = register_user(&state, &username).await;
    (state, token, csrf, user_id, guard)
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

fn authed(method: &str, uri: &str, token: &str, csrf: &str, body: Value) -> Request<Body> {
    Request::builder()
        .method(method)
        .uri(uri)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header(header::COOKIE, format!("csrf_token={csrf}"))
        .header("x-csrf-token", csrf)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body.to_string()))
        .unwrap()
}

async fn seed_thread(state: &Arc<AppState>, user_id: i32, title: &str) -> i32 {
    state.pool.get().await.unwrap()
        .query_one(
            "INSERT INTO threads (user_id, title, issues_remaining, queue_position, status, manual_creator_credits, is_test, is_blocked, queue_position_is_manual, created_at)
             VALUES ($1,$2,0,1,'active','[]'::json,false,false,false,NOW()) RETURNING id",
            &[&user_id, &title],
        ).await.unwrap().get(0)
}

async fn seed_issue(state: &Arc<AppState>, thread_id: i32, number: &str, position: i32) -> i32 {
    state
        .pool
        .get()
        .await
        .unwrap()
        .query_one(
            "INSERT INTO issues (thread_id, issue_number, status, position, created_at)
             VALUES ($1,$2,'unread',$3,NOW()) RETURNING id",
            &[&thread_id, &number, &position],
        )
        .await
        .unwrap()
        .get(0)
}

async fn issue_order(state: &Arc<AppState>, thread_id: i32) -> Vec<String> {
    state
        .pool
        .get()
        .await
        .unwrap()
        .query(
            "SELECT issue_number FROM issues WHERE thread_id=$1 ORDER BY position, id",
            &[&thread_id],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| row.get::<_, String>(0))
        .collect()
}

async fn seed_catalog_series(state: &Arc<AppState>, volume_id: &str) -> i64 {
    let pool = state.pool.get().await.unwrap();
    let identity_id: i32 = pool
        .query_one(
            "INSERT INTO external_identities
                (provider, entity_type, external_id, metadata_json, created_at, updated_at)
             VALUES ('comicvine', 'series', $1, '{}'::json, NOW(), NOW()) RETURNING id",
            &[&volume_id],
        )
        .await
        .unwrap()
        .get(0);
    pool.query_one(
        "INSERT INTO catalog_series (canonical_external_identity_id, created_at, updated_at)
         VALUES ($1, NOW(), NOW()) RETURNING id",
        &[&identity_id],
    )
    .await
    .unwrap()
    .get(0)
}

async fn seed_catalog_issue(
    state: &Arc<AppState>,
    thread_id: i32,
    number: &str,
    position: i32,
    series_id: i64,
    external_id: &str,
) -> i32 {
    let pool = state.pool.get().await.unwrap();
    let identity_id: i32 = pool
        .query_one(
            "INSERT INTO external_identities
                (provider, entity_type, external_id, metadata_json, created_at, updated_at)
             VALUES ('comicvine', 'issue', $1, '{}'::json, NOW(), NOW()) RETURNING id",
            &[&external_id],
        )
        .await
        .unwrap()
        .get(0);
    let catalog_issue_id: i64 = pool
        .query_one(
            "INSERT INTO catalog_issues
                (canonical_external_identity_id, catalog_series_id, created_at, updated_at)
             VALUES ($1, $2, NOW(), NOW()) RETURNING id",
            &[&identity_id, &series_id],
        )
        .await
        .unwrap()
        .get(0);
    let issue_id = seed_issue(state, thread_id, number, position).await;
    pool.execute(
        "UPDATE issues SET catalog_issue_id=$1 WHERE id=$2",
        &[&catalog_issue_id, &issue_id],
    )
    .await
    .unwrap();
    issue_id
}

#[tokio::test]
async fn catalog_series_identity_decides_sameness_with_prefixed_volume_id() {
    let (state, token, csrf, user_id, _guard) = setup_user("issue-6242-catalog").await;
    let thread_id = seed_thread(&state, user_id, "Edited series").await;
    seed_issue(&state, thread_id, "1", 1).await;
    let edited_series = seed_catalog_series(&state, "4050-1001").await;
    state
        .pool
        .get()
        .await
        .unwrap()
        .execute(
            "UPDATE threads SET catalog_series_id=$1 WHERE id=$2",
            &[&edited_series, &thread_id],
        )
        .await
        .unwrap();

    let same_series = seed_catalog_series(&state, "1001").await;
    let other_thread = seed_thread(&state, user_id, "Other series").await;
    seed_catalog_issue(&state, other_thread, "50", 1, same_series, "cv-50").await;
    let unrelated_series = seed_catalog_series(&state, "2001").await;
    let unrelated_thread = seed_thread(&state, user_id, "Unrelated series").await;
    seed_catalog_issue(&state, unrelated_thread, "51", 1, unrelated_series, "cv-51").await;

    let preview = router(state.clone())
        .oneshot(authed(
            "POST",
            &format!("/api/v2/threads/{thread_id}/issues/preview"),
            &token,
            &csrf,
            json!({"issue_range": "50-51"}),
        ))
        .await
        .unwrap();
    assert_eq!(preview.status(), StatusCode::OK);
    let bytes = to_bytes(preview.into_body(), 256 * 1024).await.unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap();
    let offers = body["alias_offers"].as_array().expect("alias offers");
    assert_eq!(offers.len(), 1, "{body}");
    assert_eq!(offers[0]["requested_issue_number"], "50");

    let created = router(state.clone())
        .oneshot(authed(
            "POST",
            &format!("/api/v2/threads/{thread_id}/issues"),
            &token,
            &csrf,
            json!({
                "issue_range": "50-51",
                "accepted_alias_numbers": ["50"],
            }),
        ))
        .await
        .unwrap();
    assert_eq!(created.status(), StatusCode::CREATED);
    let bytes = to_bytes(created.into_body(), 64 * 1024).await.unwrap();
    let created_body: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(created_body["issues"][0]["issue_number"], "51");
    assert_eq!(issue_order(&state, thread_id).await, vec!["1", "51"]);
}
