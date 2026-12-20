#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #7528: the special faces switch over HTTP.
//!
//! Deep Cut and Finish Him! are off by default. The preferences route turns
//! them on and off, the eligible face plan follows the switch, and a stored
//! offer replays exactly as it was stored, whatever the switch says later.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{config::Config, router, test_support, AppState};
use serde_json::{json, Value};
use std::sync::Arc;
use tower::ServiceExt;

struct Reader {
    state: Arc<AppState>,
    token: String,
    csrf: String,
    _guard: tokio::sync::MutexGuard<'static, ()>,
}

/// One reader with `count` unstarted series on the queue, each with one issue.
async fn reader_with_series(count: i32) -> Reader {
    let url = test_support::database_url().await;
    let state = Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some("synthetic-special-faces-secret".into()),
            "RUST_ROLL_POOL_SIZE" => Some("4".into()),
            // Fixture-only budget: register hashes a password in a debug build.
            "RUST_ROLL_POOL_TIMEOUT_MS" => Some("10000".into()),
            "RUST_ROLL_REQUEST_TIMEOUT_MS" => Some("30000".into()),
            _ => None,
        })
        .unwrap(),
    ));
    let guard = test_support::reset_for_test(&state).await;
    let username = format!("special-{}", std::process::id());
    let (token, csrf, user_id) = test_support::seeded_user::seed_user(&state, &username).await;
    let client = state.pool.get().await.unwrap();
    for position in 1..=count {
        let thread_id: i32 = client
            .query_one(
                "INSERT INTO threads
                    (user_id, title, issues_remaining, queue_position,
                     total_issues, reading_progress, status, is_blocked)
                 VALUES ($1, $2, 3, $3, 3, '0%', 'active', false)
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
    }
    drop(client);
    Reader {
        state,
        token,
        csrf,
        _guard: guard,
    }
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

    async fn preferences(&self) -> Value {
        let (status, body) = self.send("GET", "/api/v2/users/me/preferences", None).await;
        assert_eq!(status, StatusCode::OK, "preferences: {body}");
        body
    }

    async fn patch(&self, body: Value) -> (StatusCode, Value) {
        self.send("PATCH", "/api/v2/users/me/preferences", Some(body))
            .await
    }

    async fn switch(&self, on: bool) {
        let (status, body) = self.patch(json!({"special_faces_enabled": on})).await;
        assert_eq!(status, StatusCode::OK, "patch: {body}");
        assert_eq!(body["special_faces_enabled"], on);
    }

    async fn plan_kinds(&self) -> Vec<String> {
        let (status, body) = self
            .send("GET", "/api/v2/roll/eligible-issue-ids?snoozed=", None)
            .await;
        assert_eq!(status, StatusCode::OK, "eligible: {body}");
        body["face_plan"]["faces"]
            .as_array()
            .expect("faces array")
            .iter()
            .map(|face| face["kind"].as_str().unwrap().to_string())
            .collect()
    }

    async fn offer(&self, idempotency_key: &str) -> Value {
        let (status, body) = self
            .send(
                "POST",
                "/api/v2/roll/offer",
                Some(json!({
                    "timezone": "America/Chicago",
                    "snoozed_thread_ids": [],
                    "idempotency_key": idempotency_key,
                })),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "offer: {body}");
        body
    }

    async fn manual(&self, die: i32) {
        let (status, body) = self
            .send(
                "POST",
                "/api/v2/roll/dice-command",
                Some(json!({
                    "kind": "manual_select",
                    "die": die,
                    "idempotency_key": format!("roll-manual-{}-{die}", std::process::id()),
                })),
            )
            .await;
        assert!(status.is_success(), "manual {die}: {status} {body}");
    }
}

fn count(kinds: &[String], kind: &str) -> usize {
    kinds.iter().filter(|k| k.as_str() == kind).count()
}

fn special(kinds: &[String]) -> usize {
    count(kinds, "deep_cut") + count(kinds, "finish_him")
}

fn key(name: &str) -> String {
    format!("roll-special-{name}-{:024x}", std::process::id())
}

#[tokio::test]
async fn the_plan_follows_the_switch_and_stored_offers_replay_unchanged() {
    let reader = reader_with_series(16).await;
    reader.manual(20).await;

    // Default: off, no row needed, comic and Roll Again faces only.
    assert_eq!(reader.preferences().await["special_faces_enabled"], false);
    let off = reader.plan_kinds().await;
    assert_eq!(off.len(), 20);
    assert_eq!(special(&off), 0, "no symbol face is sent: {off:?}");
    assert_eq!(count(&off, "comic"), 16);
    assert_eq!(count(&off, "roll_again"), 4);
    let first_key = key("off");
    let stored_off = reader.offer(&first_key).await;

    // On: today's plan, with the Deep Cut face back on face 17.
    reader.switch(true).await;
    let on = reader.plan_kinds().await;
    assert_eq!(on[16], "deep_cut", "{on:?}");
    assert_eq!(count(&on, "comic"), 16);
    // A stored offer replays exactly as stored after the switch turns on.
    assert_eq!(reader.offer(&first_key).await, stored_off);
    let second_key = key("on");
    let stored_on = reader.offer(&second_key).await;

    // Off again: the plan drops the symbol faces, and the offer stored while
    // the switch was on still replays exactly.
    reader.switch(false).await;
    assert_eq!(special(&reader.plan_kinds().await), 0);
    assert_eq!(reader.offer(&second_key).await, stored_on);
    assert_eq!(reader.preferences().await["special_faces_enabled"], false);
}

#[tokio::test]
async fn the_switch_accepts_only_a_json_boolean() {
    let reader = reader_with_series(2).await;
    for bad in [json!("true"), json!(1), json!({"on": true})] {
        let (status, body) = reader.patch(json!({"special_faces_enabled": bad})).await;
        assert_eq!(
            status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{bad} must be refused: {body}"
        );
    }
    assert_eq!(reader.preferences().await["special_faces_enabled"], false);
    reader.switch(true).await;
    assert_eq!(reader.preferences().await["special_faces_enabled"], true);
}
