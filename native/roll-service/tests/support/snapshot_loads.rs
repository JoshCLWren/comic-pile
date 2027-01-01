//! Shared deterministic 1,000-series library for the READ_ONCE_PLAN children
//! (#7779, C1 in `docs/READ_ONCE_PLAN.md`).
//!
//! [`Library::start`] resets the canonical disposable schema, seeds the same
//! library on every run and mounts the application router. A request is then
//! driven through that router inside the existing
//! [`db::snapshot_cost::measure`] scope, so callers get the same
//! `db_snapshot_queries`/`db_snapshot_result_bytes` counters the ingress logs,
//! with no second counter:
//!
//! * [`Library::get`] returns [`Measured`] with `snapshot.loads` and
//!   `snapshot.bytes`.
//! * [`Library::assert_read_once`] is the one call a later child uses to
//!   assert `loads <= 1` and `bytes <= 100_000`.
//!
//! The seeded shape is fixed by the constants below: no clock, random value or
//! sequence order beyond explicit inserts, so two identical requests always
//! report identical bytes.

#![allow(clippy::unwrap_used, clippy::expect_used, dead_code)]

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{
    config::Config, db, db::snapshot_cost, router, test_support, AppState,
};
use serde_json::Value;
use std::sync::Arc;
use tower::ServiceExt;

/// Series (threads) in the fixture library.
pub const SERIES: i32 = 1_000;
/// Issues in every series. Ten is a representative run length and stays far
/// below the snapshot caps (`MAX_SNAPSHOT_ISSUES` is 32,768).
pub const ISSUES_PER_SERIES: i32 = 10;
/// The READ_ONCE_PLAN budget: one action loads the snapshot at most once.
pub const READ_ONCE_LOAD_BUDGET: u64 = 1;
/// The READ_ONCE_PLAN budget: one action moves at most 100 KB.
pub const READ_ONCE_BYTE_BUDGET: u64 = 100_000;

/// Snapshot loads (measured statements) and bytes (returned payload) for one
/// request, named as `docs/READ_ONCE_PLAN.md` states the budget.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SnapshotLoads {
    pub loads: u64,
    pub bytes: u64,
}

impl SnapshotLoads {
    fn from_cost(cost: snapshot_cost::SnapshotCost) -> Self {
        Self {
            loads: cost.queries,
            bytes: cost.result_bytes,
        }
    }

    /// Assert the READ_ONCE_PLAN budget for this request.
    pub fn assert_read_once(self) {
        assert!(
            self.loads <= READ_ONCE_LOAD_BUDGET,
            "snapshot loads {} exceed the read-once budget {}",
            self.loads,
            READ_ONCE_LOAD_BUDGET
        );
        assert!(
            self.bytes <= READ_ONCE_BYTE_BUDGET,
            "snapshot bytes {} exceed the {} byte budget",
            self.bytes,
            READ_ONCE_BYTE_BUDGET
        );
    }
}

/// One measured request: status, snapshot cost, actual database wire
/// bytes read by its checked-out connections (#8358; zero on pools that
/// do not count plain connections), and decoded JSON body.
pub struct Measured {
    pub status: StatusCode,
    pub snapshot: SnapshotLoads,
    pub wire_bytes: u64,
    pub body: Value,
}

impl Measured {
    /// Assert the R8 wire-byte budget for this request (#8358). Fails on
    /// an unmeasured (zero) result instead of passing silently.
    pub fn assert_wire_budget(&self, scenario: &str) {
        test_support::db_transfer::assert_wire_budget(scenario, self.wire_bytes);
    }
}

/// The seeded library, an authenticated reader, and the serialized database.
///
/// Hold the value for the whole test: dropping it releases the canonical
/// schema for the next test.
pub struct Library {
    state: Arc<AppState>,
    token: String,
    csrf: String,
    user_id: i32,
    _database: tokio::sync::MutexGuard<'static, ()>,
}

impl Library {
    /// Reset the canonical schema and seed the 1,000-series library.
    pub async fn start() -> Self {
        Self::start_inner(false).await
    }

    /// [`Self::start`] on a pool that counts actual database wire bytes
    /// on the plain disposable test database (#8358), so `wire_bytes`
    /// is a real measurement rather than the TLS-only counter's zero.
    pub async fn start_counted() -> Self {
        Self::start_inner(true).await
    }

