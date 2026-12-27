#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Capture the production JSON subscriber output, not Vercel's ambient log metadata.

use axum::{body::Body, extract::Request, http::StatusCode};
use comicpile_roll_service::{
    config::Config,
    ingress::{dispatch_router, ingress_app_with_dispatch, BuildInfo},
    router, AppState,
};
use serde_json::Value;
use std::{
    io::{self, Write},
    sync::{Arc, Mutex},
};
use tokio::sync::Barrier;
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

    fn completions(&self) -> Vec<Value> {
        std::str::from_utf8(&self.0.lock().unwrap())
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap()["fields"].clone())
            .filter(|fields| fields["message"] == "request completed")
            .collect()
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
async fn completion_formatter_emits_one_json_line_for_a_probe() {
    let capture = Capture::default();
    let _guard = capture.subscribe();
    let app = ingress_app_with_dispatch(BUILD, || async { StatusCode::NOT_FOUND });
    let request = Request::builder()
        .uri("/api/v2/health?private=omit")
        .header("x-vercel-id", "probe-id")
        .body(Body::empty())
        .unwrap();
    assert_eq!(app.oneshot(request).await.unwrap().status(), StatusCode::OK);
    let lines = capture.completions();
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0]["route"], "/api/v2/health");
    assert_eq!(lines[0]["method"], "GET");
    assert_eq!(lines[0]["request_id"], "probe-id");
    assert_eq!(lines[0]["status"], 200);
    assert!(lines[0]["elapsed_ms"].is_u64());
    // The probe touches no database, and sends no User-Agent (#7614).
    assert_eq!(lines[0]["db_bytes"], 0);
    assert_eq!(lines[0]["agent"], "none");
}

#[tokio::test]
async fn overlapping_dispatches_keep_their_own_request_identity() {
    let config = Config::from_lookup(|key| match key {
        "RUST_ROLL_DATABASE_URL" => Some("postgresql://localhost/unused".into()),
        "RUST_ROLL_JWT_SECRET" => Some("synthetic-ingress-secret".into()),
        _ => None,
    })
    .unwrap();
    let inner = router(Arc::new(AppState::new(config).unwrap()));
    let barrier = Arc::new(Barrier::new(2));
    let app = ingress_app_with_dispatch(BUILD, move |request: Request| {
        let barrier = barrier.clone();
        let inner = inner.clone();
        async move {
            barrier.wait().await;
            dispatch_router(inner, request).await
        }
    });

    let capture = Capture::default();
    let _guard = capture.subscribe();
    let request = |method, path, id| {
        Request::builder()
            .method(method)
            .uri(path)
            .header("x-vercel-id", id)
            .body(Body::empty())
            .unwrap()
    };
    let (a, b) = tokio::join!(
        app.clone()
            .oneshot(request("GET", "/api/unmapped-a", "alpha")),
        app.oneshot(request("POST", "/api/unmapped-b", "beta")),
    );
    assert!(a.unwrap().status().is_client_error());
    assert!(b.unwrap().status().is_client_error());
    let mut lines = capture.completions();
    lines.sort_by_key(|line| line["request_id"].as_str().unwrap().to_owned());
    assert_eq!(lines.len(), 2);
    for (fields, (id, method, route)) in lines.iter().zip([
        ("alpha", "GET", "/api/unmapped-a"),
        ("beta", "POST", "/api/unmapped-b"),
    ]) {
        assert_eq!(fields["request_id"], id);
        assert_eq!(fields["method"], method);
        assert_eq!(fields["route"], route);
        assert!(fields["elapsed_ms"].is_u64());
    }
}
