#![allow(clippy::unwrap_used, clippy::expect_used)]
#![allow(dead_code)]
//! Shared owner-isolated fixture for #5962 persistent Roll tag-filter tests.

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
static NEXT_OFFER_KEY: AtomicUsize = AtomicUsize::new(1);

pub fn offer_key() -> String {
    format!(
        "roll-offer-{:032x}",
        ((std::process::id() as u128) << 64)
            | NEXT_OFFER_KEY.fetch_add(1, Ordering::Relaxed) as u128
    )
}

pub struct Reader {
    pub state: Arc<AppState>,
    token: String,
    csrf: String,
    pub user_id: i32,
    _guard: Option<tokio::sync::MutexGuard<'static, ()>>,
}

impl Reader {
    pub async fn send(&self, method: &str, path: &str, body: Option<Value>) -> (StatusCode, Value) {
        let builder = Request::builder()
            .method(method)
            .uri(path)
            .header(header::AUTHORIZATION, format!("Bearer {}", self.token))
            .header("x-csrf-token", &self.csrf)
            .header(header::COOKIE, format!("csrf_token={}", self.csrf));
        let request = match body {
            Some(body) => builder
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(body.to_string()))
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

    pub async fn create_tag(&self, name: &str) -> i32 {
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

    pub async fn assign(&self, tag_id: i32, target_type: &str, target_id: i32) {
        let (status, body) = self
            .send(
                "POST",
                &format!("/api/v2/tags/{tag_id}/assignments"),
                Some(json!({"target_type": target_type, "target_id": target_id})),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{body:?}");
    }

    pub async fn patch_filters(&self, body: Value) -> (StatusCode, Value) {
        self.send("PATCH", "/api/v2/roll/tagFilters", Some(body))
            .await
    }

    /// Detached credentials let sibling owners issue concurrent writes without
    /// moving this reader's test-database mutex guard into another task.
    pub fn detached_credentials(&self) -> (Arc<AppState>, String, String) {
        (self.state.clone(), self.token.clone(), self.csrf.clone())
    }

    pub async fn eligible(&self) -> Value {
        let (status, body) = self
            .send("GET", "/api/v2/roll/eligible-issue-ids", None)
            .await;
        assert_eq!(status, StatusCode::OK, "{body:?}");
        body
    }

    pub async fn initialize_session(&self) {
        let (status, body) = self
            .send(
                "POST",
                "/api/v2/readingSessions",
                Some(json!({"timezone": "UTC"})),
            )
            .await;
        assert!(status.is_success(), "readingSessions: {status} {body:?}");
    }

    pub async fn offer(&self) -> Value {
        self.initialize_session().await;
        let (status, body) = self
            .send(
                "POST",
                "/api/v2/roll/offer",
                Some(json!({
                    "timezone": "UTC",
                    "snoozed_thread_ids": [],
                    "idempotency_key": offer_key(),
                })),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{body:?}");
        body
    }

    pub async fn die(&self) -> i32 {
        let (status, body) = self.send("GET", "/api/v2/roll/die-state", None).await;
        assert_eq!(status, StatusCode::OK, "{body:?}");
        body["die"].as_i64().unwrap() as i32
    }
}

/// A reader with `count` active series, one unread issue each, in queue order.
pub async fn reader_with_series(count: i32) -> (Reader, Vec<(i32, i32)>) {
    let url = test_support::database_url().await;
    let state = Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some("synthetic-roll-tag-filters-secret".into()),
            "RUST_ROLL_POOL_SIZE" => Some("4".into()),
            _ => None,
        })
        .unwrap(),
    ));
    let guard = test_support::reset_for_test(&state).await;
    let (mut reader, series) = add_reader(&state, count).await;
    reader._guard = Some(guard);
    (reader, series)
}

/// Register another owner against an already-reset database, without
/// truncating the first owner's rows.
pub async fn add_reader(state: &Arc<AppState>, count: i32) -> (Reader, Vec<(i32, i32)>) {
    let username = format!(
        "tag-filter-{}-{}",
        std::process::id(),
        NEXT_TEST_CLIENT.fetch_add(1, Ordering::Relaxed)
    );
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
    let bytes = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap();
    let token = body["access_token"].as_str().unwrap().to_owned();
    let client = state.pool.get().await.unwrap();
    let user_id: i32 = client
        .query_one("SELECT id FROM users WHERE username = $1", &[&username])
        .await
        .unwrap()
        .get(0);
    let mut series = Vec::new();
    for position in 1..=count {
        let thread_id: i32 = client
            .query_one(
                "INSERT INTO threads
                    (user_id, title, issues_remaining, queue_position,
                     total_issues, reading_progress, status, is_blocked)
                 VALUES ($1, $2, 1, $3, 1, '0%', 'active', false)
                 RETURNING id",
                &[&user_id, &format!("Series {position}"), &position],
            )
            .await
            .unwrap()
            .get(0);
        let issue_id: i32 = client
            .query_one(
                "INSERT INTO issues (thread_id, position, status, issue_number, created_at)
                 VALUES ($1, 1, 'unread', '1', NOW()) RETURNING id",
                &[&thread_id],
            )
            .await
            .unwrap()
            .get(0);
        client
            .execute(
                "UPDATE threads SET next_unread_issue_id = $1 WHERE id = $2",
                &[&issue_id, &thread_id],
            )
            .await
            .unwrap();
        series.push((thread_id, issue_id));
    }
    drop(client);
    (
        Reader {
            state: state.clone(),
            token,
            csrf,
            user_id,
            _guard: None,
        },
        series,
    )
}

/// PATCH using detached credentials, for the concurrent sibling-writer test.
pub async fn patch_filters_from(
    state: Arc<AppState>,
    token: String,
    csrf: String,
    body: Value,
) -> (StatusCode, Value) {
    let request = Request::builder()
        .method("PATCH")
        .uri("/api/v2/roll/tagFilters")
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header("x-csrf-token", &csrf)
        .header(header::COOKIE, format!("csrf_token={csrf}"))
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body.to_string()))
        .unwrap();
    let response = router(state).oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

pub fn thread_ids(body: &Value) -> Vec<i32> {
    body["thread_ids"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item.as_i64().unwrap() as i32)
        .collect()
}