    async fn start_inner(counted: bool) -> Self {
        let url = test_support::database_url().await;
        let config = Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some(test_support::TEST_JWT_SECRET.into()),
            "RUST_ROLL_POOL_SIZE" => Some("4".into()),
            // Fixture-only budget (cf. #7068): a 1,000-series whole-library
            // snapshot in a debug build is far slower than the production
            // request timeout. Production defaults are untouched.
            "RUST_ROLL_POOL_TIMEOUT_MS" => Some("30000".into()),
            "RUST_ROLL_REQUEST_TIMEOUT_MS" => Some("60000".into()),
            _ => None,
        })
        .expect("fixture config");
        let state = Arc::new(if counted {
            test_support::db_transfer::counting_app_state(config)
        } else {
            test_support::test_app_state(config)
        });
        let database = test_support::reset_for_test(&state).await;
        let (token, csrf, user_id) =
            test_support::seeded_user::seed_user(&state, "snapshot-loads-reader").await;
        let library = Self {
            state,
            token,
            csrf,
            user_id,
            _database: database,
        };
        library.seed().await;
        library
    }

    /// Save a one-hour snooze for one of the reader's series.
    pub async fn snooze(&self, thread_id: i32) {
        let client = self.state.pool.get().await.expect("fixture connection");
        client
            .execute(
                "INSERT INTO thread_snoozes (user_id, thread_id, snoozed_until)
                 VALUES ($1, $2, now() + interval '1 hour')",
                &[&self.user_id, &thread_id],
            )
            .await
            .expect("save the snooze");
    }

    /// The reader seeded into the fixture.
    pub fn user_id(&self) -> i32 {
        self.user_id
    }

    /// The mounted application state, for a child that needs its own SQL.
    pub fn state(&self) -> &Arc<AppState> {
        &self.state
    }

    /// Seed the fixed library: 1,000 active series with ten unread issues
    /// each and one loose Reading List holding the first issue of every
    /// series.
    async fn seed(&self) {
        let connection = db::checkout(&self.state).await.expect("seed connection");
        let series = connection
            .execute(
                "INSERT INTO threads
                     (user_id, title, format, issues_remaining, queue_position,
                      status, created_at, total_issues, reading_progress)
                 SELECT $1, 'Snapshot Series ' || n, 'Comic', $2, n, 'active',
                        TIMESTAMPTZ '2026-01-01 00:00:00+00', $2, '0%'
                 FROM generate_series(1, $3) AS n",
                &[&self.user_id, &ISSUES_PER_SERIES, &SERIES],
            )
            .await
            .expect("seed series");
        assert_eq!(
            series, SERIES as u64,
            "the fixture is exactly {SERIES} series"
        );
        let issues = connection
            .execute(
                "INSERT INTO issues (thread_id, issue_number, status, created_at, position)
                 SELECT t.id, p::text, 'unread',
                        TIMESTAMPTZ '2026-01-01 00:00:00+00', p
                 FROM threads t CROSS JOIN generate_series(1, $2) AS p
                 WHERE t.user_id = $1",
                &[&self.user_id, &ISSUES_PER_SERIES],
            )
            .await
            .expect("seed issues");
        assert_eq!(
            issues,
            (SERIES * ISSUES_PER_SERIES) as u64,
            "every series has {ISSUES_PER_SERIES} issues"
        );
        let pointers = connection
            .execute(
                "UPDATE threads t
                 SET next_unread_issue_id = (
                     SELECT i.id FROM issues i
                     WHERE i.thread_id = t.id AND i.status = 'unread'
                     ORDER BY i.position, i.id LIMIT 1)
                 WHERE t.user_id = $1",
                &[&self.user_id],
            )
            .await
            .expect("seed next unread pointers");
        assert_eq!(
            pointers, SERIES as u64,
            "every series gets a frontier pointer"
        );
        let entries = connection
            .execute(
                "WITH list AS (
                     INSERT INTO custom_cbl_lists (user_id, name, created_at, updated_at)
                     VALUES ($1, 'Snapshot fixture list',
                             TIMESTAMPTZ '2026-01-01 00:00:00+00',
                             TIMESTAMPTZ '2026-01-01 00:00:00+00')
                     RETURNING id
                 )
                 INSERT INTO custom_cbl_entries (list_id, issue_id, position, created_at)
                 SELECT list.id, first_issue.id, t.queue_position,
                        TIMESTAMPTZ '2026-01-01 00:00:00+00'
                 FROM list
                 JOIN threads t ON t.user_id = $1
                 JOIN LATERAL (
                     SELECT i.id FROM issues i
                     WHERE i.thread_id = t.id
                     ORDER BY i.position, i.id LIMIT 1
                 ) first_issue ON TRUE",
                &[&self.user_id],
            )
            .await
            .expect("seed reading list");
        assert_eq!(
            entries, SERIES as u64,
            "the list holds one issue per series"
        );
        drop(connection);
    }

    /// An authenticated JSON request, including the CSRF pair a write needs.
    pub fn request(&self, method: &str, path: &str, body: Option<&Value>) -> Request<Body> {
        let builder = Request::builder()
            .method(method)
            .uri(path)
            .header(header::AUTHORIZATION, format!("Bearer {}", self.token))
            .header("x-csrf-token", &self.csrf)
            .header(header::COOKIE, format!("csrf_token={}", self.csrf));
        match body {
            Some(body) => builder
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(body.to_string()))
                .expect("request"),
            None => builder.body(Body::empty()).expect("request"),
        }
    }

    /// Add `count` unrelated series (numbered from `first_new_series`)
    /// to the same reader, for ADR R9 growth-invariance measurements:
    /// actions bound to an existing series or die must not read more
    /// database bytes after the library grows tenfold (#8358).
    pub async fn grow_unrelated_series(&self, first_new_series: i32, count: i32) {
        let connection = db::checkout(&self.state).await.expect("growth connection");
        let last = first_new_series + count - 1;
        let series = connection
            .execute(
                "INSERT INTO threads
                     (user_id, title, format, issues_remaining, queue_position,
                      status, created_at, total_issues, reading_progress)
                 SELECT $1, 'Snapshot Series ' || n, 'Comic', $2, n, 'active',
                        TIMESTAMPTZ '2026-01-01 00:00:00+00', $2, '0%'
                 FROM generate_series($3::int, $4::int) AS n",
                &[&self.user_id, &ISSUES_PER_SERIES, &first_new_series, &last],
            )
            .await
            .expect("seed growth series");
        assert_eq!(series, count as u64, "growth adds {count} series");
        let issues = connection
            .execute(
                "INSERT INTO issues (thread_id, issue_number, status, created_at, position)
                 SELECT t.id, p::text, 'unread',
                        TIMESTAMPTZ '2026-01-01 00:00:00+00', p
                 FROM threads t CROSS JOIN generate_series(1, $2) AS p
                 WHERE t.user_id = $1 AND t.queue_position >= $3",
                &[&self.user_id, &ISSUES_PER_SERIES, &first_new_series],
            )
            .await
            .expect("seed growth issues");
        assert_eq!(
            issues,
            (count * ISSUES_PER_SERIES) as u64,
            "every growth series has {ISSUES_PER_SERIES} issues"
        );
        let pointers = connection
            .execute(
                "UPDATE threads t
                 SET next_unread_issue_id = (
                     SELECT i.id FROM issues i
                     WHERE i.thread_id = t.id AND i.status = 'unread'
                     ORDER BY i.position, i.id LIMIT 1)
                 WHERE t.user_id = $1 AND t.queue_position >= $2",
                &[&self.user_id, &first_new_series],
            )
            .await
            .expect("seed growth pointers");
        assert_eq!(pointers, count as u64, "every growth series gets a pointer");
        drop(connection);
    }

    /// Drive one request through the router and measure its snapshot
    /// cost plus the database wire bytes its connections read (#8358).
    pub async fn send(&self, request: Request<Body>) -> Measured {
        let measured = db::transfer::measure(
            snapshot_cost::measure(router(self.state.clone()).oneshot(request)),
        )
        .await;
        let ((response, cost), wire_bytes) = measured;
        let response = response.expect("the application router is infallible");
        let status = response.status();
        let bytes = to_bytes(response.into_body(), 16 * 1024 * 1024)
            .await
            .expect("response body");
        Measured {
            status,
            snapshot: SnapshotLoads::from_cost(cost),
            wire_bytes,
            body: serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        }
    }

    /// `GET path` as the seeded reader.
    pub async fn get(&self, path: &str) -> Measured {
        self.send(self.request("GET", path, None)).await
    }

    /// `GET path`, then assert the READ_ONCE_PLAN budget in one call.
    pub async fn assert_read_once(&self, path: &str) -> Measured {
        let measured = self.get(path).await;
        assert_eq!(measured.status, StatusCode::OK, "{path}: {}", measured.body);
        measured.snapshot.assert_read_once();
        measured
    }
}
