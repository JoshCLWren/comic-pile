#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Production-path reuse regression for the global ComicVine authority (#6201).
//!
//! Two synthetic readers call the real `issues:import` route for the same
//! provider issue. No ComicVine credential is configured, so any provider
//! lookup would fail: the second reader must reuse the first reader's global
//! mapping and cached identity instead. Requires `RUST_ROLL_TEST_DATABASE_URL`.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{config::Config, router, test_support, AppState};
use serde_json::{json, Value};
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};
use tower::ServiceExt;

static NEXT_CLIENT: AtomicUsize = AtomicUsize::new(1);

type Session = (
    Arc<AppState>,
    String,
    String,
    i32,
    tokio::sync::MutexGuard<'static, ()>,
);

async fn setup(prefix: &str) -> Session {
    let url = test_support::database_url().await;
    let state = Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some("synthetic-roll-routes-secret".into()),
            "RUST_ROLL_POOL_SIZE" => Some("3".into()),
            _ => None,
        })
        .unwrap(),
    ));
    let guard = test_support::reset_for_test(&state).await;
    let username = format!("{prefix}-{}-{}", std::process::id(), NEXT_CLIENT.fetch_add(1, Ordering::Relaxed));
    let (token, csrf, user_id) = register_user(&state, &username).await;
    (state, token, csrf, user_id, guard)
}

async fn register_user(state: &Arc<AppState>, username: &str) -> (String, String, i32) {
    let response = router(state.clone())
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v2/auth/register")
                .header(
                    "x-forwarded-for",
                    format!(
                        "2001:db8::{:x}",
                        NEXT_CLIENT.fetch_add(1, Ordering::Relaxed)
                    ),
                )
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "username": username,
                        "email": format!("{username}@example.com"),
                        "password": "correct-horse-battery"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let csrf = response
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|cookie| cookie.to_str().ok())
        .find_map(|cookie| cookie.strip_prefix("csrf_token="))
        .and_then(|cookie| cookie.split(';').next())
        .expect("csrf cookie")
        .to_owned();
    let bytes = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let token = body["access_token"].as_str().unwrap().to_owned();
    let user_id: i32 = state
        .pool
        .get()
        .await
        .unwrap()
        .query_one("SELECT id FROM users WHERE username = $1", &[&username])
        .await
        .unwrap()
        .get(0);
    (token, csrf, user_id)
}

async fn import_issue(
    state: &Arc<AppState>,
    token: &str,
    csrf: &str,
    comicvine_issue_id: i32,
) -> (StatusCode, Value) {
    let request = Request::builder()
        .method("POST")
        .uri("/api/v2/comicvine/issues:import")
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header("x-csrf-token", csrf)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(
            json!({
                "title": "Batman",
                "comicvine_issue_id": comicvine_issue_id,
                "issue_number": "1"
            })
            .to_string(),
        ))
        .unwrap();
    let response = router(state.clone()).oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

#[tokio::test]
async fn two_readers_reuse_one_global_identity_through_live_import() {
    let (state, token1, csrf1, user1, _guard) = setup("cv-global-owner").await;
    let (_, token2, csrf2, user2, _) = {
        // The second reader shares the same state and the test-wide reset guard
        // is already held by the first session.
        let url = test_support::database_url().await;
        let username = format!(
            "cv-global-reader-{}-{}",
            std::process::id(),
            NEXT_CLIENT.fetch_add(1, Ordering::Relaxed)
        );
        let (token, csrf, id) = register_user(&state, &username).await;
        let _ = url;
        (Arc::clone(&state), token, csrf, id, _guard)
    };

    let (status1, first) = import_issue(&state, &token1, &csrf1, 2001).await;
    assert_eq!(status1, StatusCode::CREATED, "{first:?}");
    let (status2, second) = import_issue(&state, &token2, &csrf2, 2001).await;
    assert_eq!(status2, StatusCode::CREATED, "{second:?}");

    let first_identity = first["external_identity_id"].as_i64().unwrap();
    assert_eq!(
        second["external_identity_id"].as_i64(),
        Some(first_identity),
        "both readers resolve the same shared identity"
    );

    let conn = state.pool.get().await.unwrap();
    let identities: i64 = conn
        .query_one(
            "SELECT count(*) FROM external_identities \
             WHERE provider = 'comicvine' AND entity_type = 'issue' AND external_id = '2001'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(identities, 1, "no per-reader identity duplicate");
    let mappings: i64 = conn
        .query_one(
            "SELECT count(*) FROM issue_external_identity_mappings m \
             JOIN issues i ON i.id = m.issue_id JOIN threads t ON t.id = i.thread_id \
             WHERE t.user_id = ANY($1) AND m.status = 'confirmed'",
            &[&[user1, user2]],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(mappings, 2, "each reader keeps an owned personal row");
    let global: i64 = conn
        .query_one(
            "SELECT count(*) FROM comicvine_global_mappings \
             WHERE scope = 'issue' AND canonical_key = 'comicvine:issue:2001' AND status = 'confirmed'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(global, 1, "one shared canonical mapping");
}
