#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Cron-path pooled-socket recovery regression (#7405).
//!
//! The daily release-sync cron takes its first connection from `db::checkout`.
//! A backend PostgreSQL closed while idle must be discarded and replaced before
//! the cron's first statement, so the run still completes and records its row.

use axum::{
    body::to_bytes,
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{config::Config, db, router, test_support, AppState};
use serde_json::Value;
use std::sync::Arc;
use tower::ServiceExt;

fn app_state(url: &str) -> Arc<AppState> {
    let config = Config::from_lookup(|key| match key {
        "RUST_ROLL_DATABASE_URL" => Some(url.into()),
        "RUST_ROLL_JWT_SECRET" => Some(test_support::TEST_JWT_SECRET.into()),
        "RUST_ROLL_POOL_SIZE" => Some("1".into()),
        "RUST_ROLL_REQUEST_TIMEOUT_MS" => Some("30000".into()),
        _ => None,
    })
    .expect("cron pool recovery test config");
    Arc::new(test_support::test_app_state(config))
}

/// Saves and restores one process environment variable for a test.
struct EnvVar {
    key: &'static str,
    previous: Option<String>,
}

impl EnvVar {
    fn set(key: &'static str, value: &str) -> Self {
        let previous = std::env::var(key).ok();
        std::env::set_var(key, value);
        Self { key, previous }
    }
}

impl Drop for EnvVar {
    fn drop(&mut self) {
        match &self.previous {
            Some(value) => std::env::set_var(self.key, value),
            None => std::env::remove_var(self.key),
        }
    }
}

#[tokio::test]
async fn terminated_pooled_backend_recovers_for_release_sync_cron() {
    let _secret = EnvVar::set("CRON_SECRET", "pool-recovery-cron-secret");
    let url = test_support::database_url().await;
    let state = app_state(&url);
    let _db = test_support::reset_for_test(&state).await;

    // Warm the single pooled slot, then terminate its PostgreSQL backend from a
    // separate connection before the cron runs.
    let connection = db::checkout(&state).await.expect("warm pooled slot");
    let pid: i32 = connection
        .query_one("SELECT pg_backend_pid()", &[])
        .await
        .expect("pooled backend pid")
        .get(0);
    drop(connection);
    let killer = app_state(&url);
    let killer_connection = db::checkout(&killer).await.expect("termination connection");
    let terminated: bool = killer_connection
        .query_one("SELECT pg_terminate_backend($1)", &[&pid])
        .await
        .expect("terminate pooled backend")
        .get(0);
    drop(killer_connection);
    assert!(terminated, "the pooled backend must be terminated");

    let response = router(state.clone())
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/api/v2/cron/release-sync")
                .header(header::AUTHORIZATION, "Bearer pool-recovery-cron-secret")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .expect("cron response");
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 1 << 20).await.unwrap();
    let payload: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    assert_eq!(status, StatusCode::OK, "{payload}");
    assert_eq!(payload["status"], "completed", "{payload}");
    assert_eq!(payload["success"], true, "{payload}");

    let connection = db::checkout(&state).await.expect("run record connection");
    let runs: i64 = connection
        .query_one("SELECT count(*) FROM release_sync_runs", &[])
        .await
        .expect("run record count")
        .get(0);
    assert_eq!(runs, 1, "the cron path records its run after recovery");
}
