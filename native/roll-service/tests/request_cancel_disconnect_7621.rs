#![allow(clippy::unwrap_used, clippy::expect_used)]
//! A client that leaves mid-request stops its PostgreSQL work (#7621).
//!
//! Production saw `/creators/summaries` run 10 s after the browser left.
//! Dropping a pooled connection closes only the client socket. The backend
//! keeps running its statement, so the abandoned request still costs the full
//! query. This test serves the real router over TCP, blocks the summaries read
//! behind a table lock, drops the client, and requires the backend statement
//! to stop within one second with a `request cancelled` log line. Requires
//! `RUST_ROLL_TEST_DATABASE_URL` and hard-fails without it.

use comicpile_roll_service::{config::Config, router, test_support};
use serde_json::Value;
use std::{
    io::{self, Write},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

#[derive(Clone, Default)]
struct Capture(Arc<Mutex<Vec<u8>>>);

impl Write for Capture {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Capture {
    fn events(&self, message: &str) -> Vec<Value> {
        std::str::from_utf8(&self.0.lock().unwrap())
            .unwrap()
            .lines()
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .map(|line| line["fields"].clone())
            .filter(|fields| fields["message"] == message)
            .collect()
    }
}

async fn admin_client() -> tokio_postgres::Client {
    let (client, connection) =
        tokio_postgres::connect(&test_support::process_admin_url(), tokio_postgres::NoTls)
            .await
            .unwrap();
    tokio::spawn(connection);
    client
}

/// Backends of the test database, other than `observer`, that wait on a lock.
async fn blocked_backends(observer: &tokio_postgres::Client) -> Vec<i32> {
    observer
        .query(
            "SELECT pid FROM pg_stat_activity \
             WHERE datname = current_database() AND pid <> pg_backend_pid() \
               AND state = 'active' AND wait_event_type = 'Lock'",
            &[],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| row.get(0))
        .collect()
}

async fn still_running(observer: &tokio_postgres::Client, pid: i32) -> bool {
    observer
        .query_opt(
            "SELECT 1 FROM pg_stat_activity WHERE pid = $1 AND state = 'active'",
            &[&pid],
        )
        .await
        .unwrap()
        .is_some()
}

struct Blocked {
    capture: Capture,
    client: tokio::net::TcpStream,
    address: std::net::SocketAddr,
    request: String,
    pid: i32,
    observer: tokio_postgres::Client,
    holder: tokio_postgres::Client,
    server: tokio::task::JoinHandle<()>,
    _logs: tracing::subscriber::DefaultGuard,
    _db: tokio::sync::MutexGuard<'static, ()>,
}

/// Serve the real router, hold the `threads` table lock, and send one
/// summaries read that waits on that lock in PostgreSQL.
async fn blocked_summaries(request_timeout_ms: &str) -> Blocked {
    let capture = Capture::default();
    let sink = capture.clone();
    let logs = tracing::subscriber::set_default(
        tracing_subscriber::fmt()
            .json()
            .with_writer(move || sink.clone())
            .finish(),
    );

    let url = test_support::database_url().await;
    let timeout = request_timeout_ms.to_string();
    let state = Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some("synthetic-request-cancel-secret".into()),
            "RUST_ROLL_POOL_SIZE" => Some("2".into()),
            "RUST_ROLL_POOL_TIMEOUT_MS" => Some("10000".into()),
            "RUST_ROLL_REQUEST_TIMEOUT_MS" => Some(timeout.clone()),
            _ => None,
        })
        .unwrap(),
    ));
    let db = test_support::reset_for_test(&state).await;
    let username = format!("cancel-7621-{}", std::process::id());
    let (token, _csrf, _user_id) = test_support::seeded_user::seed_user(&state, &username).await;

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        axum::serve(listener, router(state)).await.unwrap();
    });

    // Hold the table the summaries read needs, so its statement stays active
    // for as long as the lock holder wants.
    let holder = admin_client().await;
    holder
        .batch_execute("BEGIN; LOCK TABLE threads IN ACCESS EXCLUSIVE MODE")
        .await
        .unwrap();
    let observer = admin_client().await;

    let request = format!(
        "GET /api/v2/creators/summaries?keys=creator:1 HTTP/1.1\r\n\
         Host: localhost\r\nAuthorization: Bearer {token}\r\n\r\n"
    );
    let mut client = tokio::net::TcpStream::connect(address).await.unwrap();
    client.write_all(request.as_bytes()).await.unwrap();

    let waited = Instant::now();
    let pid = loop {
        if let Some(pid) = blocked_backends(&observer).await.first().copied() {
            break pid;
        }
        assert!(
            waited.elapsed() < Duration::from_secs(10),
            "the summaries read never reached the database"
        );
        tokio::time::sleep(Duration::from_millis(25)).await;
    };
    Blocked {
        capture,
        client,
        address,
        request,
        pid,
        observer,
        holder,
        server,
        _logs: logs,
        _db: db,
    }
}

