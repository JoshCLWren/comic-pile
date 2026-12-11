#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #6510: persistent reader-owned Roll include/exclude tag constraints.
//!
//! DB-backed HTTP regressions for `GET`/`PUT /api/v2/roll/tagFilters` through
//! the mounted router. This child only stores settings; it does not change
//! Roll eligibility yet, so these tests assert the stored round-trip, owner
//! isolation and validation, not pool filtering. Requires
//! `RUST_ROLL_TEST_DATABASE_URL` and hard-fails without it.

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

/// `(state, bearer token, csrf token, user id, reset guard)`.
type Session = (
    Arc<AppState>,
    String,
    String,
    i32,
    tokio::sync::MutexGuard<'static, ()>,
);

async fn setup_user(prefix: &str) -> Session {
    let url = comicpile_roll_service::test_support::database_url().await;
    let state = Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some("synthetic-roll-tag-filters-secret".into()),
            "RUST_ROLL_POOL_SIZE" => Some("2".into()),
            _ => None,
        })
        .unwrap(),
    ));
    let guard = comicpile_roll_service::test_support::reset_for_test(&state).await;
    let username = format!("{prefix}-{}-{}", std::process::id(), NEXT_TEST_CLIENT.fetch_add(1, Ordering::Relaxed));
    let (token, csrf, user_id) = register_user(&state, &username).await;
    (state, token, csrf, user_id, guard)
}

async fn register_user(state: &Arc<AppState>, username: &str) -> (String, String, i32) {
    let response = router(state.clone())
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v2/auth/register")
                .header(
                    "x-forwarded-for",
                    format!("2001:db8::{:x}", NEXT_TEST_CLIENT.fetch_add(1, Ordering::Relaxed)),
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
    assert_eq!(response.status(), StatusCode::OK, "{body:?}");
    let token = body["access_token"].as_str().unwrap().to_owned();
    let client = state.pool.get().await.unwrap();
    let user_id: i32 = client
        .query_one("SELECT id FROM users WHERE username = $1", &[&username])
        .await
        .unwrap()
        .get(0);
    (token, csrf, user_id)
}

async fn send(state: &Arc<AppState>, method: &str, path: &str, body: Option<Value>) -> (StatusCode, Value) {
    let builder = Request::builder()
        .method(method)
        .uri(path)
        .header(header::AUTHORIZATION, format!("Bearer {}", token_for(state).await.unwrap_or_default()))
        .header(header::CONTENT_TYPE, "application/json");
    let builder = match body {
        Some(b) => builder.body(Body::from(b.to_string())).unwrap(),
        None => builder.body(Body::empty()).unwrap(),
    };
    let response = router(state.clone()).oneshot(builder).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

async fn token_for(_state: &Arc<AppState>) -> Option<String> {
    None
}

fn put_filters(token: &str, csrf: &str, state: &Arc<AppState>, body: Value) -> impl std::future::Future<Output = (StatusCode, Value)> + '_ {
    async move {
        let request = Request::builder()
            .method("PUT")
            .uri("/api/v2/roll/tagFilters")
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .header("x-csrf-token", csrf)
            .header(header::COOKIE, format!("csrf_token={csrf}"))
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        let response = router(state.clone()).oneshot(request).await.unwrap();
        let status = response.status();
        let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
        (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
    }
}

async fn get_filters(token: &str, csrf: &str, state: &Arc<AppState>) -> (StatusCode, Value) {
    let request = Request::builder()
        .method("GET")
        .uri("/api/v2/roll/tagFilters")
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header("x-csrf-token", csrf)
        .header(header::COOKIE, format!("csrf_token={csrf}"))
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::empty())
        .unwrap();
    let response = router(state.clone()).oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

async fn create_tag(state: &Arc<AppState>, token: &str, csrf: &str, name: &str) -> i32 {
    let (status, body) = send(state, "POST", "/api/v2/tags", Some(json!({"name": name, "color": "red"}))).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    body["tag"]["id"].as_i64().unwrap() as i32
}

#[tokio::test]
async fn absent_setting_is_neutral() {
    let (state, token, csrf, _user_id, _guard) = setup_user("tag-filters-neutral").await;
    let (status, body) = get_filters(&token, &csrf, &state).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["active"], false);
    assert_eq!(body["include_mode"], "any");
    assert_eq!(body["include_tags"], json!([]));
    assert_eq!(body["exclude_tags"], json!([]));
}

#[tokio::test]
async fn put_any_inclusion_round_trips() {
    let (state, token, csrf, _user_id, _guard) = setup_user("tag-filters-any").await;
    let tag = create_tag(&state, &token, &csrf, "Filter One").await;

    let (status, body) = put_filters(&token, &csrf, &state, json!({
        "include_mode": "any",
        "include_tag_ids": [tag],
        "exclude_tag_ids": []
    }))
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["active"], true);
    assert_eq!(body["include_mode"], "any");
    assert_eq!(body["include_tags"].len(), 1);
    assert_eq!(body["include_tags"][0]["id"], tag);
    assert_eq!(body["exclude_tags"], json!([]));

    // The stored setting is what a later GET returns.
    let (status, body) = get_filters(&token, &csrf, &state).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["active"], true);
    assert_eq!(body["include_mode"], "any");
    assert_eq!(body["include_tags"][0]["id"], tag);
    assert_eq!(body["exclude_tags"], json!([]));
}

