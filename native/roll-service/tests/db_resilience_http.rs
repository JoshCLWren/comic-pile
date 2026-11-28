#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Focused HTTP regressions for issue #6039: transient database failures must
//! be recovered within the existing request budget without duplicating writes.
//!
//! Every failure is injected against a disposable local PostgreSQL database
//! with the canonical committed schema. No production database or provider is
//! contacted.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{config::Config, db, router, test_support, AppState};
use serde_json::{json, Value};
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};
use std::time::{Duration, Instant};
use tower::ServiceExt;

static NEXT_TEST_CLIENT: AtomicUsize = AtomicUsize::new(1);

/// Registration uses bcrypt cost 12. Setup must always run with a normal
/// request budget; a fault budget is applied only to the request under test.
const SETUP_REQUEST_TIMEOUT_MS: u64 = 3000;

/// Initial connection creation on a loaded CI runner can exceed a short pool
/// timeout. Keep create/wait timeouts generous for setup and slot reservation;
/// inject faults with a request-scoped budget instead.
const CI_SAFE_POOL_TIMEOUT_MS: u64 = 5000;

fn unique_suffix() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos()
}

struct Ctx {
    state: Arc<AppState>,
    url: String,
    token: String,
    csrf: String,
    user_id: i32,
    _guard: tokio::sync::MutexGuard<'static, ()>,
}

/// Build a state for one fault scenario against the process's disposable clone.
fn fault_state(
    url: &str,
    pool_size: usize,
    pool_timeout_ms: u64,
    request_timeout_ms: u64,
) -> Arc<AppState> {
    Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.to_string()),
            "RUST_ROLL_JWT_SECRET" => Some("synthetic-db-resilience-secret".into()),
            "RUST_ROLL_POOL_SIZE" => Some(pool_size.to_string()),
            "RUST_ROLL_POOL_TIMEOUT_MS" => Some(pool_timeout_ms.to_string()),
            "RUST_ROLL_REQUEST_TIMEOUT_MS" => Some(request_timeout_ms.to_string()),
            _ => None,
        })
        .unwrap(),
    ))
}

async fn setup(prefix: &str, pool_size: usize, pool_timeout_ms: u64) -> Ctx {
    let url = test_support::database_url().await;
    let state = fault_state(&url, pool_size, pool_timeout_ms, SETUP_REQUEST_TIMEOUT_MS);
    let guard = test_support::reset_for_test(&state).await;
    let username = format!("{prefix}-{}-{}", std::process::id(), unique_suffix());
    let (token, csrf, user_id) = register_user(&state, &username, &url).await;
    Ctx {
        state,
        url,
        token,
        csrf,
        user_id,
        _guard: guard,
    }
}

/// Apply the constrained budget only after seeding is complete.
fn fault_budget(ctx: &mut Ctx, request_timeout_ms: u64) {
    Arc::get_mut(&mut ctx.state)
        .expect("fault state is not shared yet")
        .request_timeout = Duration::from_millis(request_timeout_ms);
}

async fn register_user(state: &Arc<AppState>, username: &str, url: &str) -> (String, String, i32) {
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
    let status = response.status();
    let csrf = response
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|cookie| cookie.to_str().ok())
        .find_map(|cookie| cookie.strip_prefix("csrf_token="))
        .and_then(|cookie| cookie.split(';').next())
        .unwrap_or_else(|| panic!("csrf cookie missing (status {status})"))
        .to_owned();
    let bytes = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let token = body["access_token"].as_str().unwrap().to_owned();
    let (client, connection) = tokio_postgres::connect(url, tokio_postgres::NoTls)
        .await
        .unwrap();
    tokio::spawn(async move {
        let _ = connection.await;
    });
    let user_id: i32 = client
        .query_one("SELECT id FROM users WHERE username = $1", &[&username])
        .await
        .unwrap()
        .get(0);
    (token, csrf, user_id)
}

fn authed(method: &str, uri: &str, token: &str, csrf: &str, body: Option<Value>) -> Request<Body> {
    let builder = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header("x-csrf-token", csrf)
        .header(header::COOKIE, format!("csrf_token={csrf}"));
    match body {
        Some(body) => builder
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .unwrap(),
        None => builder.body(Body::empty()).unwrap(),
    }
}

