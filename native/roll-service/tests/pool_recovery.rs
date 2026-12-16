#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Pooled-socket recovery regressions (#4732).
//!
//! A pooled PostgreSQL socket can be half-open after an idle freeze or platform
//! pause: `is_closed` is false and the driver only learns otherwise when the
//! first statement hangs or the peer resets. `db::checkout` now proves the
//! socket with a bounded read-only probe before any handler statement, so the
//! retry never replays handler SQL, a write, or an audit event.
//!
//! The clean `pg_terminate_backend` fixture is not enough on its own: PostgreSQL
//! closes the socket early, so deadpool discards it before the handler runs and
//! the recovery branch is never exercised (#4578). The fault proxy below drops
//! the next client write on an established, apparently healthy connection. The
//! same armed proxy is then used with recovery disabled to prove the failure it
//! prevents.
//!
//! Every database assertion uses the disposable canonical Alembic schema from
//! `test_support`, never a hand-written approximation, and never production.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{config::Config, db, router, test_support, threads, AppState};
use serde_json::{json, Value};
use std::{
    net::SocketAddr,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    },
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
};
use tower::ServiceExt;

const PASSWORD: &str = "correct-horse-battery";

fn state_with_recycling(
    url: &str,
    pool_size: usize,
    connection_recovery: bool,
    request_timeout_ms: u64,
    recycling_method: deadpool_postgres::RecyclingMethod,
) -> Arc<AppState> {
    let config = Config::from_lookup(|key| match key {
        "RUST_ROLL_DATABASE_URL" => Some(url.into()),
        "RUST_ROLL_JWT_SECRET" => Some(test_support::TEST_JWT_SECRET.into()),
        "RUST_ROLL_POOL_SIZE" => Some(pool_size.to_string()),
        "RUST_ROLL_REQUEST_TIMEOUT_MS" => Some(request_timeout_ms.to_string()),
        _ => None,
    })
    .expect("pool recovery test config");
    let mut state = test_support::test_app_state_with_recycling(config, recycling_method);
    state.connection_recovery = connection_recovery;
    Arc::new(state)
}

/// A disposable schema, an authenticated reader, and a fault proxy in front of
/// the reader's single pool slot.
struct Fixture {
    direct: Arc<AppState>,
    proxied: Arc<AppState>,
    proxy: FaultProxy,
    token: String,
    csrf: String,
    user_id: i32,
    _db: tokio::sync::MutexGuard<'static, ()>,
}

async fn fixture(connection_recovery: bool) -> Fixture {
    fixture_with_recycling(
        connection_recovery,
        deadpool_postgres::RecyclingMethod::Fast,
    )
    .await
}

async fn fixture_with_recycling(
    connection_recovery: bool,
    recycling_method: deadpool_postgres::RecyclingMethod,
) -> Fixture {
    let url = test_support::database_url().await;
    let direct = state_with_recycling(
        &url,
        2,
        true,
        30000,
        deadpool_postgres::RecyclingMethod::Fast,
    );
    let _db = test_support::reset_for_test(&direct).await;
    let (token, csrf, user_id) = register(&direct, "pool-reader").await;
    seed_threads(&direct, user_id).await;
    let proxy = FaultProxy::start(authority(&url)).await;
    let proxied = state_with_recycling(
        &redirect(&url, &proxy.address.to_string()),
        1,
        connection_recovery,
        5000,
        recycling_method,
    );
    Fixture {
        direct,
        proxied,
        proxy,
        token,
        csrf,
        user_id,
        _db,
    }
}

#[path = "pool_recovery/register.rs"]
mod register;
#[path = "pool_recovery/retry_observer.rs"]
mod retry_observer;

use register::register;

async fn user_id(state: &Arc<AppState>, username: &str) -> i32 {
    let connection = db::checkout(state).await.expect("identity connection");
    connection
        .query_one("SELECT id FROM users WHERE username = $1", &[&username])
        .await
        .expect("registered identity")
        .get(0)
}

