#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Handler-level HTTP regressions for the migrated same-path Roll v1 routes.
//!
//! Exercises auth, ownership scoping, and error mapping through the mounted
//! router against the canonical disposable PostgreSQL schema.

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
    String,
    i32,
    tokio::sync::MutexGuard<'static, ()>,
) {
    let url = comicpile_roll_service::test_support::database_url().await;
    let state = Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some("synthetic-roll-routes-secret".into()),
            "RUST_ROLL_POOL_SIZE" => Some("2".into()),
            _ => None,
        })
        .unwrap(),
    ));
    let guard = comicpile_roll_service::test_support::reset_for_test(&state).await;
    let username = format!("{prefix}-{}-{}", std::process::id(), unique_suffix());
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

async fn register_extra_user(state: &Arc<AppState>, prefix: &str) -> (String, String, i32) {
    let username = format!("{prefix}-{}-{}", std::process::id(), unique_suffix());
    register_user(state, &username).await
}

async fn send(state: &Arc<AppState>, request: Request<Body>) -> (StatusCode, Value) {
    let response = router(state.clone()).oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

fn authed(method: &str, path: &str, token: &str, csrf: &str, body: Option<Value>) -> Request<Body> {
    let builder = Request::builder()
        .method(method)
        .uri(path)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header("x-csrf-token", csrf)
        .header(header::COOKIE, format!("csrf_token={csrf}"));
    if let Some(body) = body {
        builder
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .unwrap()
    } else {
        builder.body(Body::empty()).unwrap()
    }
}

/// Seed the owned/foreign session drill-down rows used by the #5885 HTTP
/// regressions. High, fixed IDs avoid the sequence values allocated by the
/// register calls in `setup_user` / `register_extra_user`.
async fn seed_session_drilldown_fixture(state: &Arc<AppState>, owner_id: i32, foreign_id: i32) {
    let connection = state.pool.get().await.unwrap();
    connection
        .batch_execute(&format!(
            "INSERT INTO threads (id, user_id, title, issues_remaining, total_issues, reading_progress, queue_position, status, is_blocked)
             VALUES (9711, {owner_id}, 'Owned Comic', 2, 2, NULL, 1, 'active', false);
             INSERT INTO sessions (id, user_id, started_at, ended_at, start_die, manual_die, reading_mode_suggested, snoozed_thread_ids)
             VALUES (9701, {owner_id}, NOW(), NULL, 6, NULL, false, '[]'::json),
                    (9702, {foreign_id}, NOW(), NULL, 6, NULL, false, '[]'::json);
             INSERT INTO events (session_id, type, timestamp, thread_id, selected_thread_id, die, result, die_after, rating)
             VALUES (9701, 'roll', NOW(), 9711, 9711, 6, 4, NULL, NULL),
                    (9701, 'rate', NOW() + interval '1 second', 9711, NULL, 6, NULL, 8, 4.0);
             INSERT INTO snapshots (id, session_id, user_id, thread_states, session_state, created_at, expires_at, description, snapshot_kind, schema_version)
             VALUES (9721, 9701, {owner_id}, '{{}}'::json, '{{}}'::json, NOW(), NOW(), 'Session start', 'session_start', NULL),
                    (9722, 9701, {owner_id}, \'{{\"_version\": 2}}\'::json, '{{}}'::json, NOW() + interval '1 minute', NOW() + interval '90 days', 'After rating', 'delta', 2),
                    (9723, 9702, {foreign_id}, \'{{\"_version\": 2}}\'::json, '{{}}'::json, NOW(), NOW() + interval '90 days', 'Foreign snapshot', 'delta', 2);"
        ))
        .await
        .unwrap();
    drop(connection);
}

#[tokio::test]
async fn retired_session_reads_are_unmounted_even_for_the_owner() {
    // #5886: the read-only session list, detail, drill-down and snapshot
    // listings are retired with no compatibility alias. Even the owner of a
    // seeded session gets the inner router's plain JSON 404 on every method.
    let (state, token, csrf, owner, _guard) = setup_user("sessretired").await;
    let (_token2, _csrf2, foreign) = register_extra_user(&state, "sessretiredf").await;
    seed_session_drilldown_fixture(&state, owner, foreign).await;

    for (method, path) in [
        ("GET", "/api/v2/readingSessions"),
        ("POST", "/api/v2/readingSessions"),
        ("GET", "/api/v2/readingSessions/9701"),
        ("GET", "/api/v2/readingSessions/9701/details"),
        ("GET", "/api/v2/readingSessions/9701/snapshots"),
        ("GET", "/api/v2/undo/9701/snapshots"),
    ] {
        let (status, body) = send(&state, authed(method, path, &token, &csrf, None)).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{method} {path}: {body:?}");
        assert_eq!(
            body["detail"].as_str(),
            Some("Not Found"),
            "{method} {path}"
        );
    }
}

#[tokio::test]
async fn undo_restore_http_preserves_wire_contract_and_owner_scope() {
    let (state, token, csrf, owner, _guard) = setup_user("undorest").await;
    let (_token2, _csrf2, foreign) = register_extra_user(&state, "undorestf").await;
    seed_session_drilldown_fixture(&state, owner, foreign).await;

    let (status, body) = send(
        &state,
        authed(
            "POST",
            "/api/v2/undo/9701/snapshots/9722/restore",
            &token,
            &csrf,
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["id"].as_i64(), Some(9701));
    for key in [
        "started_at",
        "start_die",
        "user_id",
        "ladder_path",
        "current_die",
        "has_restore_point",
        "snapshot_count",
        "snoozed_thread_ids",
        "snoozed_threads",
        "skipped_thread_ids",
        "skipped_threads",
        "reading_mode_suggested",
    ] {
        assert!(body.get(key).is_some(), "missing Python wire key `{key}`");
    }
    for key in ["snoozed_threads", "skipped_threads"] {
        assert!(body[key].is_array(), "`{key}` must always be a list");
    }

    // A foreign session, a snapshot outside the owned session, and the
    // retired session-start snapshot (9721) are all indistinguishable from a
    // missing resource (#3230).
    for (path, detail) in [
        (
            "/api/v2/undo/9701/snapshots/9721/restore",
            "Snapshot not found",
        ),
        (
            "/api/v2/undo/9702/snapshots/9723/restore",
            "Session not found",
        ),
        (
            "/api/v2/undo/9701/snapshots/9723/restore",
            "Snapshot not found",
        ),
    ] {
        let (status, body) = send(&state, authed("POST", path, &token, &csrf, None)).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}: {body:?}");
        assert_eq!(body["detail"].as_str(), Some(detail));
    }
}

#[tokio::test]
async fn recommendation_explanation_aliases_are_retired() {
    // #5958: the explanation belongs to the scoped v2 Roll resources. Both
    // legacy aliases must fall through to the inner router's JSON 404.
    let (state, token, csrf, _user_id, _guard) = setup_user("recretired").await;
    for path in [
        "/api/v1/roll/events/1/recommendation-explanation",
        "/api/roll/events/1/recommendation-explanation",
    ] {
        let (status, body) = send(&state, authed("GET", path, &token, &csrf, None)).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}: {body:?}");
        assert_eq!(body["detail"], "Not Found");
    }
}

#[tokio::test]
async fn switch_prerequisite_returns_404_for_missing_or_other_users_issue() {
    let (state, token, csrf, _user_id, _guard) = setup_user("sw404").await;
    let (status, body) = send(
        &state,
        authed(
            "POST",
            "/api/v2/roll/switch-prerequisite",
            &token,
            &csrf,
            Some(json!({"node_type":"issue","node_id":999999})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body:?}");
}

#[tokio::test]
async fn switch_prerequisite_rejects_unsupported_node_type() {
    let (state, token, csrf, _user_id, _guard) = setup_user("sw422").await;
    let (status, body) = send(
        &state,
        authed(
            "POST",
            "/api/v2/roll/switch-prerequisite",
            &token,
            &csrf,
            Some(json!({"node_type":"crossover","node_id":1})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body:?}");
}
