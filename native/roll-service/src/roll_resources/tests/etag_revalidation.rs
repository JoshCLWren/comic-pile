use super::{ints, Fixture, STORED_EPOCH};
use crate::db;
use axum::{
    body::{to_bytes, Body},
    http::{header, HeaderValue, Request, StatusCode},
    response::Response,
    Router,
};
use deadpool_postgres::Object;
use serde_json::Value;
use tower::ServiceExt;

/// Drive a conditional GET carrying `If-None-Match` and return the response.
async fn conditional_get(
    app: &Router,
    uri: &str,
    token: Option<&str>,
    etag: &HeaderValue,
) -> Response {
    let mut builder = Request::builder().method("GET").uri(uri);
    if let Some(token) = token {
        builder = builder.header("authorization", format!("Bearer {token}"));
    }
    builder = builder.header(header::IF_NONE_MATCH, etag);
    app.clone()
        .oneshot(builder.body(Body::empty()).unwrap())
        .await
        .unwrap()
}

#[tokio::test]
async fn die_state_and_eligible_ids_support_private_etag_revalidation() {
    let Some(fixture) = Fixture::start().await else {
        return;
    };
    let token = fixture.token("reader-one", "reader-one-jti", STORED_EPOCH);

    // --- GET /api/v2/roll/die-state ---
    // First successful GET: 200, private no-cache, credential Vary, an ETag.
    let (status, headers, body) = fixture
        .get_raw("/api/v2/roll/die-state", Some(&token))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers[header::CACHE_CONTROL], "private, no-cache");
    assert_eq!(headers[header::VARY], "Authorization, Cookie");
    let etag_die = headers[header::ETAG].clone();
    assert!(etag_die.to_str().unwrap_or_default().starts_with("W/\""));
    assert_eq!(body["die"], 4);

    // Unchanged conditional GET: 304 and no body.
    let response = conditional_get(
        &fixture.app,
        "/api/v2/roll/die-state",
        Some(&token),
        &etag_die,
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_MODIFIED);
    assert!(to_bytes(response.into_body(), 4096)
        .await
        .unwrap()
        .is_empty());

    // Changed committed die: 200 with current JSON and a different ETag.
    let connection = db::checkout(&fixture.state).await.expect("die seed");
    connection
        .execute(
            "INSERT INTO events (user_id, type, die_after, timestamp) VALUES ($1, 'manual_die', $2, '2026-12-01 09:00:00+00')",
            &[&1i32, &6i32],
        )
        .await
        .expect("seed changed die");
    drop(Object::take(connection));

    let response = conditional_get(
        &fixture.app,
        "/api/v2/roll/die-state",
        Some(&token),
        &etag_die,
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let headers = response.headers().clone();
    let bytes = to_bytes(response.into_body(), 4096).await.unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    assert_eq!(
        body["die"], 6,
        "the changed die is reflected in the response"
    );
    assert_ne!(
        headers[header::ETAG],
        etag_die,
        "a changed representation rotates the ETag"
    );
    assert_eq!(headers[header::CACHE_CONTROL], "private, no-cache");

    // --- GET /api/v2/roll/eligible-issue-ids ---
    // First successful GET: 200, private no-cache, credential Vary, an ETag.
    let (status, headers, body) = fixture
        .get_raw("/api/v2/roll/eligible-issue-ids", Some(&token))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers[header::CACHE_CONTROL], "private, no-cache");
    assert_eq!(headers[header::VARY], "Authorization, Cookie");
    let etag_eligible = headers[header::ETAG].clone();
    assert!(!ints(&body, "issue_ids").is_empty());

    // Unchanged conditional GET: 304 and no body.
    let response = conditional_get(
        &fixture.app,
        "/api/v2/roll/eligible-issue-ids",
        Some(&token),
        &etag_eligible,
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_MODIFIED);
    assert!(to_bytes(response.into_body(), 4096)
        .await
        .unwrap()
        .is_empty());

    // Changed browser snooze variant: 200 with current JSON and a different ETag.
    let response = conditional_get(
        &fixture.app,
        "/api/v2/roll/eligible-issue-ids?snoozed=20,30",
        Some(&token),
        &etag_eligible,
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let headers = response.headers();
    assert_ne!(
        headers[header::ETAG],
        etag_eligible,
        "a changed snooze variant rotates the ETag"
    );
    assert_eq!(headers[header::CACHE_CONTROL], "private, no-cache");

    // --- unauthenticated and revoked credentials cannot be revalidated to 304 ---
    let response = conditional_get(&fixture.app, "/api/v2/roll/die-state", None, &etag_die).await;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");

    let revoked = fixture.token("reader-one", "revoked-jti", STORED_EPOCH);
    let response = conditional_get(
        &fixture.app,
        "/api/v2/roll/die-state",
        Some(&revoked),
        &etag_die,
    )
    .await;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
}
