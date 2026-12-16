#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Exercise the production server lifecycle with controlled in-flight handlers.
use axum::{routing::get, Router};
use comicpile_roll_service::{config::Config, serve, test_support, AppState};
use std::{sync::Arc, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::{oneshot, Notify},
};

/// Fixture request timeout for the lifecycle handlers: the in-flight
/// handlers finish or stay pending by construction, never by this budget,
/// and the paused-time drain test derives its deadline from it through
/// `serve` (request timeout plus the production drain grace).
const LIFECYCLE_REQUEST_TIMEOUT: Duration = Duration::from_millis(20);

fn state() -> Arc<AppState> {
    let mut config = Config::from_lookup(|key| match key {
        "RUST_ROLL_DATABASE_URL" => Some("postgresql://localhost/unused".into()),
        "RUST_ROLL_JWT_SECRET" => Some("synthetic-secret".into()),
        _ => None,
    })
    .unwrap();
    config.request_timeout = LIFECYCLE_REQUEST_TIMEOUT;
    Arc::new(test_support::test_app_state(config))
}

#[tokio::test]
async fn active_request_finishes_before_shutdown_closes_pool() {
    let state = state();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let started = Arc::new(Notify::new());
    let release = Arc::new(Notify::new());
    let app = Router::new().route(
        "/work",
        get({
            let started = started.clone();
            let release = release.clone();
            move || {
                let started = started.clone();
                let release = release.clone();
                async move {
                    started.notify_one();
                    release.notified().await;
                    "finished work"
                }
            }
        }),
    );
    let (stop, stopped) = oneshot::channel();
    let server = tokio::spawn(serve(listener, app, state.clone(), async {
        let _ = stopped.await;
    }));
    let mut socket = TcpStream::connect(address).await.unwrap();
    socket
        .write_all(b"GET /work HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
        .await
        .unwrap();
    tokio::time::timeout(test_support::HANG_GUARD_TIMEOUT, started.notified())
        .await
        .unwrap();
    stop.send(()).unwrap();
    // Condition wait: entering graceful drain closes the listener, so a
    // refused fresh connection proves the shutdown was observed before the
    // negative checkpoints below (which are then race-free: the handler is
    // still pending on `release`, so a finished server or closed pool now
    // can only mean the drain dropped active work).
    test_support::wait_for_condition("server entered graceful drain", || {
        Box::pin(async move {
            match TcpStream::connect(address).await {
                Ok(_) => false,
                Err(error) => error.kind() == std::io::ErrorKind::ConnectionRefused,
            }
        })
    })
    .await;
    assert!(
        !server.is_finished(),
        "active work was dropped during drain"
    );
    assert!(!state.pool.is_closed());
    release.notify_one();
    let mut response = String::new();
    tokio::time::timeout(
        test_support::HANG_GUARD_TIMEOUT,
        socket.read_to_string(&mut response),
    )
    .await
    .unwrap()
    .unwrap();
    assert!(response.contains("finished work"));
    assert!(
        tokio::time::timeout(test_support::HANG_GUARD_TIMEOUT, server)
            .await
            .unwrap()
            .unwrap()
            .is_ok()
    );
    assert!(state.pool.is_closed());
}

/// Paused logical time: the handler never finishes, so the server can only
/// complete when the drain deadline fires — the exact
/// `"shutdown drain deadline exceeded"` outcome is produced by that timeout
/// arm and by no other path. The `!is_finished` checkpoint runs while logical
/// time is frozen with the handler still pending, so it cannot pass or fail
/// based on wall-clock scheduling.
#[tokio::test(start_paused = true)]
async fn hard_deadline_stops_work_that_never_finishes() {
    let state = state();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let started = Arc::new(Notify::new());
    let app = Router::new().route(
        "/stalled",
        get({
            let started = started.clone();
            move || {
                let started = started.clone();
                async move {
                    started.notify_one();
                    std::future::pending::<&'static str>().await
                }
            }
        }),
    );
    let (stop, stopped) = oneshot::channel();
    let server = tokio::spawn(serve(listener, app, state.clone(), async {
        let _ = stopped.await;
    }));
    let mut socket = TcpStream::connect(address).await.unwrap();
    socket
        .write_all(b"GET /stalled HTTP/1.1\r\nHost: localhost\r\n\r\n")
        .await
        .unwrap();
    // The handler has started and stays pending forever; awaiting its
    // notification directly is the deterministic synchronization point.
    started.notified().await;
    stop.send(()).unwrap();
    assert!(
        !server.is_finished(),
        "server finished before the drain deadline while work was still pending"
    );
    let result = tokio::time::timeout(test_support::HANG_GUARD_TIMEOUT, server)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(result, Err("shutdown drain deadline exceeded"));
    assert!(state.pool.is_closed());
    drop(socket);
}
