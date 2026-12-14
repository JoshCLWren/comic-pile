//! Queue-entry ordering fixtures for the two-router queue-entry ingress
//! regression, split from `ingress_queue` so test binaries that never seed
//! eligible queue entries do not carry dead helpers.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::{ingress_queue_support::call_app, ingress_support::TEST_ROLL_STATE};
use axum::{
    body::Body,
    http::{header, Request, StatusCode},
};
use serde_json::Value;

pub fn assert_not_path_extraction_500(status: StatusCode, body: &str) {
    assert!(
        !(status == StatusCode::INTERNAL_SERVER_ERROR
            && body.contains("Wrong number of path arguments")),
        "numeric queue-entry ids must not fail Path extraction: {body}"
    );
}

/// Seed active threads on the canonical schema, each with one unread issue
/// so the evaluator offers it.
pub async fn seed_eligible_threads(user_id: i32, rows: &[(i32, i32)]) {
    let connection = TEST_ROLL_STATE
        .try_with(Clone::clone)
        .expect("test state")
        .pool
        .get()
        .await
        .expect("seed connection");
    for (id, position) in rows {
        connection
            .execute(
                "INSERT INTO threads (id, user_id, title, format, issues_remaining, status, \
                 queue_position) VALUES ($1, $2, $3, 'Comic', 1, 'active', $4)",
                &[id, &user_id, &format!("Thread {id}"), position],
            )
            .await
            .expect("seed thread");
        let issue_id = 100_000 + id;
        connection
            .execute(
                "INSERT INTO issues (id, thread_id, position, status, issue_number, created_at) \
                 VALUES ($1, $2, 1, 'unread', '1', now())",
                &[&issue_id, id],
            )
            .await
            .expect("seed unread issue");
        connection
            .execute(
                "UPDATE threads SET next_unread_issue_id = $1 WHERE id = $2",
                &[&issue_id, id],
            )
            .await
            .expect("link unread issue");
    }
}

pub async fn stored_order(user_id: i32) -> Vec<i32> {
    let connection = TEST_ROLL_STATE
        .try_with(Clone::clone)
        .expect("test state")
        .pool
        .get()
        .await
        .expect("order connection");
    connection
        .query(
            "SELECT id FROM threads WHERE user_id = $1 AND status = 'active' \
             AND queue_position >= 1 ORDER BY queue_position, id",
            &[&user_id],
        )
        .await
        .expect("read order")
        .iter()
        .map(|row| row.get(0))
        .collect()
}

pub async fn queue_request(
    method: &str,
    thread_id: i32,
    access: &str,
    csrf: &str,
    body: Option<Value>,
) -> (StatusCode, Value, String) {
    let mut builder = Request::builder()
        .method(method)
        .uri(format!("/api/v2/queue-entries/{thread_id}"))
        .header(header::AUTHORIZATION, format!("Bearer {access}"))
        .header(header::COOKIE, format!("csrf_token={csrf}"))
        .header("x-csrf-token", csrf);
    if body.is_some() {
        builder = builder.header(header::CONTENT_TYPE, "application/json");
    }
    let (status, json, _, text) = call_app(
        builder
            .body(match body {
                Some(payload) => Body::from(payload.to_string()),
                None => Body::empty(),
            })
            .expect("queue request"),
    )
    .await;
    assert_not_path_extraction_500(status, &text);
    (status, json, text)
}
