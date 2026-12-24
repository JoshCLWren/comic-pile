//! #7944: deterministic DB-backed rating recovery under stale connections,
//! lost responses after commit, and concurrent cold-wake reads.
//!
//! Every scenario uses a real disposable PostgreSQL schema and one
//! byte-transparent fault proxy in front of the reader's pool. Faults fire on
//! exact protocol markers (an `INSERT INTO events` statement, the `COMMIT`
//! completion tag, or a bounded connection hold), never on sleeps against a
//! live database.

#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "rating_retry_idempotency_7944_http/proxy.rs"]
mod proxy;

use axum::{
    body::{to_bytes, Body},
    extract::Request,
    http::{header, StatusCode},
};
use comicpile_roll_service::{
    config::Config,
    ingress::{dispatch_router, ingress_app_with_dispatch, BuildInfo},
    router, test_support, AppState,
};
use proxy::{Fault, FaultProxy};
use serde_json::{json, Value};
use std::{
    io::{self, Write},
    sync::{Arc, Mutex},
    time::Duration,
};
use tower::ServiceExt;

const BUILD: BuildInfo = BuildInfo {
    revision: "test",
    compiler: "test",
    lock_sha256: "test",
    package: "test",
    version: "test",
};

#[derive(Clone, Default)]
struct Capture(Arc<Mutex<Vec<u8>>>);

impl Write for Capture {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0
            .lock()
            .expect("capture lock")
            .extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Capture {
    fn subscribe(&self) -> tracing::subscriber::DefaultGuard {
        let sink = self.clone();
        tracing::subscriber::set_default(
            tracing_subscriber::fmt()
                .json()
                .with_writer(move || sink.clone())
                .finish(),
        )
    }

    fn lines(&self) -> Vec<Value> {
        std::str::from_utf8(&self.0.lock().expect("capture lock"))
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .collect()
    }

    fn events(&self, message: &str) -> Vec<Value> {
        self.lines()
            .into_iter()
            .map(|line| line["fields"].clone())
            .filter(|fields| fields["message"] == message)
            .collect()
    }
}

struct Fixture {
    direct: Arc<AppState>,
    proxied: Arc<AppState>,
    proxy: FaultProxy,
    token: String,
    csrf: String,
    user_id: i32,
    _guard: tokio::sync::MutexGuard<'static, ()>,
}

fn state(url: &str, pool_size: usize, timeout_ms: u64) -> Arc<AppState> {
    let config = Config::from_lookup(|key| match key {
        "RUST_ROLL_DATABASE_URL" => Some(url.into()),
        "RUST_ROLL_JWT_SECRET" => Some(test_support::TEST_JWT_SECRET.into()),
        "RUST_ROLL_POOL_SIZE" => Some(pool_size.to_string()),
        "RUST_ROLL_POOL_TIMEOUT_MS" => Some("10000".into()),
        "RUST_ROLL_REQUEST_TIMEOUT_MS" => Some(timeout_ms.to_string()),
        _ => None,
    })
    .expect("test config");
    Arc::new(test_support::test_app_state(config))
}

async fn fixture(timeout_ms: u64) -> Fixture {
    let url = test_support::database_url().await;
    let direct = state(&url, 2, 30000);
    let guard = test_support::reset_for_test(&direct).await;
    let (token, csrf, user_id) =
        test_support::seeded_user::seed_user(&direct, "rating-retry-7944").await;
    let conn = direct.pool.get().await.expect("seed connection");
    for position in 1..=3 {
        let thread_id: i32 = conn
            .query_one(
                "INSERT INTO threads (user_id, title, issues_remaining, queue_position, \
                 total_issues, reading_progress, status, is_blocked) \
                 VALUES ($1, $2, 2, $3, 2, '0%', 'active', false) RETURNING id",
                &[&user_id, &format!("Series {position}"), &position],
            )
            .await
            .expect("seed thread")
            .get(0);
        for issue_position in 1..=2 {
            conn.execute(
                "INSERT INTO issues (thread_id, position, status, issue_number, created_at) \
                 VALUES ($1, $2, 'unread', $3, NOW())",
                &[&thread_id, &issue_position, &issue_position.to_string()],
            )
            .await
            .expect("seed issue");
        }
        conn.execute(
            "UPDATE threads SET next_unread_issue_id = ( \
                 SELECT id FROM issues WHERE thread_id = $1 AND status = 'unread' \
                 ORDER BY position, id LIMIT 1) WHERE id = $1",
            &[&thread_id],
        )
        .await
        .expect("seed pointer");
    }
    conn.execute(
        "INSERT INTO custom_cbl_lists (user_id, name, mode, created_at, updated_at) \
         VALUES ($1, 'Fixture list', 'loose', NOW(), NOW())",
        &[&user_id],
    )
    .await
    .expect("seed list");
    conn.execute(
        "INSERT INTO custom_cbl_entries (list_id, issue_id, position, created_at) \
         SELECT l.id, i.id, t.queue_position, NOW() \
         FROM custom_cbl_lists l JOIN threads t ON t.user_id = l.user_id \
         JOIN issues i ON i.thread_id = t.id AND i.position = 1 \
         WHERE l.user_id = $1",
        &[&user_id],
    )
    .await
    .expect("seed entries");
    drop(conn);

    let proxy = FaultProxy::start(authority(&url)).await;
    let proxied = state(&redirect(&url, &proxy.address.to_string()), 2, timeout_ms);
    Fixture {
        direct,
        proxied,
        proxy,
        token,
        csrf,
        user_id,
        _guard: guard,
    }
}

fn authority(dsn: &str) -> String {
    let (_, rest) = dsn.split_once("://").expect("URI DSN");
    let tail = rest.rsplit_once('@').map_or(rest, |(_, tail)| tail);
    let slash = tail.find('/').unwrap_or(tail.len());
    let host = &tail[..slash];
    if host.contains(':') {
        host.to_string()
    } else {
        format!("{host}:5432")
    }
}

fn redirect(dsn: &str, host: &str) -> String {
    let (scheme, rest) = dsn.split_once("://").expect("URI DSN");
    let (userinfo, tail) = match rest.rsplit_once('@') {
        Some((userinfo, tail)) => (Some(userinfo), tail),
        None => (None, rest),
    };
    let slash = tail.find('/').unwrap_or(tail.len());
    let path = &tail[slash..];
    match userinfo {
        Some(userinfo) => format!("{scheme}://{userinfo}@{host}{path}"),
        None => format!("{scheme}://{host}{path}"),
    }
}

impl Fixture {
    fn request(&self, method: &str, path: &str, id: &str, body: Option<&Value>) -> Request<Body> {
        let mut builder = Request::builder()
            .method(method)
            .uri(path)
            .header("x-vercel-id", id)
            .header(header::AUTHORIZATION, format!("Bearer {}", self.token))
            .header("x-csrf-token", &self.csrf)
            .header(header::COOKIE, format!("csrf_token={}", self.csrf));
        if let Some(body) = body {
            builder = builder.header(header::CONTENT_TYPE, "application/json");
            builder.body(Body::from(body.to_string())).expect("request")
        } else {
            builder.body(Body::empty()).expect("request")
        }
    }

