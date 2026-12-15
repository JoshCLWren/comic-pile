#![allow(clippy::unwrap_used, clippy::expect_used)]
//! DB-backed HTTP coverage for the canonical bug-report Create (#5718).
//!
//! These requests go through the mounted router against the disposable
//! canonical schema: authentication, the shared submit flow, the AIP-133
//! response shape and the rate-limit claim are proven end to end. The GitHub
//! call is served by the recording fake outbound client, so no network request
//! is ever made (#5339).

use axum::{
    body::{to_bytes, Body},
    http::{header, HeaderMap, Request, StatusCode},
};
use bytes::Bytes;
use comicpile_roll_service::{config::Config, router, test_support, AppState};
use serde_json::{json, Value};
use std::sync::Arc;
use tower::ServiceExt;

const PASSWORD: &str = "correct-horse-battery";
const CSRF: &str = "bug-reports-csrf";

/// Configured GitHub settings for the duration of one test, restored on drop
/// so the process environment is left exactly as it was found.
struct GitHubEnv {
    previous: Vec<(&'static str, Option<String>)>,
}

impl GitHubEnv {
    fn install() -> Self {
        let values = [
            ("GITHUB_TOKEN", "synthetic-test-token"),
            ("GITHUB_REPO_OWNER", "comic-pile-test"),
            ("GITHUB_REPO_NAME", "synthetic"),
        ];
        let previous = values
            .iter()
            .map(|(name, _)| (*name, std::env::var(name).ok()))
            .collect();
        for (name, value) in values {
            std::env::set_var(name, value);
        }
        Self { previous }
    }
}

impl Drop for GitHubEnv {
    fn drop(&mut self) {
        for (name, previous) in &self.previous {
            match previous {
                Some(value) => std::env::set_var(name, value),
                None => std::env::remove_var(name),
            }
        }
    }
}

async fn database() -> (Arc<AppState>, tokio::sync::MutexGuard<'static, ()>) {
    let url = test_support::database_url().await;
    let state = Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some(test_support::TEST_JWT_SECRET.into()),
            "RUST_ROLL_POOL_SIZE" => Some("4".into()),
            // Registration runs a debug-build bcrypt hash (cost 12) inside the
            // request budget. Under cargo-nextest's parallel load on a small
            // CI runner that hash plus the database phases can exceed the
            // production 10s request timeout, failing the fixture register
            // with a 503 "Request timed out" before the rate-limit flow under
            // test even starts. Bound this fixture's requests generously;
            // the production defaults are unchanged.
            "RUST_ROLL_POOL_TIMEOUT_MS" => Some("10000".into()),
            "RUST_ROLL_REQUEST_TIMEOUT_MS" => Some("30000".into()),
            _ => None,
        })
        .unwrap(),
    ));
    let guard = test_support::reset_for_test(&state).await;
    (state, guard)
}