async fn send(state: &Arc<AppState>, request: Request<Body>) -> (StatusCode, Value) {
    let response = router(state.clone()).oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 256 * 1024).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

/// Run one authenticated request while the sole pool slot is held, then free
/// it mid-flight so the retry must happen in the original request.
async fn recover_after_hold(ctx: &Ctx, request: Request<Body>) -> (StatusCode, Value) {
    let held = db::checkout(&ctx.state)
        .await
        .expect("hold sole connection");
    let state = ctx.state.clone();
    let handle = tokio::spawn(async move { send(&state, request).await });
    tokio::time::sleep(Duration::from_millis(220)).await;
    drop(held);
    handle.await.unwrap()
}

async fn connect_ctx(ctx: &Ctx) -> tokio_postgres::Client {
    let (client, connection) = tokio_postgres::connect(&ctx.url, tokio_postgres::NoTls)
        .await
        .unwrap();
    tokio::spawn(async move {
        let _ = connection.await;
    });
    client
}

async fn seed_thread_issue(ctx: &Ctx) -> (i32, i32) {
    let client = db::checkout(&ctx.state).await.unwrap();
    let thread_id: i32 = client
        .query_one(
            "INSERT INTO threads (user_id, title, format, issues_remaining, queue_position,
                                  status, is_test, is_blocked, queue_position_is_manual, created_at)
             VALUES ($1, 'Resilience Thread', 'Comic', 1, 1, 'active', false, false, true, NOW())
             RETURNING id",
            &[&ctx.user_id],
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
    drop(client);
    (thread_id, issue_id)
}

async fn seed_active_session(ctx: &Ctx, thread_id: i32, issue_id: i32) {
    let client = connect_ctx(ctx).await;
    client
        .execute(
            "INSERT INTO sessions (user_id, started_at, start_die, pending_thread_id,
                                   pending_issue_id, pending_thread_updated_at)
             VALUES ($1, NOW(), 6, $2, $3, NOW())",
            &[&ctx.user_id, &thread_id, &issue_id],
        )
        .await
        .unwrap();
}

async fn keyed_event_count(ctx: &Ctx, key: &str) -> i32 {
    let client = connect_ctx(ctx).await;
    client
        .query_one(
            "SELECT count(*)::int FROM events
             WHERE user_id = $1 AND context->>'issue_command_key' = $2",
            &[&ctx.user_id, &key],
        )
        .await
        .unwrap()
        .get(0)
}

/// Assert durable state after one recovered direct rating: exactly one logical
/// read/rate event, correct rating and progress, no duplicate undo delta, and
/// no dice effect from a direct source.
async fn assert_direct_rating(
    ctx: &Ctx,
    thread_id: i32,
    issue_id: i32,
    key: &str,
    expected_rating: f64,
) {
    let client = connect_ctx(ctx).await;
    let row = client
        .query_one(
            "SELECT count(*)::int,
                    count(*) FILTER (WHERE type='rate' AND rating IS NOT NULL)::int,
                    max(rating),
                    max(issues_read)::int,
                    count(*) FILTER (WHERE die_after IS NOT NULL)::int,
                    (SELECT count(*)::int FROM snapshots s
                       JOIN events e ON e.id = s.event_id
                      WHERE e.context->>'issue_command_key' = $2)
             FROM events
             WHERE user_id = $1 AND context->>'issue_command_key' = $2",
            &[&ctx.user_id, &key],
        )
        .await
        .unwrap();
    assert_eq!(row.get::<_, i32>(0), 1, "exactly one keyed event for {key}");
    assert_eq!(row.get::<_, i32>(1), 1, "exactly one rate event for {key}");
    assert_eq!(row.get::<_, Option<f64>>(2), Some(expected_rating));
    assert_eq!(row.get::<_, Option<i32>>(3), Some(1));
    assert_eq!(
        row.get::<_, i32>(4),
        0,
        "a direct rating must not step the die"
    );
    assert_eq!(
        row.get::<_, i32>(5),
        0,
        "a direct rating without an active session has no undo delta"
    );

    let row = client
        .query_one(
            "SELECT status, read_at IS NOT NULL FROM issues WHERE id = $1",
            &[&issue_id],
        )
        .await
        .unwrap();
    assert_eq!(row.get::<_, String>(0), "read");
    assert!(row.get::<_, bool>(1), "read_at must be durable");

    let row = client
        .query_one(
            "SELECT issues_remaining, reading_progress, status, last_rating
             FROM threads WHERE id = $1",
            &[&thread_id],
        )
        .await
        .unwrap();
    assert_eq!(row.get::<_, i32>(0), 0, "the sole issue was read");
    assert_eq!(row.get::<_, String>(1), "completed");
    assert_eq!(row.get::<_, String>(2), "completed");
    assert_eq!(row.get::<_, Option<f64>>(3), Some(expected_rating));
}

