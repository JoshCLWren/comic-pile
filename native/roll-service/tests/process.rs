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

/// Path to the service binary the process tests spawn.
///
/// `CARGO_BIN_EXE_*` is a build-time path. A `cargo nextest archive` consumer
/// (the CI shards) never builds the workspace, so that path does not exist
/// there; nextest exposes the extracted binaries as `NEXTEST_BIN_EXE_*` at run
/// time. Prefer the runtime variables and fall back to cargo's build-time one.
#[cfg(unix)]
fn service_binary() -> std::path::PathBuf {
    for key in [
        "NEXTEST_BIN_EXE_comicpile_roll_service",
        "NEXTEST_BIN_EXE_comicpile-roll-service",
        "CARGO_BIN_EXE_comicpile-roll-service",
    ] {
        if let Some(path) = std::env::var_os(key) {
            return path.into();
        }
    }
    std::path::PathBuf::from(env!("CARGO_BIN_EXE_comicpile-roll-service"))
}

#[cfg(unix)]
fn check_shutdown(incomplete_headers: bool) {
    use std::{
        cell::RefCell,
        io::{Read, Write},
        net::{TcpListener, TcpStream},
        process::{Command, Stdio},
    };
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    drop(listener);
    let mut child = Command::new(service_binary())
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
            .set_read_timeout(Some(
                comicpile_roll_service::test_support::HANG_GUARD_TIMEOUT,
            ))
            .unwrap();
        // #6765: the bare `/health` closure is retired; the typed
        // `/api/v2/health` handler-registered probe is the only liveness
        // route and answers identically without a database.
        const REQUEST: &[u8] = b"GET /api/v2/health?token=private-query-secret HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer private-header-secret\r\nConnection: close\r\n\r\n";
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
        // A local write alone does not prove accept. Pipeline an incomplete
        // request behind a HEAD probe on this very connection. HEAD has no
        // response body, so the empty line completes the server handshake.
        socket
            .set_read_timeout(Some(
                comicpile_roll_service::test_support::HANG_GUARD_TIMEOUT,
            ))
            .unwrap();
        socket
            .write_all(
                b"HEAD /api/v2/health HTTP/1.1\r\nHost: localhost\r\n\r\nGET /api/v2/health HTTP/1.1\r\nHost: ",
            )
            .unwrap();
        let mut reader = std::io::BufReader::new(socket);
        let mut line = String::new();
        std::io::BufRead::read_line(&mut reader, &mut line).unwrap();
        assert!(line.starts_with("HTTP/1.1 200 "));
        loop {
            line.clear();
            let n = std::io::BufRead::read_line(&mut reader, &mut line).unwrap();
            assert_ne!(n, 0, "server closed before completing HEAD");
            if line == "\r\n" {
                break;
            }
            assert!(!line.trim().eq_ignore_ascii_case("connection: close"));
        }
        Some(reader)
    } else {
        None
    };
    assert!(response.starts_with("HTTP/1.1 200"));
    // The typed payload leads with `"status":"ok"` followed by runtime and
    // build/process identity fields, not a bare `{"status":"ok"}` object.
    assert!(response.contains(r#""status":"ok""#));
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