async fn wait_for_events(capture: &Capture, message: &str, since: Instant) -> Vec<Value> {
    loop {
        let events = capture.events(message);
        if !events.is_empty() || since.elapsed() > Duration::from_secs(2) {
            return events;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
}

#[tokio::test]
async fn client_disconnect_cancels_the_postgres_query() {
    let blocked = blocked_summaries("30000").await;
    let (pid, observer) = (blocked.pid, &blocked.observer);

    drop(blocked.client);
    let left = Instant::now();
    while still_running(observer, pid).await {
        assert!(
            left.elapsed() < Duration::from_secs(1),
            "backend {pid} still ran the abandoned summaries statement 1 s after the client left"
        );
        tokio::time::sleep(Duration::from_millis(25)).await;
    }

    let cancelled = wait_for_events(&blocked.capture, "request cancelled", left).await;
    assert_eq!(cancelled.len(), 1, "one cancel log line: {cancelled:?}");
    assert_eq!(cancelled[0]["route"], "/api/v2/creators/summaries");
    assert!(cancelled[0]["elapsed_ms"].as_u64().is_some());
    assert_eq!(cancelled[0]["cancelled_connections"], 1);

    // The cancelled connection never serves the next request in a broken
    // state: the pool discards it and the next read succeeds.
    blocked.holder.batch_execute("ROLLBACK").await.unwrap();
    let mut next = tokio::net::TcpStream::connect(blocked.address)
        .await
        .unwrap();
    next.write_all(blocked.request.as_bytes()).await.unwrap();
    let head = read_head(&mut next).await;
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    blocked.server.abort();
}

async fn read_head(client: &mut tokio::net::TcpStream) -> String {
    let mut response = Vec::new();
    tokio::time::timeout(Duration::from_secs(5), async {
        let mut buffer = [0_u8; 1024];
        loop {
            let read = client.read(&mut buffer).await.unwrap();
            response.extend_from_slice(&buffer[..read]);
            if read == 0 || response.windows(4).any(|window| window == b"\r\n\r\n") {
                break;
            }
        }
    })
    .await
    .expect("the server answers the client");
    String::from_utf8_lossy(&response).into_owned()
}

#[tokio::test]
async fn request_deadline_cancels_the_postgres_query_and_warns_with_the_route() {
    let blocked = blocked_summaries("1500").await;
    let (pid, observer) = (blocked.pid, &blocked.observer);
    let mut client = blocked.client;

    let head = read_head(&mut client).await;
    let answered = Instant::now();
    assert!(head.starts_with("HTTP/1.1 503"), "{head}");

    while still_running(observer, pid).await {
        assert!(
            answered.elapsed() < Duration::from_secs(1),
            "backend {pid} still ran the summaries statement 1 s after its deadline"
        );
        tokio::time::sleep(Duration::from_millis(25)).await;
    }

    let exceeded = wait_for_events(&blocked.capture, "request deadline exceeded", answered).await;
    assert_eq!(exceeded.len(), 1, "{exceeded:?}");
    assert_eq!(exceeded[0]["route"], "/api/v2/creators/summaries");
    assert_eq!(exceeded[0]["timeout_ms"], 1500);
    let cancelled = wait_for_events(&blocked.capture, "request cancelled", answered).await;
    assert_eq!(cancelled.len(), 1, "{cancelled:?}");
    assert_eq!(cancelled[0]["cancelled_connections"], 1);

    blocked.holder.batch_execute("ROLLBACK").await.unwrap();
    blocked.server.abort();
}
