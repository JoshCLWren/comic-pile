#![allow(clippy::unwrap_used, clippy::expect_used)]
//! The request completion line reports the database bytes the request read
//! (#7614). Bytes are counted on TLS connections only, so this test needs a
//! local server with `ssl = on`:
//!
//! - `RUST_ROLL_TEST_TLS_DATABASE_URL`: that server, with `sslmode=require`.
//! - `SSL_CERT_FILE`: its certificate, so the production TLS settings trust it.
//!
//! Without that topology this test returns early; that skip is *not* a
//! passing budget measurement (#8358). R8/R9 enforcement for ordinary
//! reader actions runs on the plain disposable test database through
//! `tests/db_transfer_budget_8358.rs`, whose counting connector measures
//! non-TLS wire bytes and fails on a zero result.

use axum::{body::Body, extract::Request, http::StatusCode, response::IntoResponse};
use comicpile_roll_service::{
    config::Config,
    db,
    ingress::{ingress_app_with_dispatch, BuildInfo},
    AppState,
};
use comicpile_roll_service::test_support::db_transfer::counting_app_state;
use serde_json::Value;
use std::{
    io::{self, Write},
    sync::{Arc, Mutex},
};
use tower::ServiceExt;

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

const BUILD: BuildInfo = BuildInfo {
    revision: "test",
    compiler: "test",
    lock_sha256: "test",
    package: "test",
    version: "test",
};

#[tokio::test]
async fn completion_lines_report_the_same_bytes_for_the_same_read() {
    let Ok(url) = std::env::var("RUST_ROLL_TEST_TLS_DATABASE_URL") else {
        return;
    };
    let config = Config::from_lookup(|key| match key {
        "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
        "RUST_ROLL_JWT_SECRET" => Some("synthetic-ingress-secret".into()),
        _ => None,
    })
    .unwrap();
    let state = Arc::new(AppState::new(config).unwrap());
    let app = ingress_app_with_dispatch(BUILD, move |_request: Request| {
        let state = state.clone();
        async move {
            let connection = db::checkout(&state).await.expect("TLS connection");
            let row = connection
                .query_one("SELECT repeat('x', 20000)", &[])
                .await
                .unwrap();
            assert_eq!(row.get::<_, String>(0).len(), 20_000);
            StatusCode::NO_CONTENT.into_response()
        }
    });

    let capture = Capture::default();
    let writer = capture.clone();
    let subscriber = tracing_subscriber::fmt()
        .json()
        .with_writer(move || writer.clone())
        .finish();
    let _guard = tracing::subscriber::set_default(subscriber);
    for _ in 0..3 {
        let request = Request::builder()
            .uri("/api/v2/transfer-probe/42")
            .header("user-agent", "curl/8.5.0")
            .body(Body::empty())
            .unwrap();
        assert_eq!(
            app.clone().oneshot(request).await.unwrap().status(),
            StatusCode::NO_CONTENT
        );
    }
    let text = String::from_utf8(capture.0.lock().unwrap().clone()).unwrap();
    let lines: Vec<Value> = text
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap()["fields"].clone())
        .filter(|fields| fields["message"] == "request completed")
        .collect();
    let bytes: Vec<u64> = lines
        .iter()
        .map(|fields| fields["db_bytes"].as_u64().unwrap())
        .collect();
    assert_eq!(lines.len(), 3);
    assert!(lines.iter().all(|fields| fields["agent"] == "script"));
    assert!(
        bytes.iter().all(|bytes| (20_000..21_000).contains(bytes)),
        "the 20,000-byte result is counted, with little overhead: {bytes:?}"
    );
    // The first exchange on a new connection differs by a few dozen bytes.
    assert_eq!(bytes[1], bytes[2], "the same read logs the same bytes");
}
