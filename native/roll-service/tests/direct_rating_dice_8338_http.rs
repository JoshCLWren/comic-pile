#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #8338: a direct read rating updates the die, the die-bounded eligible pool
//! and reading-order eligibility exactly like a Roll rating, without
//! repositioning the queue or retiring a pending offer, and undo consistently
//! reverses all of it. Exercised through the mounted router against the
//! canonical disposable PostgreSQL schema.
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
    let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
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

/// One reader with `issues_per_thread` unread issues in each of several active
/// series, queued in creation order. Series keep enough unread issues that a
/// single read never completes them unless the caller asks for one issue.
struct Fixture {
    state: Arc<AppState>,
    token: String,
    csrf: String,
    user_id: i32,
    /// Thread ids in queue order.
    threads: Vec<i32>,
    /// Issue ids per thread, in position order.
    issues: Vec<Vec<i32>>,
    _guard: tokio::sync::MutexGuard<'static, ()>,
}

impl Fixture {
    async fn new(prefix: &str, issues_per_thread: usize) -> Self {
        Self::with_queues(prefix, &[issues_per_thread; 2]).await
    }

    async fn with_queues(prefix: &str, counts: &[usize]) -> Self {
        let url = test_support::database_url().await;
        let state = Arc::new(
            AppState::new(
                Config::from_lookup(|key| match key {
                    "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
                    "RUST_ROLL_JWT_SECRET" => Some("synthetic-8338-direct-dice-secret".into()),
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
        let (token, csrf, user_id) =
            test_support::seeded_user::seed_user(&state, &username).await;
        let conn = state.pool.get().await.unwrap();
        let mut threads = Vec::new();
        let mut issues = Vec::new();
        for (index, count) in counts.iter().enumerate() {
            let count = *count as i32;
            let thread_id: i32 = conn
                .query_one(
                    "INSERT INTO threads (title, issues_remaining, queue_position, status,
                                          user_id, total_issues, reading_progress)
                     VALUES ($1, $2, $3, 'active', $4, $2, '0%') RETURNING id",
                    &[
                        &format!("8338 Saga {}", index + 1),
                        &count,
                        &(index as i32 + 1),
                        &user_id,
                    ],
                )
                .await
                .unwrap()
                .get(0);
            let mut thread_issues = Vec::new();
            for position in 1..=count {
                let issue_id: i32 = conn
                    .query_one(
                        "INSERT INTO issues (thread_id, issue_number, status, created_at, position)
                         VALUES ($1, $2, 'unread', NOW(), $3) RETURNING id",
                        &[&thread_id, &format!("{position}"), &position],
                    )
                    .await
                    .unwrap()
                    .get(0);
                thread_issues.push(issue_id);
            }
            let first: i32 = *thread_issues.first().unwrap();
            conn.execute(
                "UPDATE threads SET next_unread_issue_id = $2 WHERE id = $1",
                &[&thread_id, &first],
            )
            .await
            .unwrap();
            threads.push(thread_id);
            issues.push(thread_issues);
        }
        drop(conn);
        Self {
            state,
            token,
            csrf,
            user_id,
            threads,
            issues,
            _guard: guard,
        }
    }

    async fn die(&self) -> i64 {
        let (status, body) = send(
            &self.state,
            authed("GET", "/api/v2/roll/die-state", &self.token, &self.csrf, None),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "die-state: {body}");
        body["die"].as_i64().unwrap()
    }

    async fn pool(&self) -> Value {
        let (status, body) = send(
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
        assert_eq!(status, StatusCode::OK, "eligible: {body}");
        body
    }

    fn pool_threads(pool: &Value) -> Vec<i32> {
        pool["thread_ids"]
            .as_array()
            .unwrap_or_else(|| panic!("thread_ids in {pool}"))
            .iter()
            .map(|value| value.as_i64().unwrap() as i32)
            .collect()
    }

    async fn patch(
        &self,
        issue_id: i32,
        body: Value,
    ) -> (StatusCode, Value) {
        send(
            &self.state,
            authed(
                "PATCH",
                &format!("/api/v2/issues/{issue_id}"),
                &self.token,
                &self.csrf,
                Some(body),
            ),
        )
        .await
    }

    /// (status, issues_remaining, next_unread_issue_id, queue_position,
    /// is_blocked) of one owned thread.
    async fn thread_state(&self, thread_id: i32) -> (String, i32, Option<i32>, i32, bool) {
        let conn = self.state.pool.get().await.unwrap();
        let row = conn
            .query_one(
                "SELECT status, issues_remaining, next_unread_issue_id, queue_position,
                        is_blocked
                 FROM threads WHERE id = $1 AND user_id = $2",
                &[&thread_id, &self.user_id],
            )
            .await
            .unwrap();
        (
            row.get(0),
            row.get(1),
            row.get(2),
            row.get(3),
            row.get(4),
        )
    }

    async fn issue_status(&self, issue_id: i32) -> (String, Option<String>) {
        let conn = self.state.pool.get().await.unwrap();
        let row = conn
            .query_one(
                "SELECT status, read_at::text FROM issues WHERE id = $1",
                &[&issue_id],
            )
            .await
            .unwrap();
        (row.get(0), row.get(1))
    }

    /// Make `target` depend on `source` as a reader-authored prerequisite.
    async fn add_prerequisite(&self, source_issue_id: i32, target_issue_id: i32) {
        let conn = self.state.pool.get().await.unwrap();
        conn.execute(
            "INSERT INTO dependencies (created_at, source_issue_id, target_issue_id, origin)
             VALUES (NOW(), $1, $2, 'reader')",
            &[&source_issue_id, &target_issue_id],
        )
        .await
        .unwrap();
    }

    /// Mark one thread blocked so the derived flag transition is observable.
    async fn mark_blocked(&self, thread_id: i32) {
        let conn = self.state.pool.get().await.unwrap();
        conn.execute(
            "UPDATE threads SET is_blocked = true WHERE id = $1 AND user_id = $2",
            &[&thread_id, &self.user_id],
        )
        .await
        .unwrap();
    }
}

/// The acceptance contract: a manual Read Now save is a real rating. The die
/// steps through the same liked-threshold rule as a Roll completion, the
/// response carries the committed projection, the eligible pool version moves,
/// and the queue keeps the reader's placement (#8338).
#[tokio::test]
async fn manual_direct_read_steps_the_die_without_repositioning_the_queue() {
    let fixture = Fixture::new("direct-dice-8338", 2).await;
    let (first_thread, second_thread) = (fixture.threads[0], fixture.threads[1]);
    let rated_issue = fixture.issues[1][0];

    assert_eq!(fixture.die().await, 6, "the reader starts at the d6 default");
    let pool_before = fixture.pool().await;
    assert_eq!(
        Fixture::pool_threads(&pool_before),
        vec![first_thread, second_thread],
        "both unread frontiers start eligible"
    );

    let (status, response) = fixture
        .patch(
            rated_issue,
            json!({
                "status": "read",
                "rating": 4.5,
                "source": "direct",
                "idempotency_key": "direct-dice-8338-rate-0001"
            }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{response}");
    // 4.5 is at or above the default liked threshold: the die steps down.
    assert_eq!(response["die_after"], json!(4));
    assert_eq!(response["die_state"]["die"], json!(4));
    assert!(
        response["pool_version"].as_i64().unwrap() > pool_before["pool_version"].as_i64().unwrap(),
        "the committed write moved the pool version"
    );

    // The queue keeps the reader's placement: a liked Roll completion would
    // have promoted this series to the front, a direct save never repositions.
    assert_eq!(fixture.thread_state(second_thread).await.3, 2);
    assert_eq!(fixture.thread_state(first_thread).await.3, 1);

    // The committed projection equals fresh reads: no reload or roll needed.
    assert_eq!(fixture.die().await, 4);
    let pool_after = fixture.pool().await;
    assert_eq!(pool_after["pool_version"], response["pool_version"]);
    assert_eq!(pool_after["die"], json!(4));
    assert_eq!(
        Fixture::pool_threads(&pool_after),
        vec![first_thread, second_thread],
        "the series stays eligible through its advanced frontier"
    );
    let (thread_status, remaining, next_unread, _, _) = fixture.thread_state(second_thread).await;
    assert_eq!(thread_status, "active");
    assert_eq!(remaining, 1);
    assert_eq!(next_unread, Some(fixture.issues[1][1]));
    let (issue_status, read_at) = fixture.issue_status(rated_issue).await;
    assert_eq!(issue_status, "read");
    assert!(read_at.is_some(), "the read is recorded");
}

/// Consistent read/rating semantics: the same rating steps the die identically
/// whether the read started from Roll or from a manual Read Now (#8338).
#[tokio::test]
async fn roll_offer_rating_applies_the_identical_die_rule() {
    let fixture = Fixture::new("roll-dice-8338", 2).await;
    let rated_issue = fixture.issues[0][0];

    let (status, response) = fixture
        .patch(
            rated_issue,
            json!({
                "status": "read",
                "rating": 4.5,
                "source": "roll_offer",
                "idempotency_key": "roll-dice-8338-rate-0001"
            }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{response}");
    // The same rating that stepped a direct save d6 -> d4 steps this one the
    // same way, from any source.
    assert_eq!(response["die_after"], json!(4));
    assert_eq!(response["die_state"]["die"], json!(4));
    assert_eq!(fixture.die().await, 4);
}

/// A direct read of the last unread issue completes the series and removes it
/// from the eligible pool, exactly like the Roll completion (#8338).
#[tokio::test]
async fn direct_read_of_the_last_issue_completes_the_series_and_leaves_the_pool() {
    let fixture = Fixture::new("complete-8338", 1).await;
    let thread_id = fixture.threads[0];
    let rated_issue = fixture.issues[0][0];
    let pool_before = fixture.pool().await;
    assert!(Fixture::pool_threads(&pool_before).contains(&thread_id));

    let (status, response) = fixture
        .patch(
            rated_issue,
            json!({
                "status": "read",
                "rating": 4.5,
                "source": "direct",
                "idempotency_key": "complete-8338-rate-0001"
            }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{response}");
    assert_eq!(response["die_after"], json!(4));
    assert_eq!(response["thread"]["status"], json!("completed"));
    assert_eq!(response["thread"]["issues_remaining"], json!(0));

    let (thread_status, remaining, _, _, _) = fixture.thread_state(thread_id).await;
    assert_eq!(thread_status, "completed");
    assert_eq!(remaining, 0);

    let pool_after = fixture.pool().await;
    assert!(
        pool_after["pool_version"].as_i64().unwrap() > pool_before["pool_version"].as_i64().unwrap(),
        "the completion moved the pool version"
    );
    assert!(
        !Fixture::pool_threads(&pool_after).contains(&thread_id),
        "a completed series leaves the eligible pool"
    );
}

/// Reading-order eligibility: a direct read of a prerequisite releases the
/// dependent series into the eligible pool, and marking the prerequisite
/// unread re-blocks it. The die does not move for the rating-less correction.
#[tokio::test]
async fn direct_read_of_a_prerequisite_unlocks_the_dependent_series() {
    let fixture = Fixture::new("unlock-8338", 2).await;
    let (prerequisite_thread, dependent_thread) = (fixture.threads[0], fixture.threads[1]);
    let prerequisite_issue = fixture.issues[0][0];
    let dependent_issue = fixture.issues[1][0];
    fixture.add_prerequisite(prerequisite_issue, dependent_issue).await;
    fixture.mark_blocked(dependent_thread).await;

    let pool_before = fixture.pool().await;
    let before = Fixture::pool_threads(&pool_before);
    assert!(
        before.contains(&prerequisite_thread),
        "the prerequisite series is eligible"
    );
    assert!(
        !before.contains(&dependent_thread),
        "the dependent series waits on its unread prerequisite"
    );

    let (status, response) = fixture
        .patch(
            prerequisite_issue,
            json!({
                "status": "read",
                "rating": 4.5,
                "source": "direct",
                "idempotency_key": "unlock-8338-rate-0001"
            }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{response}");
    assert_eq!(response["die_after"], json!(4));
    assert!(
        !fixture.thread_state(dependent_thread).await.4,
        "reading the prerequisite clears the dependent thread's blocked flag"
    );
    let pool_after = fixture.pool().await;
    let after = Fixture::pool_threads(&pool_after);
    assert!(
        after.contains(&dependent_thread),
        "the newly unlocked series becomes eligible"
    );
    assert!(
        after.contains(&prerequisite_thread),
        "the prerequisite series keeps its advanced frontier"
    );

    // A rating-less unread is a status correction, not a rating: the die stays.
    let (status, response) = fixture
        .patch(
            prerequisite_issue,
            json!({
                "status": "unread",
                "source": "direct",
                "idempotency_key": "unlock-8338-unread-0001"
            }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{response}");
    assert!(response["die_after"].is_null(), "no rating changed, so no die step");
    assert_eq!(fixture.die().await, 4);
    assert!(
        fixture.thread_state(dependent_thread).await.4,
        "marking the prerequisite unread re-blocks the dependent series"
    );
    let pool_restored = fixture.pool().await;
    assert!(
        !Fixture::pool_threads(&pool_restored).contains(&dependent_thread),
        "the re-blocked series leaves the eligible pool"
    );
}

/// Undo consistently reverses a direct rating: the die returns to the die the
/// reader saw, the issue returns to unread, series progress returns, and the
/// eligible pool recomputes (#8338).
#[tokio::test]
async fn undo_of_a_direct_rating_restores_the_die_read_state_and_eligibility() {
    let fixture = Fixture::new("undo-8338", 2).await;
    let second_thread = fixture.threads[1];
    let rated_issue = fixture.issues[1][0];
    let pool_before = fixture.pool().await;
    let version_before = pool_before["pool_version"].as_i64().unwrap();

    let (status, response) = fixture
        .patch(
            rated_issue,
            json!({
                "status": "read",
                "rating": 4.5,
                "source": "direct",
                "idempotency_key": "undo-8338-rate-0001"
            }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{response}");
    assert_eq!(response["die_after"], json!(4));
    let snapshot_id = response["undo_snapshot_id"]
        .as_i64()
        .expect("the direct rating leaves an undo point");

    let (undo_status, _) = send(
        &fixture.state,
        authed(
            "POST",
            &format!("/api/v2/undo/snapshots/{snapshot_id}/restore"),
            &fixture.token,
            &fixture.csrf,
            None,
        ),
    )
    .await;
    assert_eq!(undo_status, StatusCode::NO_CONTENT);

    assert_eq!(fixture.die().await, 6, "undo restores the pre-rating die");
    let (issue_status, read_at) = fixture.issue_status(rated_issue).await;
    assert_eq!(issue_status, "unread");
    assert!(read_at.is_none(), "the read is reversed");
    let (thread_status, remaining, next_unread, _, _) = fixture.thread_state(second_thread).await;
    assert_eq!(thread_status, "active");
    assert_eq!(remaining, 2, "series progress is reversed");
    assert_eq!(next_unread, Some(rated_issue));

    let pool_after = fixture.pool().await;
    assert!(
        pool_after["pool_version"].as_i64().unwrap() > version_before,
        "the undo recomputed the pool version"
    );
    assert_eq!(
        Fixture::pool_threads(&pool_after),
        vec![fixture.threads[0], second_thread],
        "the restored frontier is eligible again"
    );
}