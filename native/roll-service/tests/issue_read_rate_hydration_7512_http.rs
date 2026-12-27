#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #7512: the PATCH /api/v2/issues/{issue_id} response carries the updated
//! issue card, the Roll die-state, the last-read record and the pool version,
//! and each equals a fresh GET after the same write.
//!
//! Requires `RUST_ROLL_TEST_DATABASE_URL` and hard-fails without it.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{config::Config, router, test_support, AppState};
use serde_json::{json, Value};
use std::sync::Arc;
use tower::ServiceExt;

fn unique_suffix() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos()
}

async fn send(state: &Arc<AppState>, request: Request<Body>) -> (StatusCode, Value) {
    let response = router(state.clone()).oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

fn authed(method: &str, path: &str, token: &str, csrf: &str, body: Option<Value>) -> Request<Body> {
    let builder = Request::builder()
        .method(method)
        .uri(path)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header("x-csrf-token", csrf)
        .header(header::COOKIE, format!("csrf_token={csrf}"));
    if let Some(body) = body {
        builder
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .unwrap()
    } else {
        builder.body(Body::empty()).unwrap()
    }
}

struct Fixture {
    state: Arc<AppState>,
    token: String,
    csrf: String,
    thread_id: i32,
    issue_id: i32,
    _guard: tokio::sync::MutexGuard<'static, ()>,
}

impl Fixture {
    async fn new(prefix: &str) -> Self {
        let url = test_support::database_url().await;
        let state = Arc::new(
            AppState::new(
                Config::from_lookup(|key| match key {
                    "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
                    "RUST_ROLL_JWT_SECRET" => Some("synthetic-7512-hydration-secret".into()),
                    "RUST_ROLL_POOL_SIZE" => Some("4".into()),
                    "RUST_ROLL_POOL_TIMEOUT_MS" => Some("10000".into()),
                    "RUST_ROLL_REQUEST_TIMEOUT_MS" => Some("30000".into()),
                    _ => None,
                })
                .unwrap(),
            )
            .unwrap(),
        );
        let guard = test_support::reset_for_test(&state).await;
        let username = format!("{prefix}-{}-{}", std::process::id(), unique_suffix());
        let (token, csrf, user_id) = test_support::seeded_user::seed_user(&state, &username).await;
        let conn = state.pool.get().await.unwrap();
        let thread_id: i32 = conn
            .query_one(
                "INSERT INTO threads (title, issues_remaining, queue_position, status, user_id,
                                      total_issues, reading_progress)
                 VALUES ('Hydration Saga', 1, 1, 'active', $1, 1, '0/1') RETURNING id",
                &[&user_id],
            )
            .await
            .unwrap()
            .get(0);
        let issue_id: i32 = conn
            .query_one(
                "INSERT INTO issues (thread_id, issue_number, status, created_at, position)
                 VALUES ($1, '1', 'unread', NOW(), 1) RETURNING id",
                &[&thread_id],
            )
            .await
            .unwrap()
            .get(0);
        conn.execute(
            "UPDATE threads SET next_unread_issue_id = $2 WHERE id = $1",
            &[&thread_id, &issue_id],
        )
        .await
        .unwrap();
        drop(conn);
        Self {
            state,
            token,
            csrf,
            thread_id,
            issue_id,
            _guard: guard,
        }
    }

    async fn fresh_views(&self) -> (Value, Value) {
        let (die_status, die_state) = send(
            &self.state,
            authed(
                "GET",
                "/api/v2/roll/die-state",
                &self.token,
                &self.csrf,
                None,
            ),
        )
        .await;
        assert_eq!(die_status, StatusCode::OK, "{die_state}");
        let (cards_status, cards) = send(
            &self.state,
            authed(
                "POST",
                "/api/v2/issues/cards",
                &self.token,
                &self.csrf,
                Some(json!({ "issue_ids": [self.issue_id] })),
            ),
        )
        .await;
        assert_eq!(cards_status, StatusCode::OK, "{cards}");
        (die_state, cards)
    }

    async fn assert_hydrated(&self, response: &Value) {
        let (die_state, cards) = self.fresh_views().await;
        let card = &cards["items"][0];

        // Updated issue card equals a fresh POST /api/v2/issues/cards read.
        assert_eq!(response["issue"], *card, "issue card equals fresh GET");
        assert_eq!(card["status"], "read");

        // Die state equals a fresh GET /api/v2/roll/die-state read.
        assert_eq!(
            response["die_state"], die_state,
            "die_state equals fresh GET"
        );

        // Pool version equals the version a fresh eligible-pool GET reports.
        let (pool_status, pool) = send(
            &self.state,
            authed(
                "GET",
                "/api/v2/roll/eligible-issue-ids",
                &self.token,
                &self.csrf,
                None,
            ),
        )
        .await;
        assert_eq!(pool_status, StatusCode::OK, "{pool}");
        assert_eq!(
            response["pool_version"], pool["pool_version"],
            "pool_version equals fresh GET"
        );

        // Last read matches the fresh card and the thread it belongs to.
        let last_read = &response["last_read"];
        assert_eq!(last_read["issue_id"], card["issue_id"]);
        assert_eq!(last_read["issue_number"], card["issue_number"]);
        assert_eq!(last_read["thread_id"], card["thread_id"]);
        assert_eq!(last_read["thread_title"], card["thread_title"]);
        assert_eq!(last_read["read_at"], card["read_at"]);
        assert!(last_read["read_at"].is_string(), "read_at is recorded");
        assert_eq!(card["thread_id"], json!(self.thread_id));
        assert_eq!(card["issue_id"], json!(self.issue_id));
        assert_eq!(response["thread"]["thread_id"], json!(self.thread_id));
    }
}