async fn register(state: &Arc<AppState>, username: &str, client_ip: &str) -> String {
    let response = router(state.clone())
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v2/auth/register")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-forwarded-for", client_ip)
                .body(Body::from(
                    json!({
                        "username": username,
                        "email": format!("{username}@example.com"),
                        "password": PASSWORD,
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 1 << 20).await.unwrap();
    assert_eq!(
        status,
        StatusCode::OK,
        "register failed: {}",
        String::from_utf8_lossy(&bytes)
    );
    let body: Value = serde_json::from_slice(&bytes).unwrap();
    body["access_token"].as_str().unwrap().to_string()
}

async fn post(
    state: &Arc<AppState>,
    token: Option<&str>,
    uri: &str,
    payload: Value,
) -> (StatusCode, HeaderMap, Value) {
    let mut request = Request::builder()
        .method("POST")
        .uri(uri)
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::COOKIE, format!("csrf_token={CSRF}"))
        .header("x-csrf-token", CSRF);
    if let Some(token) = token {
        request = request.header(header::AUTHORIZATION, format!("Bearer {token}"));
    }
    let response = router(state.clone())
        .oneshot(request.body(Body::from(payload.to_string())).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = to_bytes(response.into_body(), 1 << 20).await.unwrap();
    let body = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, headers, body)
}

/// One sequential test owns the database and environment so the rate-limit
/// row seeded by the second half cannot race the successful Create.
#[tokio::test]
async fn create_v2_is_db_backed_and_rate_limited_after_the_claim() {
    let _env = GitHubEnv::install();
    let (state, _guard) = database().await;
    let fake = state
        .recording_fake()
        .expect("test state must install the recording fake outbound client");
    fake.clear();

    let unauthenticated = post(
        &state,
        None,
        "/api/v2/bugReports",
        json!({"title": "Bug", "description": "Details"}),
    )
    .await;
    assert_eq!(unauthenticated.0, StatusCode::UNAUTHORIZED);
    assert!(
        fake.calls().is_empty(),
        "an unauthenticated request must never reach GitHub"
    );

    let token = register(&state, "bug-report-v2-http", "203.0.113.81").await;

    let blank = post(
        &state,
        Some(&token),
        "/api/v2/bugReports",
        json!({"title": "   ", "description": "Details"}),
    )
    .await;
    assert_eq!(blank.0, StatusCode::UNPROCESSABLE_ENTITY, "{blank:?}");
    assert!(
        fake.calls().is_empty(),
        "a rejected request must never reach GitHub"
    );

    fake.push_ok(
        StatusCode::CREATED,
        HeaderMap::new(),
        Bytes::from(
            json!({"html_url": "https://github.com/comic-pile-test/synthetic/issues/4242"})
                .to_string(),
        ),
    );
    let created = post(
        &state,
        Some(&token),
        "/api/v2/bugReports",
        json!({"title": "Bug", "description": "Details"}),
    )
    .await;
    assert_eq!(created.0, StatusCode::CREATED, "{created:?}");
    assert!(
        created.1.get(header::LOCATION).is_none(),
        "no Get method exists, so no dereferenceable Location is published"
    );
    assert_eq!(
        created.2,
        json!({
            "name": "bugReports/4242",
            "id": "4242",
            "issue_url": "https://github.com/comic-pile-test/synthetic/issues/4242",
        })
    );
    assert_eq!(
        fake.calls().len(),
        1,
        "exactly one GitHub issue is created per successful v2 Create"
    );

    let connection = state.pool.get().await.unwrap();
    let consumed: i64 = connection
        .query_one(
            "SELECT count(*) FROM github_issue_submission_limits WHERE user_id = (SELECT id FROM users WHERE username = $1) AND last_submitted_at IS NOT NULL",
            &[&"bug-report-v2-http"],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(consumed, 1, "the successful Create consumes the allowance");
    drop(connection);

    let limited = post(
        &state,
        Some(&token),
        "/api/v2/bugReports",
        json!({"title": "Bug", "description": "Details"}),
    )
    .await;
    assert_eq!(limited.0, StatusCode::TOO_MANY_REQUESTS, "{limited:?}");
    assert!(limited.1.get("retry-after").is_some());
    assert!(limited.1.get("x-ratelimit-reset").is_some());
    assert_eq!(
        fake.calls().len(),
        1,
        "a rate-limited request must not reach GitHub"
    );
    assert!(
        limited.2["detail"]
            .as_str()
            .is_some_and(|detail| detail.contains("one GitHub issue per hour")),
        "{limited:?}"
    );

    // A provider success that cannot name a stable resource must fail the
    // Create with 502 instead of fabricating an AIP-122 resource name.
    let second = register(&state, "bug-report-v2-invalid", "203.0.113.82").await;
    fake.push_ok(
        StatusCode::CREATED,
        HeaderMap::new(),
        Bytes::from(json!({"html_url": "not-a-github-issue-url"}).to_string()),
    );
    let invalid_provider = post(
        &state,
        Some(&second),
        "/api/v2/bugReports",
        json!({"title": "Bug", "description": "Details"}),
    )
    .await;
    assert_eq!(
        invalid_provider.0,
        StatusCode::BAD_GATEWAY,
        "{invalid_provider:?}"
    );
    assert!(
        invalid_provider.2["detail"]
            .as_str()
            .is_some_and(|detail| detail.contains("invalid provider payload")),
        "{invalid_provider:?}"
    );
    assert_eq!(
        fake.calls().len(),
        2,
        "the invalid provider payload makes exactly one additional GitHub call"
    );
}
