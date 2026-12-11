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
    let username = format!(
        "{prefix}-{}-{}",
        std::process::id(),
        NEXT_TEST_CLIENT.fetch_add(1, Ordering::Relaxed)
    );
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
    let csrf = response
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|cookie| cookie.to_str().ok())
        .find_map(|cookie| cookie.strip_prefix("csrf_token="))
        .and_then(|cookie| cookie.split(';').next())
        .expect("csrf cookie")
        .to_owned();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let token = body["access_token"].as_str().unwrap().to_owned();
    let client = state.pool.get().await.unwrap();
    let user_id: i32 = client
        .query_one("SELECT id FROM users WHERE username = $1", &[&username])
        .await
        .unwrap()
        .get(0);
    (token, csrf, user_id)
}

struct Reader {
    pub state: Arc<AppState>,
    pub token: String,
    pub csrf: String,
    pub user_id: i32,
}

impl Reader {
    async fn send(&self, method: &str, path: &str, body: Option<Value>) -> (StatusCode, Value) {
        let builder = Request::builder()
            .method(method)
            .uri(path)
            .header(header::AUTHORIZATION, format!("Bearer {}", self.token))
            .header("x-csrf-token", &self.csrf)
            .header(header::COOKIE, format!("csrf_token={}", self.csrf));
        let request = match body {
            Some(b) => builder
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(b.to_string()))
                .unwrap(),
            None => builder.body(Body::empty()).unwrap(),
        };
        let response = router(self.state.clone()).oneshot(request).await.unwrap();
        let status = response.status();
        let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    async fn put_filters(&self, body: Value) -> (StatusCode, Value) {
        self.send("PUT", "/api/v2/roll/tagFilters", Some(body))
            .await
    }

    async fn get_filters(&self) -> (StatusCode, Value) {
        self.send("GET", "/api/v2/roll/tagFilters", None).await
    }

    async fn create_tag(&self, name: &str) -> i32 {
        let (status, body) = self
            .send(
                "POST",
                "/api/v2/tags",
                Some(json!({"name": name, "color": "red"})),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{body:?}");
        body["tag"]["id"].as_i64().unwrap() as i32
    }
}

/// A reader against a fresh reset database.
async fn reader(prefix: &str) -> (Reader, tokio::sync::MutexGuard<'static, ()>) {
    let (state, token, csrf, user_id, guard) = setup_user(prefix).await;
    (
        Reader {
            state,
            token,
            csrf,
            user_id,
        },
        guard,
    )
}

/// Register another owner against an already-reset database, without
/// truncating the first owner's rows.
async fn add_reader(state: &Arc<AppState>) -> Reader {
    let username = format!(
        "tag-filter-other-{}-{}",
        std::process::id(),
        NEXT_TEST_CLIENT.fetch_add(1, Ordering::Relaxed)
    );
    let (token, csrf, user_id) = register_user(state, &username).await;
    Reader {
        state: state.clone(),
        token,
        csrf,
        user_id,
    }
}

#[tokio::test]
async fn absent_setting_is_neutral() {
    let (reader, _guard) = reader("tag-filters-neutral").await;
    let (status, body) = reader.get_filters().await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["active"], false);
    assert_eq!(body["include_mode"], "any");
    assert_eq!(body["include_tags"], json!([]));
    assert_eq!(body["exclude_tags"], json!([]));
}

#[tokio::test]
async fn put_any_inclusion_round_trips() {
    let (reader, _guard) = reader("tag-filters-any").await;
    let tag = reader.create_tag("Filter One").await;

    let (status, body) = reader
        .put_filters(json!({
            "include_mode": "any",
            "include_tag_ids": [tag],
            "exclude_tag_ids": []
        }))
        .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["active"], true);
    assert_eq!(body["include_mode"], "any");
    assert_eq!(body["include_tags"].as_array().unwrap().len(), 1);
    assert_eq!(body["include_tags"][0]["id"], tag);
    assert_eq!(body["exclude_tags"], json!([]));

    // The stored setting is what a later GET returns.
    let (status, body) = reader.get_filters().await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["active"], true);
    assert_eq!(body["include_mode"], "any");
    assert_eq!(body["include_tags"][0]["id"], tag);
    assert_eq!(body["exclude_tags"], json!([]));
}

#[tokio::test]
async fn put_all_inclusion_and_exclusion_round_trip() {
    let (reader, _guard) = reader("tag-filters-all").await;
    let include_tag = reader.create_tag("All Include").await;
    let exclude_tag = reader.create_tag("All Exclude").await;

    let (status, body) = reader
        .put_filters(json!({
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
    let (owner, owner_guard) = reader("tag-filters-owner").await;
    let tag = owner.create_tag("Owner Only").await;
    let (status, _) = owner
        .put_filters(json!({
            "include_mode": "any",
            "include_tag_ids": [tag],
            "exclude_tag_ids": []
        }))
        .await;
    assert_eq!(status, StatusCode::OK);

    // A second reader on the same database sees the neutral state and the
    // owner's private tag is not visible, so it cannot be referenced.
    let other = add_reader(&owner.state).await;
    assert_ne!(owner.user_id, other.user_id);

    let (status, body) = other.get_filters().await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["active"], false);
    assert_eq!(body["include_tags"], json!([]));
    assert_eq!(body["exclude_tags"], json!([]));

    let (status, _) = other
        .put_filters(json!({
            "include_mode": "any",
            "include_tag_ids": [tag],
            "exclude_tag_ids": []
        }))
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    drop(owner_guard);
}

#[tokio::test]
async fn invalid_mode_bounds_duplicates_unavailable_tags_are_rejected() {
    let (reader, _guard) = reader("tag-filters-invalid").await;
    let tag = reader.create_tag("Reject").await;
    for body in [
        json!({"include_mode": "some", "include_tag_ids": [tag], "exclude_tag_ids": []}),
        json!({"include_mode": "any", "include_tag_ids": [tag, tag], "exclude_tag_ids": []}),
        json!({"include_mode": "any", "include_tag_ids": [0], "exclude_tag_ids": []}),
        json!({"include_mode": "any", "include_tag_ids": [tag], "exclude_tag_ids": [i32::MAX]}),
        json!({"include_mode": "any", "include_tag_ids": (1..=101).collect::<Vec<i32>>(), "exclude_tag_ids": []}),
    ] {
        let (status, response) = reader.put_filters(body).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{response:?}");
    }
}