async fn seed_threads(state: &Arc<AppState>, owner: i32) {
    let connection = db::checkout(state).await.expect("seed connection");
    for id in 1..=3 {
        connection
            .execute(
                "INSERT INTO threads (id, user_id, title, issues_remaining, status, \
                 queue_position, is_blocked) \
                 VALUES ($1, $2, $3, 1, 'active', $1, false)",
                &[&id, &owner, &format!("Thread {id}")],
            )
            .await
            .expect("seed thread");
    }
    drop(connection);
}

async fn positions(state: &Arc<AppState>, owner: i32) -> Vec<(i32, i32)> {
    let connection = db::checkout(state).await.expect("positions connection");
    let rows = connection
        .query(
            "SELECT id, queue_position FROM threads WHERE user_id = $1 \
             AND status = 'active' AND queue_position >= 1 ORDER BY queue_position, id",
            &[&owner],
        )
        .await
        .expect("read positions");
    drop(connection);
    rows.iter().map(|row| (row.get(0), row.get(1))).collect()
}

async fn reorder_events(state: &Arc<AppState>) -> i64 {
    let connection = db::checkout(state).await.expect("event connection");
    let row = connection
        .query_one("SELECT count(*) FROM events WHERE type = 'reorder'", &[])
        .await
        .expect("count reorder events");
    drop(connection);
    row.get(0)
}

async fn send(
    state: &Arc<AppState>,
    auth: (&str, &str),
    method: &str,
    path: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let (token, csrf) = auth;
    let mut builder = Request::builder()
        .method(method)
        .uri(path)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header("x-csrf-token", csrf)
        .header(header::COOKIE, format!("csrf_token={csrf}"));
    if body.is_some() {
        builder = builder.header(header::CONTENT_TYPE, "application/json");
    }
    let response = router(state.clone())
        .oneshot(
            builder
                .body(body.map_or_else(Body::empty, |value| Body::from(value.to_string())))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 1 << 20).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

async fn get_threads(fixture: &Fixture) -> (StatusCode, Value) {
    send(
        &fixture.proxied,
        (&fixture.token, &fixture.csrf),
        "GET",
        "/api/v2/threads",
        None,
    )
    .await
}

async fn get_me(fixture: &Fixture) -> (StatusCode, Value) {
    send(
        &fixture.proxied,
        (&fixture.token, &fixture.csrf),
        "GET",
        "/api/v2/auth/me",
        None,
    )
    .await
}

async fn patch_position(fixture: &Fixture, thread_id: i32, position: i32) -> (StatusCode, Value) {
    send(
        &fixture.proxied,
        (&fixture.token, &fixture.csrf),
        "PATCH",
        &format!("/api/v2/queue-entries/{thread_id}"),
        Some(json!({"position": position})),
    )
    .await
}

/// Run exactly `samples` sequential checkouts and return how many succeeded.
async fn checkout_n_times(state: &Arc<AppState>, samples: usize) -> usize {
    let mut succeeded = 0;
    for _ in 0..samples {
        let connection = db::checkout(state).await.expect("checkout");
        drop(connection);
        succeeded += 1;
    }
    succeeded
}

/// The PostgreSQL backend pid serving one checkout from `state`'s pool.
async fn pooled_backend_pid_for(state: &Arc<AppState>) -> i32 {
    let connection = db::checkout(state).await.expect("pid connection");
    connection
        .query_one("SELECT pg_backend_pid()", &[])
        .await
        .expect("pooled backend pid")
        .get(0)
}

/// A byte-transparent TCP proxy that can sever the next client statement.
///
/// It forwards startup, TLS negotiation and authentication untouched. Once
/// armed, the next client-to-server write is dropped and both sockets close, so
/// the driver sees a transport failure on exactly that statement while the
/// connection still looked healthy at checkout.
struct FaultProxy {
    address: SocketAddr,
    drops: Arc<AtomicUsize>,
}

impl FaultProxy {
    async fn start(upstream: String) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind fault proxy");
        let address = listener.local_addr().expect("fault proxy address");
        let drops = Arc::new(AtomicUsize::new(0));
        let drop_counter = drops.clone();
        tokio::spawn(async move {
            while let Ok((client, _)) = listener.accept().await {
                let upstream = upstream.clone();
                let drop_counter = drop_counter.clone();
                tokio::spawn(async move { forward(client, &upstream, drop_counter).await });
            }
        });
        Self { address, drops }
    }

    /// Sever the next client statement on an already-established connection.
    fn sever_next_statement(&self) {
        self.drops.store(1, Ordering::SeqCst);
    }
}

