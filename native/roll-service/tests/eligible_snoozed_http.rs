#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #7906: active durable snoozes exclude from eligible-issue-ids and rotate its ETag.
use axum::{
    body::{to_bytes, Body},
    http::{header, HeaderValue, Request, StatusCode},
};
use comicpile_roll_service::{config::Config, router, test_support, AppState};
use serde_json::Value;
use std::sync::Arc;
use tower::ServiceExt;

async fn eligible(
    state: &Arc<AppState>,
    token: &str,
    query: &str,
    etag: Option<&HeaderValue>,
) -> (StatusCode, Option<HeaderValue>, Value) {
    let uri = if query.is_empty() {
        "/api/v2/roll/eligible-issue-ids".to_string()
    } else {
        format!("/api/v2/roll/eligible-issue-ids?{query}")
    };
    let mut builder = Request::builder()
        .method("GET")
        .uri(uri)
        .header(header::AUTHORIZATION, format!("Bearer {token}"));
    if let Some(etag) = etag {
        builder = builder.header(header::IF_NONE_MATCH, etag);
    }
    let response = router(state.clone())
        .oneshot(builder.body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
    let body = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, headers.get(header::ETAG).cloned(), body)
}

fn thread_ids(body: &Value) -> Vec<i32> {
    body["thread_ids"]
        .as_array()
        .expect("thread_ids array")
        .iter()
        .map(|value| value.as_i64().expect("integer thread id") as i32)
        .collect()
}

#[tokio::test]
async fn active_rows_exclude_and_rotate_the_etag_until_expiry() {
    let url = test_support::database_url().await;
    let state = Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some("synthetic-eligible-snooze-secret".into()),
            "RUST_ROLL_POOL_SIZE" => Some("4".into()),
            "RUST_ROLL_POOL_TIMEOUT_MS" => Some("10000".into()),
            "RUST_ROLL_REQUEST_TIMEOUT_MS" => Some("30000".into()),
            _ => None,
        })
        .unwrap(),
    ));
    let _guard = test_support::reset_for_test(&state).await;
    let (token, _csrf, user) =
        test_support::seeded_user::seed_user(&state, "eligible-snooze").await;
    let client = state.pool.get().await.unwrap();
    let mut threads = Vec::new();
    for position in 1..=3_i32 {
        let thread: i32 = client
            .query_one(
                "INSERT INTO threads
                    (user_id, title, issues_remaining, queue_position,
                     total_issues, reading_progress, status, is_blocked)
                 VALUES ($1, $2, 1, $3, 1, '0%', 'active', false) RETURNING id",
                &[&user, &format!("Series {position}"), &position],
            )
            .await
            .unwrap()
            .get(0);
        let issue: i32 = client
            .query_one(
                "INSERT INTO issues (thread_id, position, status, issue_number, created_at)
                 VALUES ($1, 1, 'unread', '1', now()) RETURNING id",
                &[&thread],
            )
            .await
            .unwrap()
            .get(0);
        client
            .execute(
                "UPDATE threads SET next_unread_issue_id = $1 WHERE id = $2",
                &[&issue, &thread],
            )
            .await
            .unwrap();
        threads.push(thread);
    }
    let (a, b, c) = (threads[0], threads[1], threads[2]);

    let (status, etag_without, body) = eligible(&state, &token, "", None).await;
    assert_eq!(status, StatusCode::OK, "initial eligible: {body}");
    let etag_without = etag_without.expect("initial ETag");
    assert_eq!(thread_ids(&body), vec![a, b, c]);

    client
        .execute(
            "INSERT INTO thread_snoozes (user_id, thread_id, snoozed_until)
             VALUES ($1, $2, now() + interval '1 hour')",
            &[&user, &a],
        )
        .await
        .unwrap();

    // The stale validator from before the row existed must not answer 304.
    let (status, etag_with, body) = eligible(&state, &token, "", Some(&etag_without)).await;
    assert_eq!(status, StatusCode::OK, "active snooze eligible: {body}");
    let etag_with = etag_with.expect("active-snooze ETag");
    assert_ne!(etag_with, etag_without, "active snooze rotates the ETag");
    assert_eq!(thread_ids(&body), vec![b, c], "active row hides its thread");

    client
        .execute(
            "UPDATE thread_snoozes SET snoozed_until = now() - interval '1 second'
             WHERE user_id = $1 AND thread_id = $2",
            &[&user, &a],
        )
        .await
        .unwrap();

    let (status, etag_expired, body) = eligible(&state, &token, "", Some(&etag_with)).await;
    assert_eq!(status, StatusCode::OK, "expired snooze eligible: {body}");
    let etag_expired = etag_expired.expect("expired-snooze ETag");
    assert_ne!(etag_expired, etag_with, "expiry rotates the ETag back");
    assert_eq!(thread_ids(&body), vec![a, b, c], "expired row is back");
    assert_eq!(
        etag_expired, etag_without,
        "same active set restores the ETag"
    );

    let (status, etag_client, body) = eligible(&state, &token, &format!("snoozed={b}"), None).await;
    assert_eq!(status, StatusCode::OK, "client snooze eligible: {body}");
    assert_ne!(
        etag_client.expect("client-snooze ETag"),
        etag_expired,
        "client id still rotates the ETag"
    );
    assert_eq!(
        thread_ids(&body),
        vec![a, c],
        "a client-supplied id still excludes"
    );
}