    fn app(&self) -> axum::Router {
        let inner = router(Arc::clone(&self.proxied));
        ingress_app_with_dispatch(BUILD, move |request: Request| {
            let inner = inner.clone();
            async move { dispatch_router(inner, request).await }
        })
    }

    async fn send(
        &self,
        method: &str,
        path: &str,
        id: &str,
        body: Option<&Value>,
    ) -> (StatusCode, Value) {
        let response = self
            .app()
            .oneshot(self.request(method, path, id, body))
            .await
            .expect("application router is infallible");
        let status = response.status();
        let bytes = to_bytes(response.into_body(), 16 * 1024 * 1024)
            .await
            .expect("response body");
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    async fn db_counts(&self, key: &str) -> (i64, i64, i64) {
        let conn = self.direct.pool.get().await.expect("inspection connection");
        let events: i64 = conn
            .query_one(
                "SELECT count(*) FROM events WHERE user_id = $1 \
                 AND context->>'issue_command_key' = $2",
                &[&self.user_id, &key],
            )
            .await
            .expect("count command events")
            .get(0);
        let ratings: i64 = conn
            .query_one(
                "SELECT count(*) FROM events WHERE user_id = $1 AND type = 'rate' \
                 AND context->>'issue_command_key' = $2",
                &[&self.user_id, &key],
            )
            .await
            .expect("count rating events")
            .get(0);
        let dice: i64 = conn
            .query_one(
                "SELECT count(*) FROM events WHERE user_id = $1 \
                 AND context->>'dice_command' LIKE '%roll_rating%'",
                &[&self.user_id],
            )
            .await
            .expect("count dice steps")
            .get(0);
        drop(conn);
        (events, ratings, dice)
    }

    async fn columns(
        &self,
        sql: &str,
        params: &[&(dyn tokio_postgres::types::ToSql + Sync)],
    ) -> Vec<Value> {
        let conn = self.direct.pool.get().await.expect("inspection connection");
        let rows = conn.query(sql, params).await.expect("inspect database");
        drop(conn);
        rows.iter()
            .map(|row| {
                let mut out = serde_json::Map::new();
                for (i, column) in row.columns().iter().enumerate() {
                    let value: Option<String> = row.try_get(i).ok();
                    out.insert(
                        column.name().to_string(),
                        value.map_or(Value::Null, Value::String),
                    );
                }
                Value::Object(out)
            })
            .collect()
    }
}

fn rating_body(key: &str, rating: f64) -> Value {
    json!({
        "status": "read",
        "rating": rating,
        "source": "roll_offer",
        "idempotency_key": key,
    })
}

/// First attempt loses its `INSERT INTO events` statement, so the transaction
/// never commits. A same-key retry writes exactly one read/rating event, one
/// dice step, one receipt, and preserves the pending Roll selection.
#[tokio::test]
async fn failed_before_commit_then_same_key_retry_commits_once() {
    let fixture = fixture(3000).await;
    let key = "7944-before-commit-key";
    let (status, offer) = fixture
        .send(
            "POST",
            "/api/v2/roll/offer",
            "offer-before",
            Some(&json!({
                "idempotency_key": "7944-offer-before"
            })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{offer}");
    let issue_id = offer["issue_id"].as_i64().expect("offered issue") as i32;
    let body = rating_body(key, 4.5);

    fixture
        .proxy
        .arm(Fault::SeverStatement("INSERT INTO events"));
    let before = fixture.proxy.triggered_count();
    let (status, failed) = fixture
        .send(
            "PATCH",
            &format!("/api/v2/issues/{issue_id}"),
            "rate-fail",
            Some(&body),
        )
        .await;
    fixture.proxy.wait_triggered_after(before).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{failed}");
    assert_eq!(fixture.db_counts(key).await, (0, 0, 0));

    let (status, receipt) = fixture
        .send(
            "PATCH",
            &format!("/api/v2/issues/{issue_id}"),
            "rate-retry",
            Some(&body),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{receipt}");
    assert_eq!(receipt["replayed"], false);
    assert_eq!(receipt["final_rating"], 4.5);
    assert!(receipt["die_after"].is_number());
    assert_eq!(fixture.db_counts(key).await, (1, 1, 1));

    let saved = fixture
        .columns(
            "SELECT context->>'issue_command_receipt'::text AS receipt FROM events \
             WHERE user_id = $1 AND context->>'issue_command_key' = $2",
            &[&fixture.user_id, &key],
        )
        .await;
    assert_eq!(saved.len(), 1);
    let saved_receipt: Value =
        serde_json::from_str(saved[0]["receipt"].as_str().expect("stored receipt")).unwrap();
    assert_eq!(saved_receipt["final_rating"], 4.5);
    assert_eq!(saved_receipt["die_after"], receipt["die_after"]);
    // The consumed roll offer is retired by the single completion event.
    let pending = fixture
        .send(
            "POST",
            "/api/v2/roll/offer",
            "offer-after",
            Some(&json!({
                "idempotency_key": "7944-offer-after",
                "expected_pending_thread_id": offer["thread_id"],
            })),
        )
        .await;
    assert_ne!(pending.1["thread_id"], offer["thread_id"]);
}

/// COMMIT completes in PostgreSQL, then the response is lost. The same-key
/// retry must replay the stored receipt without a second event or dice step.
#[tokio::test]
async fn response_lost_after_commit_replays_receipt_without_double_step() {
    let fixture = fixture(3000).await;
    let key = "7944-lost-response-key";
    let (status, offer) = fixture
        .send(
            "POST",
            "/api/v2/roll/offer",
            "offer-lost",
            Some(&json!({
                "idempotency_key": "7944-offer-lost"
            })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{offer}");
    let issue_id = offer["issue_id"].as_i64().expect("offered issue") as i32;
    let body = rating_body(key, 5.0);

    fixture.proxy.arm(Fault::LoseCommitResponse);
    let before = fixture.proxy.triggered_count();
    let (status, failed) = fixture
        .send(
            "PATCH",
            &format!("/api/v2/issues/{issue_id}"),
            "rate-lost",
            Some(&body),
        )
        .await;
    fixture.proxy.wait_triggered_after(before).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{failed}");
    // The commit was durable even though the client never saw it.
    assert_eq!(fixture.db_counts(key).await, (1, 1, 1));

    let (status, replay) = fixture
        .send(
            "PATCH",
            &format!("/api/v2/issues/{issue_id}"),
            "rate-replay",
            Some(&body),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{replay}");
    assert_eq!(replay["replayed"], true);
    assert_eq!(replay["final_rating"], 5.0);
    assert!(replay["die_after"].is_number());
    let saved = fixture
        .columns(
            "SELECT context->>'issue_command_receipt'::text AS receipt FROM events \
             WHERE user_id = $1 AND context->>'issue_command_key' = $2",
            &[&fixture.user_id, &key],
        )
        .await;
    assert_eq!(saved.len(), 1, "{failed}");
    let stored_receipt: Value =
        serde_json::from_str(saved[0]["receipt"].as_str().expect("stored receipt")).unwrap();
    assert_eq!(replay["die_after"], stored_receipt["die_after"]);
    assert_eq!(fixture.db_counts(key).await, (1, 1, 1));
    let pending = fixture
        .send(
            "POST",
            "/api/v2/roll/offer",
            "offer-replay",
            Some(&json!({
                "idempotency_key": "7944-offer-replay",
                "expected_pending_thread_id": offer["thread_id"],
            })),
        )
        .await;
    assert_ne!(pending.1["thread_id"], offer["thread_id"]);
}

/// Concurrent auth, rating and optional reads during a bounded cold wake share
/// one exact request ID from their completion record back through checkout,
/// probe, lock, snapshot, SQL and commit; the client receives a bounded
/// structured failure instead of a raw timeout, with no retry storm.
#[tokio::test]
async fn concurrent_cold_wake_attributes_phases_and_returns_structured_failure() {
    let fixture = fixture(1200).await;
    let capture = Capture::default();
    let _guard = capture.subscribe();
    let (status, offer) = fixture
        .send(
            "POST",
            "/api/v2/roll/offer",
            "offer-wake",
            Some(&json!({
                "idempotency_key": "7944-offer-wake"
            })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{offer}");
    let issue_id = offer["issue_id"].as_i64().expect("offered issue") as i32;
    let body = rating_body("7944-wake-key", 5.0);

    // Hold new connections for 450 ms: every concurrent request sees the same
    // bounded wake-up delay, well inside the 1,200 ms server budget.
    fixture.proxy.arm(Fault::HoldConnections {
        delay: Duration::from_millis(450),
        count: 8,
    });
    let app = fixture.app();
    let auth = app
        .clone()
        .oneshot(fixture.request("GET", "/api/v2/auth/me", "wake-auth", None));
    let rate = app.clone().oneshot(fixture.request(
        "PATCH",
        &format!("/api/v2/issues/{issue_id}"),
        "wake-rate",
        Some(&body),
    ));
    let ambient =
        app.clone()
            .oneshot(fixture.request("GET", "/api/v2/ambientCovers", "wake-ambient", None));
    let affinity = app.oneshot(fixture.request(
        "GET",
        &format!("/api/v2/issues/{issue_id}/affinity"),
        "wake-affinity",
        None,
    ));
    let holds_before = fixture.proxy.holds_started_count();
    let (_, auth, rate, ambient, affinity) = tokio::join!(
        fixture.proxy.wait_hold_started_after(holds_before),
        auth,
        rate,
        ambient,
        affinity
    );
    let rate_response = rate.expect("rating router call");
    let rate_status = rate_response.status();
    let rate_bytes = to_bytes(rate_response.into_body(), 16 * 1024 * 1024)
        .await
        .expect("rating body");
    let rate_body: Value = serde_json::from_slice(&rate_bytes).unwrap_or(Value::Null);
    assert_eq!(rate_status, StatusCode::OK, "{rate_body}");
    assert_eq!(rate_body["final_rating"], 5.0);
    for response in [auth, ambient, affinity] {
        assert_eq!(response.expect("concurrent call").status(), StatusCode::OK);
    }
    assert_eq!(fixture.db_counts("7944-wake-key").await, (1, 1, 1));

    let completions = capture.events("request completed");
    let by_id = |id: &str| -> Vec<Value> {
        completions
            .iter()
            .filter(|fields| fields["request_id"] == id)
            .cloned()
            .collect()
    };
    let rate_line = by_id("wake-rate");
    assert_eq!(rate_line.len(), 1, "no retry storm on the rating request");
    let phases = rate_line[0]["db_phases"].as_array().expect("db phases");
    let names: Vec<&str> = phases
        .iter()
        .map(|phase| phase["phase"].as_str().unwrap())
        .collect();
    for required in ["checkout", "lock", "snapshot", "sql", "commit"] {
        assert!(
            names.contains(&required),
            "missing phase {required}: {names:?}"
        );
    }
    for phase in phases {
        assert!(phase["elapsed_ms"].is_u64(), "{phase}");
        assert!(phase["offset_ms"].is_u64(), "{phase}");
    }
    for id in ["wake-auth", "wake-rate", "wake-ambient", "wake-affinity"] {
        assert_eq!(by_id(id).len(), 1, "one completion for {id}");
    }
}