async fn forward(client: TcpStream, upstream: &str, drops: Arc<AtomicUsize>) {
    let Ok(server) = TcpStream::connect(upstream).await else {
        return;
    };
    let (mut client_read, mut client_write) = client.into_split();
    let (mut server_read, mut server_write) = server.into_split();
    let client_to_server = async {
        let mut buffer = [0u8; 16 * 1024];
        loop {
            let read = match client_read.read(&mut buffer).await {
                Ok(0) | Err(_) => return,
                Ok(read) => read,
            };
            if drops.load(Ordering::SeqCst) > 0 {
                drops.fetch_sub(1, Ordering::SeqCst);
                // Drop this statement without forwarding it and close both
                // sockets: the driver fails the statement, not the checkout.
                return;
            }
            if server_write.write_all(&buffer[..read]).await.is_err() {
                return;
            }
        }
    };
    let server_to_client = async {
        let mut buffer = [0u8; 16 * 1024];
        loop {
            let read = match server_read.read(&mut buffer).await {
                Ok(0) | Err(_) => return,
                Ok(read) => read,
            };
            if client_write.write_all(&buffer[..read]).await.is_err() {
                return;
            }
        }
    };
    tokio::select! {
        _ = client_to_server => {}
        _ = server_to_client => {}
    }
}

/// Split a URI DSN into its authority and a copy pointing at another host.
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

#[test]
fn redirect_preserves_credentials_database_and_options() {
    assert_eq!(
        authority("postgresql://reader:secret@db.example:5444/app?sslmode=disable"),
        "db.example:5444"
    );
    assert_eq!(
        redirect(
            "postgresql://reader:secret@db.example:5444/app?sslmode=disable",
            "127.0.0.1:1234"
        ),
        "postgresql://reader:secret@127.0.0.1:1234/app?sslmode=disable"
    );
}

/// An authenticated read recovers when a pooled socket fails its first
/// statement. The page statement, which also folds authentication, is issued
/// exactly once: only the read-only probe is retried.
#[tokio::test]
async fn authenticated_read_recovers_when_a_pooled_socket_fails_its_first_statement() {
    let fixture = fixture(true).await;
    let (status, body) = get_threads(&fixture).await;
    assert_eq!(status, StatusCode::OK, "{body}");

    let issued = threads::PAGE_STATEMENTS_ISSUED.load(Ordering::Relaxed);
    fixture.proxy.sever_next_statement();
    let (status, body) = get_threads(&fixture).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        threads::PAGE_STATEMENTS_ISSUED.load(Ordering::Relaxed) - issued,
        1,
        "recovery must retry only the probe, never replay the handler statement"
    );
}

/// An authenticated write recovers without a 500 and commits exactly once.
#[tokio::test]
async fn authenticated_write_recovers_and_commits_exactly_once() {
    let fixture = fixture(true).await;
    let (status, body) = get_threads(&fixture).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        positions(&fixture.direct, fixture.user_id).await,
        vec![(1, 1), (2, 2), (3, 3)]
    );

    fixture.proxy.sever_next_statement();
    let (status, body) = patch_position(&fixture, 1, 3).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        positions(&fixture.direct, fixture.user_id).await,
        vec![(2, 1), (3, 2), (1, 3)]
    );
    assert_eq!(
        reorder_events(&fixture.direct).await,
        1,
        "the recovered write records exactly one reorder event"
    );
}

