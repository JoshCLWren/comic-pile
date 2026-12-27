#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #7904: durable snoozes leave the pool through the mounted unsnooze and reset routes.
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
    user_id: i32,
    token: String,
    csrf: String,
    _guard: tokio::sync::MutexGuard<'static, ()>,
}

async fn reader_with_series(count: i32) -> (Reader, Vec<i32>) {
    let url = test_support::database_url().await;
    let state = Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some("synthetic-snooze-clear-secret".into()),
            "RUST_ROLL_POOL_SIZE" => Some("4".into()),
            "RUST_ROLL_POOL_TIMEOUT_MS" => Some("10000".into()),
            "RUST_ROLL_REQUEST_TIMEOUT_MS" => Some("30000".into()),
            _ => None,
        })
        .unwrap(),
    ));
    let guard = test_support::reset_for_test(&state).await;
    let username = format!("snooze-clear-{}", std::process::id());
    let (token, csrf, user_id) = test_support::seeded_user::seed_user(&state, &username).await;
    let client = state.pool.get().await.unwrap();
    let mut threads = Vec::new();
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
        threads.push(thread_id);
    }
    drop(client);
    (
        Reader {
            state,
            user_id,
            token,
            csrf,
            _guard: guard,
        },
        threads,
    )
}

async fn send(
    state: &Arc<AppState>,
    token: &str,
    csrf: &str,
    path: &str,
    body: Value,
) -> (StatusCode, Value) {
    let request = Request::builder()
        .method("POST")
        .uri(path)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header("x-csrf-token", csrf)
        .header(header::COOKIE, format!("csrf_token={csrf}"))
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body.to_string()))
        .unwrap();
    let response = router(state.clone()).oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

#[tokio::test]
async fn unsnooze_and_reset_clear_only_the_authenticated_readers_snoozes() {
    let (reader, threads) = reader_with_series(3).await;
    let client = reader.state.pool.get().await.unwrap();
    let other_user: i32 = client
        .query_one(
            "INSERT INTO users (username, email, password_hash, is_admin, created_at)
             VALUES ('snooze-clear-other', 'snooze-clear-other@example.com', 'x', false, NOW())
             RETURNING id",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    let other_thread: i32 = client
        .query_one(
            "INSERT INTO threads (user_id, title, issues_remaining, queue_position,
                                  total_issues, reading_progress, status, is_blocked)
             VALUES ($1, 'Other', 1, 1, 1, '0%', 'active', false) RETURNING id",
            &[&other_user],
        )
        .await
        .unwrap()
        .get(0);
    for (user, thread) in threads
        .iter()
        .copied()
        .map(|id| (reader.user_id, id))
        .chain([(other_user, other_thread)])
    {
        client
            .execute(
                "INSERT INTO thread_snoozes (user_id, thread_id, snoozed_until)
             VALUES ($1, $2, now() + interval '1 day')",
                &[&user, &thread],
            )
            .await
            .unwrap();
    }
    drop(client);

    for _ in 0..2 {
        let (status, body) = send(
            &reader.state,
            &reader.token,
            &reader.csrf,
            "/api/v2/roll/unsnooze",
            json!({"thread_id": threads[0]}),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "unsnooze: {body}");
        assert_eq!(snoozed_threads(&reader, reader.user_id).await, threads[1..]);
        assert_eq!(
            snoozed_threads(&reader, other_user).await,
            vec![other_thread]
        );
    }

    let key = "snooze-clear-reset-0123456789";
    let (status, body) = send(
        &reader.state,
        &reader.token,
        &reader.csrf,
        "/api/v2/roll/reset",
        json!({"idempotency_key": key}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "reset: {body}");
    assert_eq!(body["replayed"], false);
    assert!(snoozed_threads(&reader, reader.user_id).await.is_empty());
    assert_eq!(
        snoozed_threads(&reader, other_user).await,
        vec![other_thread]
    );

    // A replay of a lost response must not erase a later snooze.
    let client = reader.state.pool.get().await.unwrap();
    client
        .execute(
            "INSERT INTO thread_snoozes (user_id, thread_id, snoozed_until)
         VALUES ($1, $2, now() + interval '1 day')",
            &[&reader.user_id, &threads[0]],
        )
        .await
        .unwrap();
    drop(client);
    let (status, body) = send(
        &reader.state,
        &reader.token,
        &reader.csrf,
        "/api/v2/roll/reset",
        json!({"idempotency_key": key}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "reset replay: {body}");
    assert_eq!(body["replayed"], true);
    assert_eq!(
        snoozed_threads(&reader, reader.user_id).await,
        vec![threads[0]]
    );
    assert_eq!(
        snoozed_threads(&reader, other_user).await,
        vec![other_thread]
    );
}

/// Rating a comic after an unsnooze must not bring the deleted snooze row
/// back: the tester saw the snoozed count go 14, 13 after an unsnooze, then 14
/// again after a rating with no new snooze. The reported flow rated the Roll
/// offer, so this rolls after the unsnooze and rates with `source: "roll_offer"`.
#[tokio::test]
async fn rating_after_unsnooze_keeps_the_snooze_removed() {
    let (reader, threads) = reader_with_series(2).await;
    let client = reader.state.pool.get().await.unwrap();
    for thread in &threads {
        client
            .execute(
                "INSERT INTO thread_snoozes (user_id, thread_id, snoozed_until)
                 VALUES ($1, $2, now() + interval '1 day')",
                &[&reader.user_id, thread],
            )
            .await
            .unwrap();
    }
    drop(client);

    let (status, body) = send(
        &reader.state,
        &reader.token,
        &reader.csrf,
        "/api/v2/roll/unsnooze",
        json!({"thread_id": threads[0]}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "unsnooze: {body}");
    assert_eq!(snoozed_threads(&reader, reader.user_id).await, threads[1..]);

    let (status, offer) = send(
        &reader.state,
        &reader.token,
        &reader.csrf,
        "/api/v2/roll/offer",
        json!({
            "timezone": "America/Chicago",
            "snoozed_thread_ids": [],
            "idempotency_key": "snooze-clear-roll-0123456789",
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "roll offer: {offer}");
    let issue_id = offer["issue_id"]
        .as_i64()
        .expect("roll offer should name an issue") as i32;

    let rate_request = Request::builder()
        .method("PATCH")
        .uri(format!("/api/v2/issues/{issue_id}"))
        .header(header::AUTHORIZATION, format!("Bearer {}", reader.token))
        .header("x-csrf-token", &reader.csrf)
        .header(header::COOKIE, format!("csrf_token={}", reader.csrf))
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(
            json!({
                "status": "read",
                "rating": 4.0,
                "source": "roll_offer",
                "idempotency_key": "snooze-clear-rate-0123456789",
            })
            .to_string(),
        ))
        .unwrap();
    let response = router(reader.state.clone())
        .oneshot(rate_request)
        .await
        .unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
    assert_eq!(
        status,
        StatusCode::OK,
        "rate: {}",
        String::from_utf8_lossy(&bytes)
    );
    assert_eq!(
        snoozed_threads(&reader, reader.user_id).await,
        threads[1..],
        "a roll-offer rating leaves the unsnoozed row deleted and keeps the other snooze"
    );
}

async fn snoozed_threads(reader: &Reader, user_id: i32) -> Vec<i32> {
    reader
        .state
        .pool
        .get()
        .await
        .unwrap()
        .query(
            "SELECT thread_id FROM thread_snoozes WHERE user_id = $1 ORDER BY thread_id",
            &[&user_id],
        )
        .await
        .unwrap()
        .into_iter()
        .map(|row| row.get(0))
        .collect()
}