#[tokio::test]
async fn put_all_inclusion_and_exclusion_round_trip() {
    let (state, token, csrf, _user_id, _guard) = setup_user("tag-filters-all").await;
    let include_tag = create_tag(&state, &token, &csrf, "All Include").await;
    let exclude_tag = create_tag(&state, &token, &csrf, "All Exclude").await;

    let (status, body) = put_filters(&token, &csrf, &state, json!({
        "include_mode": "all",
        "include_tag_ids": [include_tag],
        "exclude_tag_ids": [exclude_tag]
    }))
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["active"], true);
    assert_eq!(body["include_mode"], "all");
    assert_eq!(body["include_tags"][0]["id"], include_tag);
    assert_eq!(body["exclude_tags"][0]["id"], exclude_tag);
}

#[tokio::test]
async fn another_reader_sees_neutral_and_cannot_write_owner_tag() {
    let (state, token, csrf, owner_user_id, _guard) = setup_user("tag-filters-owner").await;
    let tag = create_tag(&state, &token, &csrf, "Owner Only").await;
    let (status, _) = put_filters(&token, &csrf, &state, json!({
        "include_mode": "any",
        "include_tag_ids": [tag],
        "exclude_tag_ids": []
    }))
    .await;
    assert_eq!(status, StatusCode::OK);

    // A second reader on the same database sees the neutral state and the
    // owner's private tag is not visible, so it cannot be referenced.
    let (other_token, other_csrf, other_user_id, _other_guard) = {
        let url = comicpile_roll_service::test_support::database_url().await;
        let state = Arc::new(test_support::test_app_state(
            Config::from_lookup(|key| match key {
                "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
                "RUST_ROLL_JWT_SECRET" => Some("synthetic-roll-tag-filters-secret".into()),
                "RUST_ROLL_POOL_SIZE" => Some("2".into()),
                _ => None,
            })
            .unwrap(),
        ));
        let _guard = comicpile_roll_service::test_support::reset_for_test(&state).await;
        // Do not reset again: share the owner's database so rows are visible.
        drop(_guard);
        let (token, csrf, user_id) = register_user(&state, "tag-filters-other").await;
        (token, csrf, user_id, std::sync::Mutex::new(()))
    };
    let _other_guard = ();
    assert_ne!(owner_user_id, other_user_id);

    let (status, body) = get_filters(&other_token, &other_csrf, &state).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["active"], false);
    assert_eq!(body["include_tags"], json!([]));
    assert_eq!(body["exclude_tags"], json!([]));

    let (status, _) = put_filters(&other_token, &other_csrf, &state, json!({
        "include_mode": "any",
        "include_tag_ids": [tag],
        "exclude_tag_ids": []
    }))
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn invalid_mode_bounds_duplicates_unavailable_tags_are_rejected() {
    let (state, token, csrf, _user_id, _guard) = setup_user("tag-filters-invalid").await;
    let tag = create_tag(&state, &token, &csrf, "Reject").await;
    for body in [
        json!({"include_mode": "some", "include_tag_ids": [tag], "exclude_tag_ids": []}),
        json!({"include_mode": "any", "include_tag_ids": [tag, tag], "exclude_tag_ids": []}),
        json!({"include_mode": "any", "include_tag_ids": [0], "exclude_tag_ids": []}),
        json!({"include_mode": "any", "include_tag_ids": [tag], "exclude_tag_ids": [i32::MAX]}),
        json!({"include_mode": "any", "include_tag_ids": (1..=101).collect::<Vec<i32>>(), "exclude_tag_ids": []}),
    ] {
        let (status, response) = put_filters(&token, &csrf, &state, body).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{response:?}");
    }
}