/// The same armed proxy proves the regression: with recovery disabled the first
/// statement fails and the reader gets the existing transient database envelope,
/// not a 500.
///
/// Uses `RecyclingMethod::Fast` so pool recycling does not consume the fault before the
/// handler's first statement, which this negative control is meant to exercise (#4732).
#[tokio::test]
async fn recovery_disabled_surfaces_the_transient_unavailable_envelope() {
    let fixture = fixture_with_recycling(false, deadpool_postgres::RecyclingMethod::Fast).await;
    let (status, body) = get_threads(&fixture).await;
    assert_eq!(status, StatusCode::OK, "{body}");

    fixture.proxy.sever_next_statement();
    let (status, body) = get_threads(&fixture).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
    assert_eq!(body["error"]["code"], "database_unavailable", "{body}");
    assert_eq!(body["error"]["status"], "SERVICE_UNAVAILABLE", "{body}");
}

/// Authentication state is a credential question; a dead socket is availability.
/// The reader must be told to retry, not signed out.
///
/// Uses `RecyclingMethod::Fast` so pool recycling does not consume the fault before the
/// handler's first statement, which this negative control is meant to exercise (#4732).
#[tokio::test]
async fn authentication_reports_unavailability_not_a_false_logout() {
    let fixture = fixture_with_recycling(false, deadpool_postgres::RecyclingMethod::Fast).await;
    let (status, body) = get_me(&fixture).await;
    assert_eq!(status, StatusCode::OK, "{body}");

    fixture.proxy.sever_next_statement();
    let (status, body) = get_me(&fixture).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
    assert_ne!(status, StatusCode::UNAUTHORIZED, "{body}");
    assert_eq!(body["error"]["code"], "database_unavailable", "{body}");
}

/// A cleanly terminated pooled backend immediately before an authenticated read
/// must not surface a 500.
#[tokio::test]
async fn terminated_pooled_backend_recovers_for_authenticated_read() {
    let fixture = fixture(true).await;
    let pid = pooled_backend_pid(&fixture).await;
    terminate_pooled_backend(&fixture, pid).await;

    // No successful request ran before the termination: the read itself meets
    // the dead pooled socket and must still succeed.
    let (status, body) = get_threads(&fixture).await;
    assert_eq!(status, StatusCode::OK, "{body}");
}

/// The same termination immediately before a write, with no warm read.
#[tokio::test]
async fn terminated_pooled_backend_recovers_for_authenticated_write() {
    let fixture = fixture(true).await;
    let pid = pooled_backend_pid(&fixture).await;
    terminate_pooled_backend(&fixture, pid).await;

    let (status, body) = patch_position(&fixture, 1, 3).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        positions(&fixture.direct, fixture.user_id).await,
        vec![(2, 1), (3, 2), (1, 3)]
    );
    assert_eq!(
        reorder_events(&fixture.direct).await,
        1,
        "the write that met the terminated backend commits exactly once"
    );
}

/// Warm the single proxied pool slot and return its backend identity.
async fn pooled_backend_pid(fixture: &Fixture) -> i32 {
    let connection = db::checkout(&fixture.proxied)
        .await
        .expect("backend pid connection");
    let pid: i32 = connection
        .query_one("SELECT pg_backend_pid()", &[])
        .await
        .expect("pooled backend pid")
        .get(0);
    drop(connection);
    pid
}

async fn terminate_pooled_backend(fixture: &Fixture, pid: i32) {
    let killer = db::checkout(&fixture.direct)
        .await
        .expect("termination connection");
    let terminated: bool = killer
        .query_one("SELECT pg_terminate_backend($1)", &[&pid])
        .await
        .expect("terminate the pooled backend")
        .get(0);
    drop(killer);
    assert!(terminated, "the pooled backend must be terminated");
}