#[tokio::test]
async fn rating_save_response_carries_resources_equal_to_fresh_gets() {
    let fixture = Fixture::new("rate-7512").await;
    let path = format!("/api/v2/issues/{}", fixture.issue_id);
    let body = json!({
        "status": "read",
        "rating": 4.0,
        "source": "roll_offer",
        "idempotency_key": "hydration-7512-rate-0001"
    });
    let (status, response) = send(
        &fixture.state,
        authed("PATCH", &path, &fixture.token, &fixture.csrf, Some(body)),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{response}");
    assert_eq!(response["final_rating"], 4.0);
    assert!(response["die_state"].is_object(), "die_state is carried");
    assert!(
        response["pool_version"].is_number(),
        "pool_version is carried"
    );
    assert!(response["last_read"].is_object(), "last_read is carried");
    fixture.assert_hydrated(&response).await;
}

#[tokio::test]
async fn mark_read_response_carries_resources_equal_to_fresh_gets() {
    let fixture = Fixture::new("read-7512").await;
    let path = format!("/api/v2/issues/{}", fixture.issue_id);
    let body = json!({
        "status": "read",
        "source": "direct",
        "idempotency_key": "hydration-7512-read-0001"
    });
    let (status, response) = send(
        &fixture.state,
        authed("PATCH", &path, &fixture.token, &fixture.csrf, Some(body)),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{response}");
    assert!(response["die_state"].is_object(), "die_state is carried");
    assert!(
        response["pool_version"].is_number(),
        "pool_version is carried"
    );
    assert!(response["last_read"].is_object(), "last_read is carried");
    fixture.assert_hydrated(&response).await;
}

#[tokio::test]
async fn rerating_an_already_read_issue_omits_last_read() {
    let fixture = Fixture::new("rerate-7512").await;
    let path = format!("/api/v2/issues/{}", fixture.issue_id);
    let read = json!({
        "status": "read",
        "source": "direct",
        "idempotency_key": "hydration-7512-rerate-read-0001"
    });
    let (read_status, read_response) = send(
        &fixture.state,
        authed("PATCH", &path, &fixture.token, &fixture.csrf, Some(read)),
    )
    .await;
    assert_eq!(read_status, StatusCode::OK, "{read_response}");
    assert!(
        read_response["last_read"].is_object(),
        "the read save carries last_read"
    );

    let rerate = json!({
        "rating": 2.0,
        "source": "direct",
        "idempotency_key": "hydration-7512-rerate-old-0001"
    });
    let (status, response) = send(
        &fixture.state,
        authed("PATCH", &path, &fixture.token, &fixture.csrf, Some(rerate)),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{response}");
    assert_eq!(response["read_event_created"], false);
    assert_eq!(response["rating_event_created"], true);
    assert_eq!(response["final_rating"], 2.0);
    assert!(
        response.get("last_read").is_none(),
        "a rating correction that did not read the issue must not replace last_read"
    );
    let (_, cards) = fixture.fresh_views().await;
    assert_eq!(response["issue"], cards["items"][0]);
}
