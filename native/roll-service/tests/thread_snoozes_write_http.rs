#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #7903: a named Roll Again writes exactly one `thread_snoozes` row in the
//! offer transaction, expiring at the reader's next local midnight (or in
//! one day with no valid timezone), purging the reader's expired rows, and
//! updating instead of duplicating on a re-snooze.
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
            "RUST_ROLL_JWT_SECRET" => Some("synthetic-snooze-write-secret".into()),
            "RUST_ROLL_POOL_SIZE" => Some("4".into()),
            "RUST_ROLL_POOL_TIMEOUT_MS" => Some("10000".into()),
            "RUST_ROLL_REQUEST_TIMEOUT_MS" => Some("30000".into()),
            _ => None,
        })
        .unwrap(),
    ));
    let guard = test_support::reset_for_test(&state).await;
    let username = format!("snooze-write-{}", std::process::id());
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
        send(&self.state, &self.token, &self.csrf, path, body).await
    }

    async fn offer(&self, named: Option<i32>, timezone: Option<&str>) -> (StatusCode, Value) {
        let mut body = json!({"snoozed_thread_ids": [], "idempotency_key": key("snooze-write-")});
        if let Some(pending) = named {
            body["expected_pending_thread_id"] = json!(pending);
        }
        if let Some(timezone) = timezone {
            body["timezone"] = json!(timezone);
        }
        self.send("/api/v2/roll/offer", body).await
    }

    async fn snooze_row(&self, thread_id: i32) -> Option<(f64, f64)> {
        // (seconds from snoozed_at to snoozed_until, local-midnight check)
        self.state
            .pool
            .get()
            .await
            .unwrap()
            .query_opt(
                "SELECT extract(epoch FROM snoozed_until - snoozed_at)::float8,
                        extract(epoch FROM snoozed_until
                            - (((snoozed_at AT TIME ZONE 'America/Chicago')::date + 1)::timestamp
                               AT TIME ZONE 'America/Chicago'))::float8
                   FROM thread_snoozes WHERE user_id = $1 AND thread_id = $2",
                &[&self.user_id, &thread_id],
            )
            .await
            .unwrap()
            .map(|row| (row.get(0), row.get(1)))
    }

    async fn snooze_count(&self, thread_id: i32) -> i64 {
        self.state
            .pool
            .get()
            .await
            .unwrap()
            .query_one(
                "SELECT count(*) FROM thread_snoozes WHERE user_id = $1 AND thread_id = $2",
                &[&self.user_id, &thread_id],
            )
            .await
            .unwrap()
            .get(0)
    }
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
async fn named_roll_again_writes_one_snooze_row_and_purges_expired() {
    let (reader, threads) = reader_with_series(6).await;
    // Fresh Roll names nothing: no snooze row is written.
    let (status, first) = reader.offer(None, Some("America/Chicago")).await;
    assert_eq!(status, StatusCode::OK, "fresh offer: {first}");
    let pending = first["thread_id"].as_i64().unwrap() as i32;
    assert_eq!(reader.snooze_count(pending).await, 0);

    // Any series can win the fresh roll. Keep the purge target distinct
    // from the pending series whose new snooze must survive Roll Again.
    let expired = threads.into_iter().find(|&id| id != pending).unwrap();
    let client = reader.state.pool.get().await.unwrap();
    // An expired row for this reader and one for another reader: only the
    // writer's own expired rows are purged, in the same transaction.
    let other_user: i32 = client
        .query_one(
            "INSERT INTO users (username, email, password_hash, is_admin, created_at)
             VALUES ('snooze-other', 'snooze-other@example.com', 'x', false, NOW())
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
    for (user, thread) in [(reader.user_id, expired), (other_user, other_thread)] {
        client
            .execute(
                "INSERT INTO thread_snoozes (user_id, thread_id, snoozed_at, snoozed_until)
                 VALUES ($1, $2, now() - interval '2 days', now() - interval '1 day')",
                &[&user, &thread],
            )
            .await
            .unwrap();
    }
    drop(client);
    assert_eq!(reader.snooze_count(expired).await, 1);

    // Roll Again naming the pending offer writes one row expiring at the
    // next America/Chicago midnight, and purges this reader's expired row.
    let (status, second) = reader.offer(Some(pending), Some("America/Chicago")).await;
    assert_eq!(status, StatusCode::OK, "roll again: {second}");
    assert_eq!(second["snoozed_thread_id"].as_i64(), Some(pending as i64));
    assert_eq!(reader.snooze_count(pending).await, 1);
    let (span, midnight_delta) = reader.snooze_row(pending).await.unwrap();
    assert!(span > 0.0 && span <= 25.0 * 3600.0, "span {span}");
    assert_eq!(midnight_delta, 0.0, "expiry is next local midnight");
    assert_eq!(reader.snooze_count(expired).await, 0, "expired purged");
    let other_kept: i64 = reader
        .state
        .pool
        .get()
        .await
        .unwrap()
        .query_one(
            "SELECT count(*) FROM thread_snoozes WHERE user_id = $1",
            &[&other_user],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(other_kept, 1, "another reader's rows are untouched");

    // Unsnooze restores it as pending; snoozing it again updates the one
    // row instead of adding a second.
    let (status, restored) = reader
        .send("/api/v2/roll/unsnooze", json!({"thread_id": pending}))
        .await;
    assert_eq!(status, StatusCode::OK, "unsnooze: {restored}");
    let (status, third) = reader.offer(Some(pending), Some("America/Chicago")).await;
    assert_eq!(status, StatusCode::OK, "re-snooze: {third}");
    assert_eq!(reader.snooze_count(pending).await, 1);

    // No timezone sent: expiry is exactly one day after the snooze.
    let next_pending = third["thread_id"].as_i64().unwrap() as i32;
    let (status, fourth) = reader.offer(Some(next_pending), None).await;
    assert_eq!(status, StatusCode::OK, "no timezone: {fourth}");
    let (span, _) = reader.snooze_row(next_pending).await.unwrap();
    assert_eq!(span, 86_400.0);

    // An invalid timezone falls back the same way instead of failing.
    let next_pending = fourth["thread_id"].as_i64().unwrap() as i32;
    let (status, fifth) = reader.offer(Some(next_pending), Some("Not/AZone")).await;
    assert_eq!(status, StatusCode::OK, "invalid timezone: {fifth}");
    let (span, _) = reader.snooze_row(next_pending).await.unwrap();
    assert_eq!(span, 86_400.0);

    // Two concurrent Roll Again presses naming the same pending offer: the
    // per-reader lock serializes them, one snoozes it, the other conflicts,
    // and exactly one row exists either way.
    let raced = fifth["thread_id"].as_i64().unwrap() as i32;
    let body = |idem: String| {
        json!({"timezone": "America/Chicago", "snoozed_thread_ids": [],
               "idempotency_key": idem, "expected_pending_thread_id": raced})
    };
    let (a, b) = tokio::join!(
        send(
            &reader.state,
            &reader.token,
            &reader.csrf,
            "/api/v2/roll/offer",
            body(key("snooze-race-")),
        ),
        send(
            &reader.state,
            &reader.token,
            &reader.csrf,
            "/api/v2/roll/offer",
            body(key("snooze-race-")),
        ),
    );
    let statuses = [a.0, b.0];
    assert!(
        statuses.contains(&StatusCode::OK) && statuses.contains(&StatusCode::CONFLICT),
        "one writer wins, the sibling conflicts: {statuses:?} {a:?} {b:?}"
    );
    assert_eq!(reader.snooze_count(raced).await, 1);
}