/// The probe must not turn checkout into a per-checkout reconnect: exactly
/// `samples` checkouts succeed from the same warmed backend pid on both the
/// probing pool and the raw Fast baseline — no wall-clock measurement.
#[tokio::test]
async fn checkout_reuses_the_warmed_backend_without_reconnecting() {
    let url = test_support::database_url().await;
    let direct = state_with_recycling(
        &url,
        2,
        true,
        5000,
        deadpool_postgres::RecyclingMethod::Fast,
    );
    let _db = test_support::reset_for_test(&direct).await;
    let recovered = state_with_recycling(
        &url,
        2,
        true,
        5000,
        deadpool_postgres::RecyclingMethod::Fast,
    );
    let raw = state_with_recycling(
        &url,
        2,
        false,
        5000,
        deadpool_postgres::RecyclingMethod::Fast,
    );
    // Warm both pools and pin the backend pid each one serves from.
    drop(db::checkout(&recovered).await.expect("warm recovered"));
    drop(db::checkout(&raw).await.expect("warm raw"));
    let recovered_pid = pooled_backend_pid_for(&recovered).await;
    let raw_pid = pooled_backend_pid_for(&raw).await;

    let samples = 40;
    assert_eq!(checkout_n_times(&recovered, samples).await, samples);
    assert_eq!(checkout_n_times(&raw, samples).await, samples);
    assert_eq!(pooled_backend_pid_for(&recovered).await, recovered_pid);
    assert_eq!(pooled_backend_pid_for(&raw).await, raw_pid);
}

/// A transient pool-acquisition failure (no socket available within the pool
/// deadline) is recovered by retrying acquisition inside the same bounded budget
/// as probe failures, so a first checkout that exhausts the pool succeeds
/// instead of surfacing a 503 (#6039).
#[tokio::test]
async fn transient_pool_acquisition_failure_is_retried_within_the_request_budget() {
    let url = test_support::database_url().await;
    let config = Config::from_lookup(|key| match key {
        "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
        "RUST_ROLL_JWT_SECRET" => Some(test_support::TEST_JWT_SECRET.into()),
        "RUST_ROLL_POOL_SIZE" => Some("1".into()),
        "RUST_ROLL_POOL_TIMEOUT_MS" => Some("500".into()),
        "RUST_ROLL_REQUEST_TIMEOUT_MS" => Some("5000".into()),
        _ => None,
    })
    .expect("pool acquisition recovery test config");
    let state = Arc::new(test_support::test_app_state(config));
    let _db = test_support::reset_for_test(&state).await;

    // Hold the single pool slot so the first acquisition times out.
    let held = db::checkout(&state)
        .await
        .expect("hold the single pool slot");

    // Run the checkout under test. Its first acquisition fails after pool
    // timeout (500 ms); the retry waits for the slot we are about to free.
    let retries = retry_observer::acquire_retry_counter();
    let retries_before = retries.load(Ordering::SeqCst);
    let checkout_state = state.clone();
    let handle = tokio::spawn(async move { db::checkout(&checkout_state).await });

    // Condition wait: production warns once per failed attempt before its
    // backoff, so that warning proves attempt one failed; release the slot.
    retry_observer::wait_for_first_acquire_retry(&retries, retries_before).await;
    drop(held);

    let result = handle.await.expect("checkout task must not panic");
    assert!(
        result.is_ok(),
        "transient acquisition failure must be retried: {result:?}"
    );
    drop(result.unwrap());
}

/// A sustained pool-acquisition failure returns a bounded 503 instead of
/// retrying forever (#6039).
#[tokio::test]
async fn sustained_pool_acquisition_failure_returns_database_unavailable() {
    let url = test_support::database_url().await;
    let config = Config::from_lookup(|key| match key {
        "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
        "RUST_ROLL_JWT_SECRET" => Some(test_support::TEST_JWT_SECRET.into()),
        "RUST_ROLL_POOL_SIZE" => Some("1".into()),
        "RUST_ROLL_POOL_TIMEOUT_MS" => Some("1000".into()),
        "RUST_ROLL_REQUEST_TIMEOUT_MS" => Some("3000".into()),
        _ => None,
    })
    .expect("sustained acquisition failure test config");
    let state = Arc::new(test_support::test_app_state(config));
    let _db = test_support::reset_for_test(&state).await;

    // Hold the single pool slot for the whole test so every acquisition times
    // out; after CHECKOUT_ATTEMPTS transient attempts the checkout must report
    // unavailability instead of looping forever.
    let held = db::checkout(&state)
        .await
        .expect("hold the single pool slot");

    let result = db::checkout(&state)
        .await
        .expect_err("sustained acquisition failure must not succeed");
    assert!(
        result.is_database_unavailable(),
        "sustained failure must classify as database unavailable, not {result:?}"
    );
    drop(held);
}
