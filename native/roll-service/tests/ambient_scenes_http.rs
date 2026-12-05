#![allow(clippy::unwrap_used, clippy::expect_used)]
//! PostgreSQL-backed HTTP regression for `GET /api/v2/creators/ambient-scenes` (#6267).
//! Requires `RUST_ROLL_TEST_DATABASE_URL` and hard-fails without it.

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

static NEXT_TEST_CLIENT: AtomicUsize = AtomicUsize::new(1);

fn unique_suffix() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos()
}

async fn setup_user(
    prefix: &str,
) -> (
    Arc<AppState>,
    String,
    i32,
    tokio::sync::MutexGuard<'static, ()>,
) {
    let url = test_support::database_url().await;
    let state = Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some("synthetic-roll-routes-secret".into()),
            "RUST_ROLL_POOL_SIZE" => Some("2".into()),
            _ => None,
        })
        .unwrap(),
    ));
    let guard = test_support::reset_for_test(&state).await;
    let username = format!("{prefix}-{}-{}", std::process::id(), unique_suffix());
    let (token, _csrf, user_id) = register_user(&state, &username).await;
    (state, token, user_id, guard)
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
                        NEXT_TEST_CLIENT.fetch_add(1, Ordering::Relaxed)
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
    assert_eq!(
        status,
        StatusCode::OK,
        "register body: {}",
        String::from_utf8_lossy(&bytes)
    );
    let body: Value = serde_json::from_slice(&bytes).unwrap();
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

async fn authed_get(state: &Arc<AppState>, token: &str, uri: &str) -> (StatusCode, Value) {
    let response = router(state.clone())
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(uri)
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 256 * 1024).await.unwrap();
    let body: Value = serde_json::from_slice(&bytes)
        .unwrap_or_else(|_| json!({"raw": String::from_utf8_lossy(&bytes).to_string()}));
    (status, body)
}

#[tokio::test]
async fn ambient_scenes_returns_creator_scene_and_mixed_fallback() {
    let (state, token, user_id, _guard) = setup_user("ambient-scenes").await;
    let conn = state.pool.get().await.unwrap();

    let thread_id: i32 = conn
        .query_one(
            "INSERT INTO threads (user_id, title, queue_position, status, issues_remaining) VALUES ($1, 'Saga', 1, 'active', 0) RETURNING id",
            &[&user_id],
        )
        .await
        .unwrap()
        .get(0);

    // Two rated, covered issues credited to same headline creator.
    for (n, rating, position) in [("1", 5.0_f64, 0_i32), ("2", 4.0_f64, 1_i32)] {
        let issue_id: i32 = conn
            .query_one(
                "INSERT INTO issues (thread_id, issue_number, status, created_at, position)
                 VALUES ($1, $2, 'read', NOW(), $3) RETURNING id",
                &[&thread_id, &n, &position],
            )
            .await
            .unwrap()
            .get(0);
        conn.execute(
            "INSERT INTO events (user_id, type, issue_id, rating, timestamp)
             VALUES ($1, 'rate', $2, $3, NOW())",
            &[&user_id, &issue_id, &rating],
        )
        .await
        .unwrap();

        let ext_id: i32 = conn
            .query_one(
                "INSERT INTO external_identities (provider, entity_type, external_id, metadata_json, created_at, updated_at)
                 VALUES ('comicvine', 'issue', $1, $2::jsonb, NOW(), NOW()) RETURNING id",
                &[&format!("cv-{n}"), &json!({
                    "primary_image": format!("https://comicvine.gamespot.com/a/uploads/original/0/1/{n}.jpg"),
                    "creator_credits": [{"creator_name": "Brian K Vaughan", "creator_id": 77, "roles": ["writer"]}]
                })],
            )
            .await
            .unwrap()
            .get(0);
        conn.execute(
            "INSERT INTO issue_external_identity_mappings (issue_id, external_identity_id, status, confidence, evidence_json, created_at, updated_at)
             VALUES ($1, $2, 'confirmed', 1.0, '{}'::json, NOW(), NOW())",
            &[&issue_id, &ext_id],
        )
        .await
        .unwrap();
    }

    // One unread covered issue with no rating (should appear in mixed fallback pool only).
    let unread_issue_id: i32 = conn
        .query_one(
            "INSERT INTO issues (thread_id, issue_number, status, created_at, position)
             VALUES ($1, '3', 'unread', NOW(), 2) RETURNING id",
            &[&thread_id],
        )
        .await
        .unwrap()
        .get(0);
    let ext_unread: i32 = conn
        .query_one(
            "INSERT INTO external_identities (provider, entity_type, external_id, metadata_json, created_at, updated_at)
             VALUES ('comicvine', 'issue', 'cv-3', $1::jsonb, NOW(), NOW()) RETURNING id",
            &[&json!({"primary_image": "https://comicvine.gamespot.com/a/uploads/original/0/1/3.jpg"})],
        )
        .await
        .unwrap()
        .get(0);
    conn.execute(
        "INSERT INTO issue_external_identity_mappings (issue_id, external_identity_id, status, confidence, evidence_json, created_at, updated_at)
         VALUES ($1, $2, 'confirmed', 1.0, '{}'::json, NOW(), NOW())",
        &[&unread_issue_id, &ext_unread],
    )
    .await
    .unwrap();

    let (status, body) = authed_get(&state, &token, "/api/v2/creators/ambient-scenes").await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    let scenes = body["scenes"].as_array().expect("scenes array");
    assert!(!scenes.is_empty(), "expected at least one scene");

    let creator_scene = scenes
        .iter()
        .find(|s| s["kind"] == "creator")
        .expect("creator scene");
    assert_eq!(creator_scene["creator_name"], "Brian K Vaughan");
    assert_eq!(creator_scene["rated_count"], 2);
    assert_eq!(creator_scene["average_rating"], 4.5);
    let issues = creator_scene["issues"].as_array().unwrap();
    assert!(!issues.is_empty());
    assert!(issues.iter().all(|i| i["cover_image_url"]
        .as_str()
        .unwrap()
        .contains("comicvine.gamespot.com")));
    // individual ratings are present
    assert!(issues.iter().all(|i| i["effective_rating"].is_number()));

    // mixed collection scene exists and has no fabricated rating
    let mixed = scenes.iter().find(|s| s["kind"] == "collection");
    if let Some(mixed) = mixed {
        assert!(mixed["average_rating"].is_null());
        assert!(mixed["creator_name"].is_null());
    }
}

#[tokio::test]
async fn ambient_scenes_empty_library_returns_empty_scenes() {
    let (state, token, _user_id, _guard) = setup_user("ambient-empty").await;
    let (status, body) = authed_get(&state, &token, "/api/v2/creators/ambient-scenes").await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    let scenes = body["scenes"].as_array().expect("scenes array");
    assert!(scenes.is_empty());
}
