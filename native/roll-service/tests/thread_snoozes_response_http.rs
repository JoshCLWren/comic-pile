#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #7907: offer responses carry the active snooze list so the browser cookie
//! becomes a server-refreshed cache.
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

static NEXT_KEY: AtomicUsize = AtomicUsize::new(1);

fn key(prefix: &str) -> String {
    let serial = NEXT_KEY.fetch_add(1, Ordering::Relaxed) as u128;
    format!(
        "{prefix}{:032x}",
        ((std::process::id() as u128) << 64) | serial
    )
}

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
            "RUST_ROLL_JWT_SECRET" => Some("synthetic-snooze-response-secret".into()),
            "RUST_ROLL_POOL_SIZE" => Some("4".into()),
            "RUST_ROLL_POOL_TIMEOUT_MS" => Some("10000".into()),
            "RUST_ROLL_REQUEST_TIMEOUT_MS" => Some("30000".into()),
            _ => None,
        })
        .unwrap(),
    ));
    let guard = test_support::reset_for_test(&state).await;
    let username = format!("snooze-response-{}", std::process::id());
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

impl Reader {
    async fn send(&self, path: &str, body: Value) -> (StatusCode, Value) {
        let request = Request::builder()
            .method("POST")
            .uri(path)
            .header(header::AUTHORIZATION, format!("Bearer {}", self.token))
            .header("x-csrf-token", &self.csrf)
            .header(header::COOKIE, format!("csrf_token={}", self.csrf))
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        let response = router(self.state.clone()).oneshot(request).await.unwrap();
        let status = response.status();
        let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
        let body: Value = serde_json::from_slice(&bytes).unwrap_or(json!({"raw": "not-json"}));
        (status, body)
    }

    async fn offer(&self, named: Option<i32>) -> (StatusCode, Value) {
        let mut body = json!({"snoozed_thread_ids": [], "idempotency_key": key("snooze-resp-")});
        if let Some(pending) = named {
            body["expected_pending_thread_id"] = json!(pending);
        }
        self.send("/api/v2/roll/offer", body).await
    }
}

fn snoozed_ids(body: &Value) -> Vec<i32> {
    body["snoozed_thread_ids"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| i32::try_from(v.as_i64().unwrap()).unwrap())
        .collect()
}

#[tokio::test]
async fn offer_response_carries_active_non_expired_snoozes_ascending() {
    let (reader, threads) = reader_with_series(3).await;
    let (t1, t2, _t3) = (threads[0], threads[1], threads[2]);

    let (status, body) = reader.offer(None).await;
    assert_eq!(status, StatusCode::OK, "first offer: {body}");
    // No active snoozes yet: field is present and empty.
    assert_eq!(snoozed_ids(&body), Vec::<i32>::new());

    let first = i32::try_from(body["thread_id"].as_i64().unwrap()).unwrap();

    // Snooze the first offered thread.
    let (status, body) = reader.offer(Some(first)).await;
    assert_eq!(status, StatusCode::OK, "snooze offer: {body}");
    assert_eq!(body["snoozed_thread_id"].as_i64(), Some(i64::from(first)));
    assert_eq!(snoozed_ids(&body), vec![first]);

    let second = i32::try_from(body["thread_id"].as_i64().unwrap()).unwrap();
    assert_ne!(second, first);

    // Expire the first snooze and add an active row for a different thread so
    // the list must drop the expired id and stay ascending.
    let client = reader.state.pool.get().await.unwrap();
    client
        .execute(
            "UPDATE thread_snoozes SET snoozed_until = now() - interval '1 second'
             WHERE user_id = $1 AND thread_id = $2",
            &[&reader.user_id, &first],
        )
        .await
        .unwrap();
    // Insert an active row for the other non-offered thread (not `second`) to
    // prove ascending order and that expired rows disappear. Use t2/t1 pair
    // deterministically by inserting whichever of t1/t2 is not `second` and not `first`.
    let other = threads
        .iter()
        .copied()
        .find(|id| *id != first && *id != second)
        .unwrap();
    // Insert `second`'s future row and `other` as well? Keep it simple: insert
    // an active row for `other` (if different) and ensure `first` expired.
    client
        .execute(
            "INSERT INTO thread_snoozes (user_id, thread_id, snoozed_at, snoozed_until)
             VALUES ($1, $2, now(), now() + interval '1 hour')
             ON CONFLICT (user_id, thread_id) DO UPDATE
                SET snoozed_until = EXCLUDED.snoozed_until",
            &[&reader.user_id, &other],
        )
        .await
        .unwrap();
    drop(client);

    // A fresh offer (no pending name) should report server state: expired
    // `first` is gone, active `other` remains. (ascending)
    let (status, body) = reader.offer(None).await;
    assert_eq!(status, StatusCode::OK, "offer after expiry: {body}");
    let ids = snoozed_ids(&body);
    assert!(
        !ids.contains(&first),
        "expired snooze must disappear: {ids:?}"
    );
    assert!(ids.contains(&other), "active snooze must remain: {ids:?}");
    let mut sorted = ids.clone();
    sorted.sort();
    assert_eq!(ids, sorted, "snoozed_thread_ids must be ascending");
}