/// Assert durable state after one recovered Roll-offer completion: the dice
/// command and rating event commit together, the undo delta records the die the
/// reader saw, and the pending offer is cleared exactly once.
async fn assert_roll_rating(ctx: &Ctx, thread_id: i32, issue_id: i32, key: &str) {
    let client = connect_ctx(ctx).await;
    let dice_key = format!("roll-rating-{thread_id}-{key}");
    let row = client
        .query_one(
            "SELECT count(*)::int,
                    count(*) FILTER (WHERE die_after = 4)::int,
                    count(*) FILTER (WHERE context->>'dice_command_key' = $3)::int
             FROM events
             WHERE user_id = $1 AND (context->>'issue_command_key' = $2
                                    OR context->>'dice_command_key' = $3)",
            &[&ctx.user_id, &key, &dice_key],
        )
        .await
        .unwrap();
    assert_eq!(
        row.get::<_, i32>(0),
        2,
        "one dice event and one rating event"
    );
    assert_eq!(
        row.get::<_, i32>(1),
        2,
        "the d6 offer steps to d4 for a rating >= 4.0"
    );
    assert_eq!(
        row.get::<_, i32>(2),
        1,
        "the durable dice command must be recorded once"
    );

    let row = client
        .query_one(
            "SELECT count(*)::int, max(s.session_state::text), max(s.thread_states::text)
             FROM snapshots s JOIN events e ON e.id = s.event_id
             WHERE e.user_id = $1 AND e.context->>'issue_command_key' = $2",
            &[&ctx.user_id, &key],
        )
        .await
        .unwrap();
    assert_eq!(
        row.get::<_, i32>(0),
        1,
        "one undo delta for the Roll rating"
    );
    let session_state: String = row.get(1);
    let session_state: Value = serde_json::from_str(&session_state).unwrap();
    assert_eq!(
        session_state["current_die"],
        json!(6),
        "pre-action die is d6"
    );
    let thread_states: String = row.get(2);
    assert!(
        thread_states.contains(&thread_id.to_string()),
        "undo delta must carry the rated thread"
    );

    let pending: i32 = client
        .query_one(
            "SELECT count(*)::int FROM sessions
             WHERE user_id = $1 AND ended_at IS NULL AND pending_issue_id = $2",
            &[&ctx.user_id, &issue_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(pending, 0, "the completed offer must no longer be pending");

    let die: Option<i32> = client
        .query_one(
            "SELECT die_after FROM events
             WHERE user_id = $1 AND type IN ('rate','snooze','undo','unsnooze','manual_die','reset_dice')
             ORDER BY timestamp DESC, id DESC LIMIT 1",
            &[&ctx.user_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(die, Some(4), "current Roll die is d4 after recovery");
}

#[tokio::test]
async fn rating_recovers_from_transient_acquire_timeout_in_original_request() {
    let ctx = setup("db-resilience-rating", 1, 150).await;
    let (thread_id, issue_id) = seed_thread_issue(&ctx).await;
    let key = "6039-transient-acquire";

    let (status, body) = recover_after_hold(
        &ctx,
        authed(
            "PATCH",
            &format!("/api/v2/issues/{issue_id}"),
            &ctx.token,
            &ctx.csrf,
            Some(json!({
                "status": "read",
                "rating": 4.0,
                "source": "direct",
                "idempotency_key": key
            })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["final_rating"].as_f64(), Some(4.0), "{body}");
    assert_eq!(body["read_event_created"].as_bool(), Some(true), "{body}");
    assert_eq!(body["rating_event_created"].as_bool(), Some(true), "{body}");
    assert_eq!(body["replayed"].as_bool(), Some(false), "{body}");
    assert!(
        body["die_after"].is_null(),
        "direct source has no dice effect"
    );
    assert_direct_rating(&ctx, thread_id, issue_id, key, 4.0).await;
}

#[tokio::test]
async fn roll_completion_recovers_and_keeps_exactly_once_effects() {
    let ctx = setup("db-resilience-roll", 1, 150).await;
    let (thread_id, issue_id) = seed_thread_issue(&ctx).await;
    seed_active_session(&ctx, thread_id, issue_id).await;
    let key = "6039-roll-acquire";

    let (status, body) = recover_after_hold(
        &ctx,
        authed(
            "PATCH",
            &format!("/api/v2/issues/{issue_id}"),
            &ctx.token,
            &ctx.csrf,
            Some(json!({
                "status": "read",
                "rating": 4.0,
                "source": "roll_offer",
                "idempotency_key": key
            })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["die_after"].as_i64(), Some(4), "{body}");
    assert_roll_rating(&ctx, thread_id, issue_id, key).await;

    // The response is lost after commit: a client retry with the same key must
    // replay the receipt, never replay the write or step the die again.
    let (status, replay) = send(
        &ctx.state,
        authed(
            "PATCH",
            &format!("/api/v2/issues/{issue_id}"),
            &ctx.token,
            &ctx.csrf,
            Some(json!({
                "status": "read",
                "rating": 4.0,
                "source": "roll_offer",
                "idempotency_key": key
            })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{replay}");
    assert_eq!(replay["replayed"].as_bool(), Some(true), "{replay}");
    assert_roll_rating(&ctx, thread_id, issue_id, key).await;
}

#[derive(Clone, Copy, Debug)]
enum Boundary {
    AcquireBeforeWrite,
    TransactionLockBeforeWrite,
    LostResponseReplay,
}

impl Boundary {
    /// Keep the seeded username under the auth DTO's 50-character bound.
    fn prefix(self) -> &'static str {
        match self {
            Self::AcquireBeforeWrite => "b-acquire",
            Self::TransactionLockBeforeWrite => "b-lock",
            Self::LostResponseReplay => "b-replay",
        }
    }
}

/// Table-driven recovery boundaries for the same rating mutation. Every case
/// must end with one committed event and no duplicate history or side effects.
#[tokio::test]
async fn rating_recovery_boundaries_never_duplicate_effects() {
    for case in [
        Boundary::AcquireBeforeWrite,
        Boundary::TransactionLockBeforeWrite,
        Boundary::LostResponseReplay,
    ] {
        let name = format!("{case:?}");
        let key = format!("6039-boundary-{name}");
        let mut ctx = setup(case.prefix(), 1, CI_SAFE_POOL_TIMEOUT_MS).await;
        let (thread_id, issue_id) = seed_thread_issue(&ctx).await;
        let token = ctx.token.clone();
        let csrf = ctx.csrf.clone();
        let uri = format!("/api/v2/issues/{issue_id}");
        let request = || {
            authed(
                "PATCH",
                &uri,
                &token,
                &csrf,
                Some(json!({
                    "status": "read",
                    "rating": 4.0,
                    "source": "direct",
                    "idempotency_key": key
                })),
            )
        };

        match case {
            Boundary::AcquireBeforeWrite => {
                let (status, body) = recover_after_hold(&ctx, request()).await;
                assert_eq!(status, StatusCode::OK, "{name}: {body}");
            }
            Boundary::TransactionLockBeforeWrite => {
                // A confirmed rollback before the first write: hold the reader's
                // advisory lock from an independent transaction, let the request
                // deadline expire, release, then retry with the same key.
                fault_budget(&mut ctx, 300);
                // The blocker needs a CI-safe budget to establish its own
                // connection; the constrained budget below applies only to the
                // request under test.
                let blocker_state = fault_state(
                    &ctx.url,
                    1,
                    CI_SAFE_POOL_TIMEOUT_MS,
                    SETUP_REQUEST_TIMEOUT_MS,
                );
                let blocker = db::checkout(&blocker_state).await.unwrap();
                blocker.batch_execute("BEGIN").await.unwrap();
                blocker
                    .execute("SELECT pg_advisory_xact_lock($1)", &[&(ctx.user_id as i64)])
                    .await
                    .unwrap();
                let started = Instant::now();
                let (status, body) = send(&ctx.state, request()).await;
                assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{name}: {body}");
                assert!(
                    started.elapsed() < Duration::from_millis(1500),
                    "transaction failure must stay bounded: {:?}",
                    started.elapsed()
                );
                assert_eq!(
                    keyed_event_count(&ctx, &key).await,
                    0,
                    "no pre-write effect"
                );
                blocker.batch_execute("ROLLBACK").await.unwrap();
                drop(blocker);

                fault_budget(&mut ctx, SETUP_REQUEST_TIMEOUT_MS);
                let (status, body) = send(&ctx.state, request()).await;
                assert_eq!(status, StatusCode::OK, "{name}: {body}");
                assert_eq!(body["replayed"].as_bool(), Some(false), "{body}");
            }
            Boundary::LostResponseReplay => {
                let (status, body) = send(&ctx.state, request()).await;
                assert_eq!(status, StatusCode::OK, "{name}: {body}");
                let (status, replay) = send(&ctx.state, request()).await;
                assert_eq!(status, StatusCode::OK, "{name}: {replay}");
                assert_eq!(replay["replayed"].as_bool(), Some(true), "{replay}");
            }
        }
        assert_direct_rating(&ctx, thread_id, issue_id, &key, 4.0).await;
    }
}

#[tokio::test]
async fn shared_deadline_recovery_covers_distinct_route_families() {
    let cases: &[(&str, &str, &str, Option<Value>)] = &[
        ("auth-read", "GET", "/api/v2/auth/me", None),
        ("issue-read", "GET", "/api/v2/issues/{issue_id}", None),
        ("tag-read", "GET", "/api/v2/tags", None),
        (
            "rating-write",
            "PATCH",
            "/api/v2/issues/{issue_id}",
            Some(json!({
                "status": "read",
                "rating": 3.5,
                "source": "direct",
                "idempotency_key": "6039-family-rating"
            })),
        ),
    ];
    for (family, method, path, body) in cases {
        let ctx = setup(&format!("db-family-{family}"), 1, CI_SAFE_POOL_TIMEOUT_MS).await;
        let (_thread_id, issue_id) = seed_thread_issue(&ctx).await;
        let uri = path.replace("{issue_id}", &issue_id.to_string());
        let (status, response) = recover_after_hold(
            &ctx,
            authed(method, &uri, &ctx.token, &ctx.csrf, body.clone()),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{family}: {response}");
    }
}

#[tokio::test]
async fn sustained_acquire_failure_returns_bounded_503() {
    let mut ctx = setup("db-resilience-sustained", 1, CI_SAFE_POOL_TIMEOUT_MS).await;
    let (_thread_id, issue_id) = seed_thread_issue(&ctx).await;
    // Reserve the only pool slot with the CI-safe pool timeout, then bound only
    // the request under test. bcrypt cost 12 alone can exceed 500 ms.
    let _held = ctx.state.pool.get().await.expect("hold sole connection");
    fault_budget(&mut ctx, 500);

    let started = Instant::now();
    let (status, body) = send(
        &ctx.state,
        authed(
            "PATCH",
            &format!("/api/v2/issues/{issue_id}"),
            &ctx.token,
            &ctx.csrf,
            Some(json!({
                "status": "read",
                "rating": 3.0,
                "source": "direct",
                "idempotency_key": "6039-sustained"
            })),
        ),
    )
    .await;
    let elapsed = started.elapsed();
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
    assert!(elapsed < Duration::from_millis(2000), "elapsed={elapsed:?}");
    assert_eq!(keyed_event_count(&ctx, "6039-sustained").await, 0);
    assert!(
        ctx.state.pool.status().size <= 1,
        "no connection leak on exhaustion"
    );
}

/// Healthy-traffic baseline for the recovery path. The probe comparison used by
/// `pool_recovery.rs` is complemented here by end-to-end authenticated request
/// timings with and without the canonical checkout contract.
#[tokio::test]
async fn healthy_request_latency_is_measured_with_and_without_recovery() {
    let ctx = setup("db-resilience-latency", 2, CI_SAFE_POOL_TIMEOUT_MS).await;
    // Only the recovery flag differs from the canonical state; both get the
    // same CI-safe pool timeout so a fresh connection is not the variable.
    let mut control = fault_state(
        &ctx.url,
        2,
        CI_SAFE_POOL_TIMEOUT_MS,
        SETUP_REQUEST_TIMEOUT_MS,
    );
    Arc::get_mut(&mut control)
        .expect("control state is not shared")
        .connection_recovery = false;

    let mut recovery_samples = Vec::new();
    let mut control_samples = Vec::new();
    for _ in 0..9 {
        let request = || authed("GET", "/api/v2/auth/me", &ctx.token, &ctx.csrf, None);
        let started = Instant::now();
        let (status, body) = send(&ctx.state, request()).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        recovery_samples.push(started.elapsed());

        let started = Instant::now();
        let (status, body) = send(&control, request()).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        control_samples.push(started.elapsed());
    }
    recovery_samples.sort_unstable();
    control_samples.sort_unstable();
    let recovery_median = recovery_samples[recovery_samples.len() / 2];
    let control_median = control_samples[control_samples.len() / 2];
    println!(
        "auth/me median with recovery {:?}, without recovery {:?} (9 samples each)",
        recovery_median, control_median
    );
    assert!(
        recovery_median < control_median + Duration::from_millis(250),
        "canonical checkout must not materially slow healthy traffic: {recovery_median:?} vs {control_median:?}"
    );
}

/// Concurrent demand must share one bounded recovery window rather than each
/// request resetting the deadline or amplifying retries against a down pool.
#[tokio::test]
async fn concurrent_demand_under_failing_dependency_is_bounded() {
    let ctx = setup("db-resilience-concurrent", 2, CI_SAFE_POOL_TIMEOUT_MS).await;
    let held_first = db::checkout(&ctx.state)
        .await
        .expect("hold first pool slot");
    let held_second = db::checkout(&ctx.state)
        .await
        .expect("hold second pool slot");

    let started = Instant::now();
    let mut handles = Vec::new();
    for _ in 0..6 {
        let state = ctx.state.clone();
        let request = authed("GET", "/api/v2/auth/me", &ctx.token, &ctx.csrf, None);
        handles.push(tokio::spawn(async move { send(&state, request).await }));
    }
    tokio::time::sleep(Duration::from_millis(220)).await;
    drop(held_first);
    drop(held_second);

    for handle in handles {
        let (status, body) = handle.await.unwrap();
        assert_eq!(status, StatusCode::OK, "{body}");
    }
    assert!(
        started.elapsed() < Duration::from_millis(3000),
        "concurrent recovery must stay bounded: {:?}",
        started.elapsed()
    );
    assert!(
        ctx.state.pool.status().size <= 2,
        "concurrent recovery must not leak connections"
    );
}

/// Permanent input/ownership failures must keep their existing wire status,
/// write nothing and never be relabeled as transient availability failures.
#[tokio::test]
async fn permanent_input_errors_are_not_retried_or_relabeled() {
    let ctx = setup("db-resilience-permanent", 1, CI_SAFE_POOL_TIMEOUT_MS).await;
    let (_thread_id, issue_id) = seed_thread_issue(&ctx).await;

    for _ in 0..2 {
        let (status, body) = send(
            &ctx.state,
            authed(
                "PATCH",
                &format!("/api/v2/issues/{issue_id}"),
                &ctx.token,
                &ctx.csrf,
                Some(json!({
                    "status": "read",
                    "rating": 6.0,
                    "source": "direct",
                    "idempotency_key": "6039-invalid-rating"
                })),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
        assert_eq!(keyed_event_count(&ctx, "6039-invalid-rating").await, 0);
    }

    let (status, body) = send(
        &ctx.state,
        authed(
            "PATCH",
            "/api/v2/issues/99999999",
            &ctx.token,
            &ctx.csrf,
            Some(json!({
                "status": "read",
                "rating": 4.0,
                "source": "direct",
                "idempotency_key": "6039-foreign-issue"
            })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    assert_eq!(keyed_event_count(&ctx, "6039-foreign-issue").await, 0);
}
