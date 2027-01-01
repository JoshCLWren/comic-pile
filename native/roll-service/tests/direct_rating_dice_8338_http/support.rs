//! Fixture and request helpers for `direct_rating_dice_8338_http`, split out
//! so the suite stays under the file-size cap while keeping all five #8338
//! scenarios in one test target.

use super::*;

pub(super) fn unique_suffix() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos()
}

pub(super) async fn send(state: &Arc<AppState>, request: Request<Body>) -> (StatusCode, Value) {
    let response = router(state.clone()).oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

pub(super) fn authed(
    method: &str,
    path: &str,
    token: &str,
    csrf: &str,
    body: Option<Value>,
) -> Request<Body> {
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
pub(super) struct Fixture {
    pub(super) state: Arc<AppState>,
    pub(super) token: String,
    pub(super) csrf: String,
    user_id: i32,
    /// Thread ids in queue order.
    pub(super) threads: Vec<i32>,
    /// Issue ids per thread, in position order.
    pub(super) issues: Vec<Vec<i32>>,
    _guard: tokio::sync::MutexGuard<'static, ()>,
}

impl Fixture {
    pub(super) async fn new(prefix: &str, issues_per_thread: usize) -> Self {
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

    pub(super) async fn die(&self) -> i64 {
        let (status, body) = send(
            &self.state,
            authed("GET", "/api/v2/roll/die-state", &self.token, &self.csrf, None),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "die-state: {body}");
        body["die"].as_i64().unwrap()
    }

    pub(super) async fn pool(&self) -> Value {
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

    pub(super) fn pool_threads(pool: &Value) -> Vec<i32> {
        pool["thread_ids"]
            .as_array()
            .unwrap_or_else(|| panic!("thread_ids in {pool}"))
            .iter()
            .map(|value| value.as_i64().unwrap() as i32)
            .collect()
    }

    pub(super) async fn patch(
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
    pub(super) async fn thread_state(
        &self,
        thread_id: i32,
    ) -> (String, i32, Option<i32>, i32, bool) {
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

    pub(super) async fn issue_status(&self, issue_id: i32) -> (String, Option<String>) {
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
    pub(super) async fn add_prerequisite(&self, source_issue_id: i32, target_issue_id: i32) {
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
    pub(super) async fn mark_blocked(&self, thread_id: i32) {
        let conn = self.state.pool.get().await.unwrap();
        conn.execute(
            "UPDATE threads SET is_blocked = true WHERE id = $1 AND user_id = $2",
            &[&thread_id, &self.user_id],
        )
        .await
        .unwrap();
    }
}
