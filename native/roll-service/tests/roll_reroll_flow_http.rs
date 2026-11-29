#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #6029 / #6026: Roll -> Roll Again -> manual die changes through the mounted
//! router, against the canonical disposable PostgreSQL schema.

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
static NEXT_KEY: AtomicUsize = AtomicUsize::new(1);

struct Reader {
    state: Arc<AppState>,
    token: String,
    csrf: String,
    _guard: tokio::sync::MutexGuard<'static, ()>,
}

async fn reader_with_series(count: i32) -> (Reader, Vec<i32>) {
    let url = test_support::database_url().await;
    let state = Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some("synthetic-roll-reroll-secret".into()),
            "RUST_ROLL_POOL_SIZE" => Some("4".into()),
            // Production runs Option E; setCurrentIssue's manual pick needs it.
            "OPTION_E_ENABLED" => Some("true".into()),
            "OPTION_E_APPROVED_PREVIEW" => Some("injected-by-test".into()),
            _ => None,
        })
        .unwrap(),
    ));
    let guard = test_support::reset_for_test(&state).await;
    let username = format!("reroll-{}", std::process::id());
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
    let mut threads = Vec::new();
    for position in 1..=count {
        let thread_id: i32 = client
            .query_one(
                "INSERT INTO threads
                    (user_id, title, format, issues_remaining, queue_position,
                     total_issues, reading_progress, status, is_blocked)
                 VALUES ($1, $2, 'Comic', 3, $3, 3, '0%', 'active', false)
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
            token,
            csrf,
            _guard: guard,
        },
        threads,
    )
}

fn key(prefix: &str) -> String {
    let serial = NEXT_KEY.fetch_add(1, Ordering::Relaxed) as u128;
    format!(
        "{prefix}{:032x}",
        ((std::process::id() as u128) << 64) | serial
    )
}

