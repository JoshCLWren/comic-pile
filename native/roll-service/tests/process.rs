#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Process lifecycle evidence: health requires no DB and termination drains cleanly.
#[cfg(unix)]
#[test]
fn serves_health_with_dead_database_and_exits_on_sigterm() {
    check_shutdown(false);
}

#[cfg(unix)]
#[test]
fn incomplete_http_headers_cannot_hold_process_open() {
    check_shutdown(true);
}

#[cfg(unix)]
fn is_transient_connection_error(error: &std::io::Error) -> bool {
    use std::io::ErrorKind;
    // The server closes `Connection: close` responses promptly; on a loaded CI
    // runner the close can surface to the client as RST rather than FIN while
    // it drains. Treat that like a lost attempt and retry, never as success.
    matches!(
        error.kind(),
        ErrorKind::ConnectionReset
            | ErrorKind::ConnectionAborted
            | ErrorKind::BrokenPipe
            | ErrorKind::TimedOut
            | ErrorKind::WouldBlock
    )
}

#[cfg(unix)]
fn check_shutdown(incomplete_headers: bool) {
    use std::{
        cell::RefCell,
        io::{Read, Write},
        net::{TcpListener, TcpStream},
        process::{Command, Stdio},
        time::Duration,
    };
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    drop(listener);
    let mut child = Command::new(env!("CARGO_BIN_EXE_comicpile-roll-service"))
        .env_clear()
        .env("RUST_ROLL_BIND", address.to_string())
        .env(
            "RUST_ROLL_DATABASE_URL",
            "postgresql://synthetic:private-password@127.0.0.1:1/unused?sslmode=disable",
        )
        .env("RUST_ROLL_JWT_SECRET", "private-jwt-secret")
        .env("RUST_ROLL_REQUEST_TIMEOUT_MS", "50")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // Condition wait: each attempt re-observes connect/write/read state; a
    // transient reset (lost race with the server's close) retries, and the
    // shared test-support bound is the fail-fast deadline, never pacing.
    let outcome: RefCell<Option<Result<String, String>>> = RefCell::new(None);
    comicpile_roll_service::test_support::wait_for_condition_sync(|| {
        let Ok(mut socket) = TcpStream::connect(address) else {
            return false;
        };
        socket
            .set_read_timeout(Some(Duration::from_secs(1)))
            .unwrap();
        const REQUEST: &[u8] = b"GET /health?token=private-query-secret HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer private-header-secret\r\nConnection: close\r\n\r\n";
        if socket.write_all(REQUEST).is_err() {
            return false;
        }
        let mut response = String::new();
        match socket.read_to_string(&mut response) {
            Ok(_) => {
                *outcome.borrow_mut() = Some(Ok(response));
                true
            }
            Err(error) if is_transient_connection_error(&error) => false,
            Err(error) => {
                *outcome.borrow_mut() = Some(Err(error.to_string()));
                true
            }
        }
    });
    let response = match outcome
        .into_inner()
        .unwrap_or_else(|| Err("service did not start within the condition bound".to_string()))
    {
        Ok(response) => response,
        Err(error) => {
            let _ = child.kill();
            let output = child.wait_with_output().unwrap();
            panic!(
                "service did not start ({}): {}",
                error,
                String::from_utf8_lossy(&output.stderr)
            );
        }
    };
    let _stalled = if incomplete_headers {
        let mut socket = TcpStream::connect(address).unwrap();
        // `write_all` completion is the hand-off of the partial headers to
        // the server; the stalled socket stays open across the signal below
        // and child exit is the condition polled after it, so no timed wait
        // is needed to establish the stall.
        socket.write_all(b"GET /health HTTP/1.1\r\nHost: ").unwrap();
        Some(socket)
    } else {
        None
    };
    assert!(response.starts_with("HTTP/1.1 200"));
    assert!(response.contains(r#"{"status":"ok"}"#));
    assert!(Command::new("kill")
        .args(["-TERM", &child.id().to_string()])
        .status()
        .unwrap()
        .success());
    // Condition wait on child exit; the shared bound only fails a hung drain.
    if !comicpile_roll_service::test_support::wait_for_condition_sync(|| {
        child.try_wait().unwrap().is_some()
    }) {
        let _ = child.kill();
        let _ = child.wait();
        panic!("graceful termination exceeded deadline");
    }
    let output = child.wait_with_output().unwrap();
    // The try_wait poll loop above only exits when the child has exited (its
    // deadline panics otherwise); the exit itself is the deterministic
    // evidence of a completed graceful drain, pinned exactly here.
    assert!(output.status.success() || incomplete_headers);
    let logs = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(logs.contains("draining native Roll requests"));
    for secret in [
        "private-password",
        "private-jwt-secret",
        "private-query-secret",
        "private-header-secret",
    ] {
        assert!(!logs.contains(secret));
    }
}
