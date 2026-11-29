#![allow(clippy::unwrap_used, clippy::expect_used)]
//! DB-backed HTTP regressions for the authenticated cover image proxy (#6104).
//!
//! These hit the real mounted router against the disposable canonical schema
//! with a real registered session. Upstream is the recording fake outbound
//! client, so no test opens a socket.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::outbound::RecordingFakeOutbound;
use comicpile_roll_service::{config::Config, router, test_support, AppState};
use serde_json::{json, Value};
use std::sync::Arc;
use tower::ServiceExt;

const PASSWORD: &str = "correct-horse-battery";

fn state(url: &str) -> Arc<AppState> {
    Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.into()),
            "RUST_ROLL_JWT_SECRET" => Some(test_support::TEST_JWT_SECRET.into()),
            "RUST_ROLL_POOL_SIZE" => Some("4".into()),
            _ => None,
        })
        .unwrap(),
    ))
}

async fn database() -> (Arc<AppState>, tokio::sync::MutexGuard<'static, ()>) {
    let url = test_support::database_url().await;
    let state = state(&url);
    let guard = test_support::reset_for_test(&state).await;
    (state, guard)
}

async fn register(state: &Arc<AppState>, username: &str) -> (String, String, i32) {
    use std::sync::atomic::{AtomicU16, Ordering};
    static NEXT_IP: AtomicU16 = AtomicU16::new(1);
    let ip = NEXT_IP.fetch_add(1, Ordering::Relaxed);
    let response = router(state.clone())
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v2/auth/register")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-forwarded-for", format!("198.51.100.{ip}"))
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
    assert_eq!(response.status(), StatusCode::OK);
    let csrf = response
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .find_map(|cookie| cookie.strip_prefix("csrf_token="))
        .and_then(|rest| rest.split(';').next())
        .expect("register sets a CSRF cookie")
        .to_string();
    let bytes = to_bytes(response.into_body(), 1 << 20).await.unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap();
    let token = body["access_token"].as_str().unwrap().to_string();
    let conn = state.pool.get().await.unwrap();
    let id = conn
        .query_one("SELECT id FROM users WHERE username=$1", &[&username])
        .await
        .unwrap()
        .get::<_, i32>(0);
    (token, csrf, id)
}

const COVER: &str = "https://comicvine.gamespot.com/a/uploads/scale_large/0/40/1-a.jpg";

fn fake(state: &Arc<AppState>) -> &RecordingFakeOutbound {
    state
        .outbound
        .as_any()
        .downcast_ref::<RecordingFakeOutbound>()
        .expect("tests use the recording fake")
}

async fn proxy(
    state: &Arc<AppState>,
    auth: Option<(&str, &str)>,
    url: &str,
) -> (StatusCode, axum::http::HeaderMap, Vec<u8>) {
    let encoded: String = form_urlencoded::byte_serialize(url.as_bytes()).collect();
    let mut builder = Request::builder()
        .method("GET")
        .uri(format!("/api/v2/images/proxy?url={encoded}"));
    if let Some((token, csrf)) = auth {
        builder = builder
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .header(header::COOKIE, format!("csrf_token={csrf}"));
    }
    let response = router(state.clone())
        .oneshot(builder.body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = to_bytes(response.into_body(), 16 << 20).await.unwrap();
    (status, headers, bytes.to_vec())
}

fn image_response(state: &Arc<AppState>, content_type: &str, body: Vec<u8>) {
    let mut headers = axum::http::HeaderMap::new();
    headers.insert(header::CONTENT_TYPE, content_type.parse().unwrap());
    fake(state).push_ok(StatusCode::OK, headers, body.into());
}

#[tokio::test]
async fn authenticated_reader_gets_allowlisted_cover_with_safe_headers() {
    let (state, _guard) = database().await;
    let (token, csrf, _) = register(&state, "cover_reader").await;
    image_response(&state, "image/jpeg", b"\xff\xd8jpeg".to_vec());

    let (status, headers, body) = proxy(&state, Some((&token, &csrf)), COVER).await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, b"\xff\xd8jpeg");
    assert_eq!(headers[header::CONTENT_TYPE], "image/jpeg");
    assert_eq!(headers[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
    let cache = headers[header::CACHE_CONTROL].to_str().unwrap();
    assert!(
        cache.contains("private") && cache.contains("immutable"),
        "{cache}"
    );
    assert!(headers.get(header::ACCESS_CONTROL_ALLOW_ORIGIN).is_none());
    let calls = fake(&state).calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].host, "comicvine.gamespot.com");
    assert!(calls[0]
        .headers
        .iter()
        .all(|(name, _)| !matches!(name.as_str(), "cookie" | "authorization" | "x-csrf-token")));
}

#[tokio::test]
async fn unauthenticated_and_invalid_sessions_are_rejected_without_fetching() {
    let (state, _guard) = database().await;
    let (status, _, _) = proxy(&state, None, COVER).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _, _) = proxy(&state, Some(("garbage", "x")), COVER).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert!(fake(&state).calls().is_empty());
}

#[tokio::test]
async fn disallowed_targets_and_upstream_misbehaviour_are_rejected() {
    let (state, _guard) = database().await;
    let (token, csrf, _) = register(&state, "cover_reader2").await;
    let auth = Some((token.as_str(), csrf.as_str()));
    for url in [
        "https://example.com/a/uploads/x.jpg",
        "http://comicvine.gamespot.com/a/uploads/x.jpg",
        "https://127.0.0.1/a/uploads/x.jpg",
        "https://169.254.169.254/latest/meta-data/",
        "https://comicvine.gamespot.com/api/issues/",
    ] {
        let (status, _, _) = proxy(&state, auth, url).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{url}");
    }
    assert!(fake(&state).calls().is_empty(), "rejected before any fetch");

    image_response(&state, "text/html", b"<html>".to_vec());
    assert_eq!(proxy(&state, auth, COVER).await.0, StatusCode::BAD_GATEWAY);

    let mut headers = axum::http::HeaderMap::new();
    headers.insert(header::LOCATION, "https://evil.test/x.jpg".parse().unwrap());
    fake(&state).push_ok(StatusCode::FOUND, headers, Default::default());
    assert_eq!(proxy(&state, auth, COVER).await.0, StatusCode::BAD_GATEWAY);

    image_response(&state, "image/png", vec![0u8; 10 * 1024 * 1024 + 1]);
    assert_eq!(proxy(&state, auth, COVER).await.0, StatusCode::BAD_GATEWAY);
}