impl Reader {
    async fn send(
        &self,
        method: &str,
        path: &str,
        body: Option<Value>,
        snoozes: &[i32],
    ) -> (StatusCode, Value) {
        let mut cookie = format!("csrf_token={}", self.csrf);
        if !snoozes.is_empty() {
            let ids: Vec<String> = snoozes.iter().map(i32::to_string).collect();
            cookie.push_str(&format!(
                "; comicpile_roll_snoozes=%5B{}%5D",
                ids.join("%2C")
            ));
        }
        let builder = Request::builder()
            .method(method)
            .uri(path)
            .header(header::AUTHORIZATION, format!("Bearer {}", self.token))
            .header("x-csrf-token", &self.csrf)
            .header(header::COOKIE, cookie);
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

    async fn offer(&self, snoozes: &[i32]) -> Value {
        let (status, body) = self
            .send(
                "POST",
                "/api/v2/roll/offer",
                Some(json!({
                    "timezone": "America/Chicago",
                    "snoozed_thread_ids": snoozes,
                    "idempotency_key": key("roll-offer-"),
                })),
                snoozes,
            )
            .await;
        assert_eq!(status, StatusCode::OK, "offer: {body}");
        body
    }

    async fn offer_with_key(&self, snoozes: &[i32], idempotency_key: &str) -> (StatusCode, Value) {
        self.send(
            "POST",
            "/api/v2/roll/offer",
            Some(json!({
                "timezone": "America/Chicago",
                "snoozed_thread_ids": snoozes,
                "idempotency_key": idempotency_key,
            })),
            snoozes,
        )
        .await
    }

    async fn unsnooze(&self, thread_id: i32) -> Value {
        let (status, body) = self
            .send(
                "POST",
                "/api/v2/roll/unsnooze",
                Some(json!({"thread_id": thread_id})),
                &[],
            )
            .await;
        assert_eq!(status, StatusCode::OK, "unsnooze: {body}");
        body
    }

    async fn pending(&self) -> Option<i32> {
        self.bootstrap(&[]).await["pending_thread_id"]
            .as_i64()
            .map(|id| id as i32)
    }

    async fn snooze_events(&self) -> i64 {
        self.state
            .pool
            .get()
            .await
            .unwrap()
            .query_one("SELECT count(*) FROM events WHERE type = 'snooze'", &[])
            .await
            .unwrap()
            .get(0)
    }

    async fn roll_events(&self) -> i64 {
        self.state
            .pool
            .get()
            .await
            .unwrap()
            .query_one("SELECT count(*) FROM events WHERE type = 'roll'", &[])
            .await
            .unwrap()
            .get(0)
    }

    async fn die(&self) -> i64 {
        let (status, body) = self.send("GET", "/api/v2/roll/die-state", None, &[]).await;
        assert_eq!(status, StatusCode::OK, "die-state: {body}");
        body["die"].as_i64().unwrap()
    }

    async fn eligible(&self, snoozes: &[i32]) -> Value {
        let ids: Vec<String> = snoozes.iter().map(i32::to_string).collect();
        let (status, body) = self
            .send(
                "GET",
                &format!("/api/v2/roll/eligible-issue-ids?snoozed={}", ids.join(",")),
                None,
                &[],
            )
            .await;
        assert_eq!(status, StatusCode::OK, "eligible: {body}");
        body
    }

    async fn manual(&self, die: i32) {
        let (status, body) = self
            .send(
                "POST",
                "/api/v2/roll/dice-command",
                Some(json!({"kind": "manual_select", "die": die, "idempotency_key": key("roll-")})),
                &[],
            )
            .await;
        assert!(status.is_success(), "manual {die}: {status} {body}");
    }

    async fn reset_dice(&self) {
        let (status, body) = self
            .send(
                "POST",
                "/api/v2/roll/reset",
                Some(json!({"idempotency_key": key("roll-")})),
                &[],
            )
            .await;
        assert!(status.is_success(), "reset: {status} {body}");
    }

    async fn bootstrap(&self, snoozes: &[i32]) -> Value {
        // The page resolves the reading session on a write route first.
        let (status, body) = self
            .send(
                "POST",
                "/api/v2/readingSessions",
                Some(json!({"timezone": "America/Chicago"})),
                &[],
            )
            .await;
        assert!(status.is_success(), "readingSessions: {status} {body}");
        let (status, body) = self
            .send(
                "GET",
                "/api/v2/roll/bootstrap?timezone=America/Chicago",
                None,
                snoozes,
            )
            .await;
        assert_eq!(status, StatusCode::OK, "bootstrap: {body}");
        body
    }
}

fn ints(body: &Value, field: &str) -> Vec<i32> {
    body[field]
        .as_array()
        .unwrap_or_else(|| panic!("{field} array in {body}"))
        .iter()
        .map(|value| value.as_i64().unwrap() as i32)
        .collect()
}

/// The committed pool: the first `die` non-snoozed series in queue order.
fn window(threads: &[i32], die: usize, snoozed: &[i32]) -> Vec<i32> {
    threads
        .iter()
        .copied()
        .filter(|id| !snoozed.contains(id))
        .take(die)
        .collect()
}

fn rollable_threads(bootstrap: &Value) -> Vec<i32> {
    bootstrap["rollable"]
        .as_array()
        .unwrap()
        .iter()
        .map(|face| face["thread"]["id"].as_i64().unwrap() as i32)
        .collect()
}

#[tokio::test]
async fn roll_again_snoozes_steps_the_die_and_every_die_keeps_the_snooze() {
    let (reader, threads) = reader_with_series(24).await;
    reader.bootstrap(&[]).await;
    assert_eq!(reader.die().await, 6);
    let initial = reader.eligible(&[]).await;
    assert_eq!(initial["die"], 6);
    assert_eq!(ints(&initial, "thread_ids"), window(&threads, 6, &[]));

    // The first Roll never changes the logical die.
    let first = reader.offer(&[]).await;
    let a = first["thread_id"].as_i64().unwrap() as i32;
    assert_eq!(first["die_size"], 6);
    assert!(first["snoozed_thread_id"].is_null());
    assert!(window(&threads, 6, &[]).contains(&a));
    assert_eq!(reader.die().await, 6);
    // A pending offer is committed state: it stays in the d6 pool.
    let pending = reader.eligible(&[]).await;
    assert_eq!(pending["die"], 6, "no next-reroll preview");
    assert_eq!(ints(&pending, "thread_ids"), window(&threads, 6, &[]));

    // Roll Again: one snooze of A, d6 -> d8, a new winner that is not A.
    let second = reader.offer(&[]).await;
    assert_eq!(
        second["snoozed_thread_id"], a,
        "Roll Again snoozes the passed series"
    );
    assert_eq!(second["die_size"], 8);
    let b = second["thread_id"].as_i64().unwrap() as i32;
    assert_ne!(b, a);
    assert!(window(&threads, 8, &[a]).contains(&b));
    let mut snoozed = vec![a];
    assert_eq!(reader.die().await, 8, "the committed die advanced");
    let d8 = reader.eligible(&snoozed).await;
    assert_eq!(d8["die"], 8);
    assert_eq!(ints(&d8, "thread_ids"), window(&threads, 8, &snoozed));
    assert_eq!(ints(&d8, "thread_ids").len(), 8);
    let boot = reader.bootstrap(&snoozed).await;
    assert_eq!(
        rollable_threads(&boot),
        window(&threads, 8, &snoozed),
        "bootstrap and eligible agree"
    );
    assert_eq!(boot["pending_thread_id"], b);

    // Every manual die keeps the snooze and replenishes from the queue.
    for (die, expected) in [(2, 2), (4, 4), (6, 6), (8, 8), (10, 10), (12, 12), (20, 20)] {
        reader.manual(die).await;
        assert_eq!(reader.die().await, i64::from(die));
        let eligible = reader.eligible(&snoozed).await;
        assert_eq!(eligible["die"], die);
        let ids = ints(&eligible, "thread_ids");
        assert_eq!(ids, window(&threads, die as usize, &snoozed), "d{die}");
        assert_eq!(ids.len(), expected, "d{die} in-play count");
        assert!(
            !ids.contains(&a),
            "d{die} must not restore the snoozed series"
        );
        let boot = reader.bootstrap(&snoozed).await;
        assert_eq!(rollable_threads(&boot), ids, "d{die} bootstrap agrees");
    }
    // Rank 21 fills the vacant face at d20.
    assert!(ints(&reader.eligible(&snoozed).await, "thread_ids").contains(&threads[20]));

    // Manual selection is not a pin: consecutive rerolls advance one step each,
    // keep every earlier snooze and saturate at d20.
    reader.manual(10).await;
    for expected_die in [12, 20, 20] {
        let offer = reader.offer(&snoozed).await;
        let passed = offer["snoozed_thread_id"].as_i64().unwrap() as i32;
        snoozed.push(passed);
        assert_eq!(offer["die_size"], expected_die);
        let winner = offer["thread_id"].as_i64().unwrap() as i32;
        assert!(
            !snoozed.contains(&winner),
            "a snoozed series is never offered"
        );
        assert_eq!(reader.die().await, i64::from(expected_die));
        let eligible = reader.eligible(&snoozed).await;
        let expected = window(&threads, expected_die as usize, &snoozed);
        assert!(expected.contains(&winner));
        assert_eq!(
            rollable_threads(&reader.bootstrap(&snoozed).await),
            expected
        );
        assert_eq!(expected.len(), expected_die as usize);
        assert_eq!(
            ints(&eligible, "thread_ids"),
            window(&threads, expected_die as usize, &snoozed)
        );
    }
}

#[tokio::test]
async fn multiple_snoozes_and_blocked_ranks_do_not_consume_faces() {
    let (reader, threads) = reader_with_series(26).await;
    // An unread prerequisite holds rank 4. A cached blocked flag alone
    // would not exercise the authoritative Reading List evaluator.
    let client = reader.state.pool.get().await.unwrap();
    client
        .execute(
            "INSERT INTO dependencies
                (created_at, source_issue_id, target_issue_id, origin, provenance)
             SELECT NOW(), source.next_unread_issue_id, target.next_unread_issue_id,
                    'reader', 'reader approved'
             FROM threads source CROSS JOIN threads target
             WHERE source.id = $1 AND target.id = $2",
            &[&threads[25], &threads[3]],
        )
        .await
        .unwrap();
    drop(client);

    reader.bootstrap(&[]).await;
    let snoozed = [threads[0], threads[1], threads[24]];
    let expected: Vec<i32> = threads
        .iter()
        .copied()
        .filter(|id| *id != threads[3] && !snoozed.contains(id))
        .collect();
    for die in [2, 4, 6, 8, 10, 12, 20] {
        reader.manual(die).await;
        let ids = &expected[..die as usize];
        let eligible = reader.eligible(&snoozed).await;
        assert_eq!(eligible["die"], die);
        assert_eq!(ints(&eligible, "thread_ids"), ids);
        assert_eq!(rollable_threads(&reader.bootstrap(&snoozed).await), ids);
    }
    let first = reader.offer(&snoozed).await;
    let winner = first["thread_id"].as_i64().unwrap() as i32;
    assert!(expected[..20].contains(&winner));

    // Reducing the manual die does not erase the pending winner or snoozes.
    // A reroll excludes that winner even when it lies outside the d2 window.
    reader.manual(2).await;
    let second = reader.offer(&snoozed).await;
    assert_eq!(second["die_size"], 4);
    assert_eq!(second["snoozed_thread_id"], winner);
    let mut after = snoozed.to_vec();
    after.push(winner);
    let expected_after: Vec<i32> = expected
        .iter()
        .copied()
        .filter(|id| *id != winner)
        .take(4)
        .collect();
    assert_eq!(
        ints(&reader.eligible(&after).await, "thread_ids"),
        expected_after
    );
    assert!(expected_after.contains(&(second["thread_id"].as_i64().unwrap() as i32)));
}

#[tokio::test]
async fn rating_down_from_d20_keeps_replenished_pool_and_both_snoozes() {
    let (reader, threads) = reader_with_series(26).await;
    reader.bootstrap(&[]).await;

    // Two consecutive Roll Agains: d6 -> d8 -> d10, one snooze each. The
    // winners are deliberately data-driven; only the snoozed identities matter.
    let first = reader.offer(&[]).await;
    let passed = first["thread_id"].as_i64().unwrap() as i32;
    let second = reader.offer(&[passed]).await;
    assert_eq!(second["die_size"], 8);
    assert_eq!(second["snoozed_thread_id"].as_i64().unwrap() as i32, passed);
    let second_winner = second["thread_id"].as_i64().unwrap() as i32;
    // The browser adds the pending series only after the reroll commits.
    let third = reader.offer(&[passed]).await;
    assert_eq!(third["die_size"], 10);
    assert_eq!(
        third["snoozed_thread_id"].as_i64().unwrap() as i32,
        second_winner
    );
    let snoozed = [passed, second_winner];
    assert_eq!(reader.snooze_events().await, 2);
    let pending = third["thread_id"].as_i64().unwrap() as i32;
    let issue_id = third["issue_id"].as_i64().unwrap();

    // At d20 both vacant faces are filled from deeper eligible ranks, not
    // left empty by a top-die window that was chosen before the snoozes.
    reader.manual(20).await;
    let pool20 = ints(&reader.eligible(&snoozed).await, "thread_ids");
    assert_eq!(pool20, window(&threads, 20, &snoozed));
    assert_eq!(pool20.len(), 20);
    for rank in [20, 21] {
        assert!(
            pool20.contains(&threads[rank]),
            "rank {} replaces a snoozed face",
            rank + 1
        );
    }
    assert_eq!(rollable_threads(&reader.bootstrap(&snoozed).await), pool20);

    // A 4.5 rating steps d20 down to d12. The committed pool replenishes to
    // twelve faces and never restores either passed series.
    let (status, rated) = reader
        .send(
            "PATCH",
            &format!("/api/v2/issues/{issue_id}"),
            Some(json!({
                "status": "read",
                "rating": 4.5,
                "idempotency_key": key("rate-"),
                "source": "roll_offer",
            })),
            &snoozed,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "rate: {rated}");
    assert_eq!(rated["die_after"], 12);
    assert_eq!(reader.die().await, 12);

    let client = reader.state.pool.get().await.unwrap();
    let user_id: i32 = client
        .query_one(
            "SELECT DISTINCT user_id FROM threads WHERE id = ANY($1::int[])",
            &[&threads],
        )
        .await
        .unwrap()
        .get(0);
    let rows = client
        .query(
            "SELECT id FROM threads
             WHERE user_id = $1 AND status = 'active'
             ORDER BY queue_position, id",
            &[&user_id],
        )
        .await
        .unwrap();
    drop(client);
    let current_order: Vec<i32> = rows.iter().map(|row| row.get(0)).collect();
    let expected12: Vec<i32> = current_order
        .iter()
        .copied()
        .filter(|id| !snoozed.contains(id) && *id != pending)
        .take(12)
        .collect();

    let eligible12 = reader.eligible(&snoozed).await;
    assert_eq!(eligible12["die"], 12);
    let pool12 = ints(&eligible12, "thread_ids");
    assert_eq!(pool12, expected12);
    assert_eq!(pool12.len(), 12);
    assert!(pool12.iter().all(|id| !snoozed.contains(id)));
    assert!(
        !pool12.contains(&pending),
        "the rated series is not in play"
    );
    assert_eq!(rollable_threads(&reader.bootstrap(&snoozed).await), pool12);
    assert_eq!(reader.snooze_events().await, 2, "rating records no snooze");
}

#[tokio::test]
async fn undo_rating_restores_die_status_and_order_and_the_next_roll_snoozes_nothing() {
    let (reader, threads) = reader_with_series(12).await;
    reader.bootstrap(&[]).await;
    reader.manual(10).await;
    let offer = reader.offer(&[]).await;
    let rolled = offer["thread_id"].as_i64().unwrap() as i32;
    let issue_id = offer["issue_id"].as_i64().unwrap();
    let (status, rated) = reader
        .send(
            "PATCH",
            &format!("/api/v2/issues/{issue_id}"),
            Some(json!({"status": "read", "rating": 3.0, "idempotency_key": key("rate-"), "source": "roll_offer"})),
            &[],
        )
        .await;
    assert_eq!(status, StatusCode::OK, "rate: {rated}");
    assert_eq!(rated["die_after"], 12);
    assert_eq!(reader.die().await, 12);

    let session_id = reader.bootstrap(&[]).await["session_id"].as_i64().unwrap();
    let (status, snaps) = reader
        .send(
            "GET",
            &format!("/api/v2/undo/{session_id}/snapshots"),
            None,
            &[],
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{snaps}");
    assert_eq!(snaps["snapshots"][0]["description"], "After rating");
    let snapshot_id = snaps["snapshots"][0]["id"].as_i64().unwrap();
    let (status, undone) = reader
        .send(
            "POST",
            &format!("/api/v2/undo/{session_id}/snapshots/{snapshot_id}/restore"),
            None,
            &[],
        )
        .await;
    assert_eq!(status, StatusCode::OK, "undo: {undone}");

    // A reload reads the restored die from every resource.
    assert_eq!(reader.die().await, 10, "undo restores the pre-rating die");
    let eligible = reader.eligible(&[]).await;
    assert_eq!(eligible["die"], 10);
    let ids = ints(&eligible, "thread_ids");
    assert_eq!(ids, window(&threads, 10, &[]));
    assert!(
        ids.contains(&rolled),
        "the undone series is in play, not snoozed"
    );
    let status: String = reader
        .state
        .pool
        .get()
        .await
        .unwrap()
        .query_one("SELECT status FROM threads WHERE id = $1", &[&rolled])
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        status, "active",
        "undoing the completing rating reactivates the series"
    );
    let boot = reader.bootstrap(&[]).await;
    assert_eq!(rollable_threads(&boot), ids);
    assert_eq!(
        boot["snoozed_threads"],
        json!([]),
        "undo never snoozes the series"
    );
    assert!(
        boot["last_read"].is_null(),
        "the undone rating is not the last read"
    );
    assert!(
        boot["pending_thread_id"].is_null(),
        "undo does not resurrect the offer"
    );

    // The next Roll after undo + reload is a fresh roll: it snoozes nothing
    // and keeps the restored die (#6026: it used to snooze the undone series
    // and step d10 to d12).
    let next = reader.offer(&[]).await;
    assert!(next["snoozed_thread_id"].is_null(), "{next}");
    assert_eq!(next["die_size"], 10);
    assert_eq!(reader.die().await, 10);
    assert_eq!(reader.snooze_events().await, 0);
}

#[tokio::test]
async fn undo_rating_ignores_a_stale_legacy_session_manual_die() {
    let (reader, _threads) = reader_with_series(12).await;
    reader.bootstrap(&[]).await;
    // A legacy writer left a manual die on the session; native dice are event-derived.
    reader
        .state
        .pool
        .get()
        .await
        .unwrap()
        .execute("UPDATE sessions SET manual_die = 12", &[])
        .await
        .unwrap();
    reader.manual(10).await;
    let offer = reader.offer(&[]).await;
    let issue_id = offer["issue_id"].as_i64().unwrap();
    let (status, rated) = reader
        .send(
            "PATCH",
            &format!("/api/v2/issues/{issue_id}"),
            Some(json!({"status": "read", "rating": 3.0, "idempotency_key": key("rate-"), "source": "roll_offer"})),
            &[],
        )
        .await;
    assert_eq!(status, StatusCode::OK, "rate: {rated}");
    let session_id = reader.bootstrap(&[]).await["session_id"].as_i64().unwrap();
    let (_, snaps) = reader
        .send(
            "GET",
            &format!("/api/v2/undo/{session_id}/snapshots"),
            None,
            &[],
        )
        .await;
    let snapshot_id = snaps["snapshots"][0]["id"].as_i64().unwrap();
    let (status, undone) = reader
        .send(
            "POST",
            &format!("/api/v2/undo/{session_id}/snapshots/{snapshot_id}/restore"),
            None,
            &[],
        )
        .await;
    assert_eq!(status, StatusCode::OK, "undo: {undone}");
    assert_eq!(
        reader.die().await,
        10,
        "undo restores the die the reader saw, not a legacy session value"
    );
}

/// Roll, then Roll Again; returns (passed series, new pending series).
async fn roll_then_roll_again(reader: &Reader) -> (i32, i32) {
    let first = reader.offer(&[]).await;
    let second = reader.offer(&[]).await;
    let passed = second["snoozed_thread_id"].as_i64().unwrap() as i32;
    assert_eq!(passed, first["thread_id"].as_i64().unwrap() as i32);
    (passed, second["thread_id"].as_i64().unwrap() as i32)
}

#[tokio::test]
async fn unsnooze_restores_only_while_the_snooze_is_the_newest_decision() {
    let (reader, threads) = reader_with_series(12).await;
    reader.bootstrap(&[]).await;

    // Unsnooze right after Roll Again undoes it: pending and die come back.
    let (a, _b) = roll_then_roll_again(&reader).await;
    assert_eq!(reader.die().await, 8);
    let undone = reader.unsnooze(a).await;
    assert_eq!(undone["restored"], true);
    assert_eq!(undone["die_size"], 6);
    assert!(
        undone.get("snoozed_count").is_none(),
        "the server owns no snooze list"
    );
    assert_eq!(reader.die().await, 6);
    assert_eq!(reader.pending().await, Some(a));

    // A replay after a lost response changes nothing.
    let replay = reader.unsnooze(a).await;
    assert_eq!(replay["restored"], false);
    assert_eq!(reader.die().await, 6);
    assert_eq!(reader.pending().await, Some(a));

    // Every newer reader decision supersedes the restore.
    let other = |pending: i32, passed: i32| -> i32 {
        *threads
            .iter()
            .take(6)
            .find(|id| **id != pending && **id != passed)
            .unwrap()
    };
    let supersede: [&str; 4] = ["manual die", "set-pending", "setCurrentIssue", "dismiss"];
    for decision in supersede {
        reader.reset_dice().await;
        let (passed, pending) = roll_then_roll_again(&reader).await;
        let die_before = reader.die().await;
        let picked = other(pending, passed);
        let expected_pending = match decision {
            "manual die" => {
                reader.manual(12).await;
                Some(pending)
            }
            "set-pending" => {
                let (status, body) = reader
                    .send(
                        "POST",
                        &format!("/api/v1/threads/{picked}/set-pending"),
                        None,
                        &[],
                    )
                    .await;
                assert_eq!(status, StatusCode::OK, "set-pending: {body}");
                Some(picked)
            }
            "setCurrentIssue" => {
                let (status, body) = reader
                    .send(
                        "POST",
                        &format!("/api/v1/threads/{picked}:setCurrentIssue"),
                        Some(json!({"issue_number": "1"})),
                        &[],
                    )
                    .await;
                assert_eq!(status, StatusCode::OK, "setCurrentIssue: {body}");
                Some(picked)
            }
            _ => {
                let (status, body) = reader
                    .send("POST", "/api/v2/roll/dismiss-pending", None, &[])
                    .await;
                assert!(status.is_success(), "dismiss: {status} {body}");
                None
            }
        };
        let die_after_decision = reader.die().await;
        let response = reader.unsnooze(passed).await;
        assert_eq!(
            response["restored"], false,
            "{decision} supersedes the snooze"
        );
        assert_eq!(
            reader.die().await,
            die_after_decision,
            "{decision}: die untouched"
        );
        assert_eq!(
            reader.pending().await,
            expected_pending,
            "{decision}: pending untouched"
        );
        let _ = die_before;
    }
}

#[tokio::test]
async fn a_replayed_roll_again_records_one_snooze_and_steps_the_die_once() {
    let (reader, _threads) = reader_with_series(12).await;
    reader.bootstrap(&[]).await;
    let (status, first) = reader.offer_with_key(&[], &key("roll-offer-")).await;
    assert_eq!(status, StatusCode::OK, "{first}");
    let again = key("roll-offer-");
    let (status, rerolled) = reader.offer_with_key(&[], &again).await;
    assert_eq!(status, StatusCode::OK, "{rerolled}");
    // The browser lost the response and retries with the same key.
    let (status, replayed) = reader.offer_with_key(&[], &again).await;
    assert_eq!(status, StatusCode::OK, "{replayed}");
    assert_eq!(replayed["thread_id"], rerolled["thread_id"]);
    assert_eq!(replayed["snoozed_thread_id"], first["thread_id"]);
    assert_eq!(replayed["die_size"], 8);
    assert_eq!(reader.die().await, 8, "the die advanced once");
    assert_eq!(reader.snooze_events().await, 1, "one snooze event");
}

#[tokio::test]
async fn an_exhausted_library_asks_for_reset_and_reset_restores_d6() {
    let (reader, threads) = reader_with_series(7).await;
    reader.bootstrap(&[]).await;
    reader.manual(2).await;
    // Roll, then pass on each until every remaining series has been tried.
    let first = reader.offer(&[]).await;
    let mut snoozed: Vec<i32> = Vec::new();
    let mut pending = first["thread_id"].as_i64().unwrap() as i32;
    let mut die = 2;
    loop {
        let snoozes_before = reader.snooze_events().await;
        let rolls_before = reader.roll_events().await;
        let pending_before = reader.pending().await;
        let die_before = reader.die().await;
        let (status, body) = reader.offer_with_key(&snoozed, &key("roll-offer-")).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let snoozes_after = reader.snooze_events().await;
        let rolls_after = reader.roll_events().await;
        let pending_after = reader.pending().await;

        // One-candidate Read Now: deterministic, no roll recorded, no state advanced.
        if snoozes_after == snoozes_before
            && rolls_after == rolls_before
            && pending_after == pending_before
        {
            let read_now_id = body["thread_id"].as_i64().unwrap() as i32;
            assert_eq!(body["result"], 1);
            assert_eq!(body["snoozed_thread_id"], serde_json::Value::Null);
            assert_eq!(reader.die().await, die_before);
            assert!(
                !snoozed.contains(&read_now_id),
                "Read Now candidate must not be snoozed"
            );
            // Read Now rolls back the pending snooze, so the committed pool
            // still contains the pending winner alongside its sole replacement.
            let mut committed = ints(&reader.eligible(&snoozed).await, "thread_ids");
            committed.sort_unstable();
            let mut expected_committed = vec![pending, read_now_id];
            expected_committed.sort_unstable();
            assert_eq!(
                committed, expected_committed,
                "the pending winner and the final eligible candidate remain before exhaustion"
            );

            // Snoozing the final candidate exhausts the library.
            snoozed.push(pending);
            snoozed.push(read_now_id);
            let snoozes_before_exhaust = reader.snooze_events().await;
            let rolls_before_exhaust = reader.roll_events().await;
            let pending_before_exhaust = reader.pending().await;
            let die_before_exhaust = reader.die().await;
            let (status, body) = reader.offer_with_key(&snoozed, &key("roll-offer-")).await;
            assert!(
                body["detail"].as_str().unwrap().contains("Reset Dice"),
                "exhaustion explains the recovery: {body}"
            );
            assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
            assert_eq!(reader.snooze_events().await, snoozes_before_exhaust);
            assert_eq!(reader.roll_events().await, rolls_before_exhaust);
            assert_eq!(reader.pending().await, pending_before_exhaust);
            assert_eq!(reader.die().await, die_before_exhaust);
            assert_eq!(
                ints(&reader.eligible(&snoozed).await, "thread_ids"),
                Vec::<i32>::new()
            );
            break;
        }

        snoozed.push(pending);
        assert_eq!(body["snoozed_thread_id"], pending);
        pending = body["thread_id"].as_i64().unwrap() as i32;
        die = body["die_size"].as_i64().unwrap();
        assert!(snoozed.len() < threads.len(), "the library must exhaust");
    }
    assert_eq!(snoozed.len(), threads.len());
    assert_eq!(reader.die().await, die);

    reader.reset_dice().await;
    assert_eq!(reader.die().await, 6);
    // Reset clears the browser snoozes by definition (the client drops the cookie).
    assert_eq!(
        ints(&reader.eligible(&[]).await, "thread_ids"),
        window(&threads, 6, &[])
    );
}
