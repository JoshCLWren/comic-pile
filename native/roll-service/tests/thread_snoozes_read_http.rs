#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #7905: active durable snoozes augment the browser's exclusion hint.
use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{config::Config, router, test_support, AppState};
use serde_json::{json, Value};
use std::sync::Arc;
use tower::ServiceExt;

async fn offer(
    state: &Arc<AppState>,
    token: &str,
    csrf: &str,
    snoozed: &[i32],
    key: &str,
) -> (StatusCode, Value) {
    let request = Request::builder()
        .method("POST")
        .uri("/api/v2/roll/offer")
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header("x-csrf-token", csrf)
        .header(header::COOKIE, format!("csrf_token={csrf}"))
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(
            json!({"snoozed_thread_ids": snoozed, "idempotency_key": key}).to_string(),
        ))
        .unwrap();
    let response = router(state.clone()).oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap();
    (status, body)
}

fn offered_thread((status, body): (StatusCode, Value)) -> i32 {
    assert_eq!(status, StatusCode::OK, "offer: {body}");
    i32::try_from(body["thread_id"].as_i64().unwrap()).unwrap()
}

#[tokio::test]
async fn active_stored_snoozes_and_cookie_ids_exclude_until_expiry() {
    let url = test_support::database_url().await;
    let state = Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some("synthetic-snooze-read-secret".into()),
            "RUST_ROLL_POOL_SIZE" => Some("4".into()),
            "RUST_ROLL_POOL_TIMEOUT_MS" => Some("10000".into()),
            "RUST_ROLL_REQUEST_TIMEOUT_MS" => Some("30000".into()),
            _ => None,
        })
        .unwrap(),
    ));
    let _guard = test_support::reset_for_test(&state).await;
    let (token, csrf, user) = test_support::seeded_user::seed_user(&state, "snooze-read").await;
    let client = state.pool.get().await.unwrap();
    let mut threads = Vec::new();
    for position in 1..=2_i32 {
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
    let (a, b) = (threads[0], threads[1]);
    client
        .execute(
            "INSERT INTO thread_snoozes (user_id, thread_id, snoozed_until)
             VALUES ($1, $2, now() + interval '1 hour'),
                    ($1, $3, now() + interval '1 hour')",
            &[&user, &a, &b],
        )
        .await
        .unwrap();
    drop(client);
    let key = |step: u8| format!("snooze-read-{step}-{:032x}", std::process::id());

    // With both rows active, the old cookie-only code always produced an
    // offer, so this assertion fails deterministically before the fix.
    let (status, body) = offer(&state, &token, &csrf, &[], &key(0)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "all snoozed: {body}");

    let client = state.pool.get().await.unwrap();
    client
        .execute(
            "UPDATE thread_snoozes SET snoozed_until = now() - interval '1 second'
         WHERE user_id = $1 AND thread_id = $2",
            &[&user, &b],
        )
        .await
        .unwrap();
    drop(client);
    // Only B can win; no probabilistic repetition or sleeping through expiry.
    assert_eq!(
        offered_thread(offer(&state, &token, &csrf, &[], &key(1)).await),
        b
    );

    let client = state.pool.get().await.unwrap();
    client
        .execute(
            "UPDATE thread_snoozes SET snoozed_until = now() - interval '1 second'
             WHERE user_id = $1 AND thread_id = $2",
            &[&user, &a],
        )
        .await
        .unwrap();
    client
        .execute(
            "UPDATE thread_snoozes SET snoozed_until = now() + interval '1 hour'
             WHERE user_id = $1 AND thread_id = $2",
            &[&user, &b],
        )
        .await
        .unwrap();
    drop(client);
    // The same expired row still exists, but A is eligible again.
    assert_eq!(
        offered_thread(offer(&state, &token, &csrf, &[], &key(2)).await),
        a
    );

    let client = state.pool.get().await.unwrap();
    client
        .execute(
            "UPDATE thread_snoozes SET snoozed_until = now() - interval '1 second'
             WHERE user_id = $1",
            &[&user],
        )
        .await
        .unwrap();
    drop(client);
    // With both durable rows expired, the existing browser hint still matters.
    assert_eq!(
        offered_thread(offer(&state, &token, &csrf, &[a], &key(3)).await),
        b
    );
}
