#![allow(clippy::unwrap_used, clippy::expect_used)]
//! DB-backed HTTP regressions for the canonical Reading List release
//! subscriptions (`/api/v2/releases/sources`).
//!
//! The retired Reading Plan product owned this feature before #3678. These
//! tests prove the same durable subscription behavior through Reading List
//! ownership: follow, idempotent repeat, pause/resume, remove, candidate
//! discovery, and cross-reader 404s.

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

const CSRF: &str = "release-subs-csrf";
const LIST_ID: i32 = 930001;
const THREAD_ID: i32 = 930101;
const ISSUE_ID: i32 = 930201;
const SERIES_IDENTITY: i32 = 930301;
const OTHER_USER: i32 = 930401;
const OTHER_LIST: i32 = 930002;

async fn setup() -> (
    Arc<AppState>,
    String,
    i32,
    tokio::sync::MutexGuard<'static, ()>,
) {
    let url = test_support::database_url().await;
    let state = Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some(test_support::TEST_JWT_SECRET.into()),
            "RUST_ROLL_POOL_SIZE" => Some("2".into()),
            // Fixture-only budget (cf. #7068): register runs a debug-build
            // bcrypt hash inside the request budget, which can exceed the
            // production timeouts under CI parallel load.
            "RUST_ROLL_POOL_TIMEOUT_MS" => Some("10000".into()),
            "RUST_ROLL_REQUEST_TIMEOUT_MS" => Some("30000".into()),
            _ => None,
        })
        .unwrap(),
    ));
    let guard = test_support::reset_for_test(&state).await;

    let suffix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let username = format!("release-subs-{suffix}");
    let (status, body) = send(
        &state,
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
                    "password": "correct-horse-battery",
                })
                .to_string(),
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let token = body["access_token"].as_str().unwrap().to_owned();

    let conn = state.pool.get().await.unwrap();
    let row = conn
        .query_one("SELECT id FROM users WHERE username = $1", &[&username])
        .await
        .expect("registered user row");
    let user_id: i32 = row.get(0);

    conn.batch_execute(&format!(
        r#"
        INSERT INTO users (id, username, is_admin, created_at)
        VALUES ({OTHER_USER}, 'release-subs-other', false, NOW());

        INSERT INTO threads
          (id, user_id, title, issues_remaining, queue_position, status,
           manual_creator_credits, is_test, is_blocked, queue_position_is_manual, created_at)
        VALUES ({THREAD_ID}, {user_id}, 'Mister Miracle', 1, 1, 'active',
                '[]'::json, false, false, false, NOW());

        INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
        VALUES ({ISSUE_ID}, {THREAD_ID}, '1', 'unread', NOW(), 1);

        INSERT INTO external_identities
          (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
        VALUES ({SERIES_IDENTITY}, 'comicvine', 'series', '4050-9303',
                '{{"name":"Mister Miracle","publisher":{{"name":"DC Comics"}},"start_year":1989,"count_of_issues":28}}'::json,
                NOW(), NOW());

        INSERT INTO thread_external_series_mappings
          (thread_id, external_identity_id, status, created_at, updated_at)
        VALUES ({THREAD_ID}, {SERIES_IDENTITY}, 'confirmed', NOW(), NOW());

        INSERT INTO custom_cbl_lists (id, user_id, name, mode, created_at, updated_at)
        VALUES ({LIST_ID}, {user_id}, 'Mister Miracle run', 'loose', NOW(), NOW()),
               ({OTHER_LIST}, {OTHER_USER}, 'Other reader list', 'loose', NOW(), NOW());

        INSERT INTO custom_cbl_entries
          (list_id, issue_id, position, created_at, is_checkpoint, gate, skipped)
        VALUES ({LIST_ID}, {ISSUE_ID}, 0, NOW(), false, 'none', false),
               ({OTHER_LIST}, {ISSUE_ID}, 0, NOW(), false, 'none', false);
        "#
    ))
    .await
    .expect("seed release subscription fixtures");

    (state, token, user_id, guard)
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

async fn get(state: &Arc<AppState>, token: &str, uri: &str) -> (StatusCode, Value) {
    send(
        state,
        Request::builder()
            .method("GET")
            .uri(uri)
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .body(Body::empty())
            .unwrap(),
    )
    .await
}

async fn send_json(
    state: &Arc<AppState>,
    token: &str,
    method: &str,
    uri: &str,
    body: Value,
) -> (StatusCode, Value) {
    send(
        state,
        Request::builder()
            .method(method)
            .uri(uri)
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .header(header::COOKIE, format!("csrf_token={CSRF}"))
            .header("x-csrf-token", CSRF)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .unwrap(),
    )
    .await
}

#[tokio::test]
async fn release_subscriptions_are_owned_by_reading_lists() {
    let (state, token, _user_id, _guard) = setup().await;

    let (status, candidates) = get(
        &state,
        &token,
        &format!("/api/v2/releases/sources/candidates?list_id={LIST_ID}"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{candidates}");
    let candidate = &candidates["candidates"][0];
    assert_eq!(candidate["thread_id"], THREAD_ID);
    assert_eq!(candidate["external_identity_id"], SERIES_IDENTITY);
    assert_eq!(candidate["provider_title"], "Mister Miracle");
    assert_eq!(candidate["provider_publisher"], "DC Comics");
    assert_eq!(candidate["enableable"], true);

    let follow = json!({
        "list_id": LIST_ID,
        "thread_id": THREAD_ID,
        "external_identity_id": SERIES_IDENTITY,
    });
    let (status, created) = send_json(
        &state,
        &token,
        "POST",
        "/api/v2/releases/sources",
        follow.clone(),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let source_id = created["source_id"].as_i64().unwrap() as i32;
    assert_eq!(created["list_id"], LIST_ID);
    assert_eq!(created["thread_id"], THREAD_ID);
    assert_eq!(created["provider_volume_id"], "4050-9303");
    assert_eq!(created["enabled"], true);

    // A repeated follow is idempotent and re-enables the same row.
    let (status, repeated) =
        send_json(&state, &token, "POST", "/api/v2/releases/sources", follow).await;
    assert_eq!(status, StatusCode::CREATED, "{repeated}");
    assert_eq!(repeated["source_id"], source_id);

    let (status, listed) = get(
        &state,
        &token,
        &format!("/api/v2/releases/sources?list_id={LIST_ID}"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{listed}");
    assert_eq!(listed.as_array().unwrap().len(), 1);
    assert_eq!(listed[0]["source_id"], source_id);

    let (status, paused) = send_json(
        &state,
        &token,
        "PATCH",
        &format!("/api/v2/releases/sources/{source_id}"),
        json!({ "enabled": false }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{paused}");
    assert_eq!(paused["enabled"], false);

    let (status, resumed) = send_json(
        &state,
        &token,
        "PATCH",
        &format!("/api/v2/releases/sources/{source_id}"),
        json!({ "enabled": true }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{resumed}");
    assert_eq!(resumed["enabled"], true);

    let (status, _) = send(
        &state,
        Request::builder()
            .method("DELETE")
            .uri(format!("/api/v2/releases/sources/{source_id}"))
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .header(header::COOKIE, format!("csrf_token={CSRF}"))
            .header("x-csrf-token", CSRF)
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let (status, listed) = get(
        &state,
        &token,
        &format!("/api/v2/releases/sources?list_id={LIST_ID}"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{listed}");
    assert_eq!(listed.as_array().unwrap().len(), 0);
}

#[tokio::test]
async fn release_subscriptions_reject_another_readers_list() {
    let (state, token, _user_id, _guard) = setup().await;

    let (status, body) = get(
        &state,
        &token,
        &format!("/api/v2/releases/sources?list_id={OTHER_LIST}"),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");

    let (status, body) = send_json(
        &state,
        &token,
        "POST",
        "/api/v2/releases/sources",
        json!({
            "list_id": OTHER_LIST,
            "thread_id": THREAD_ID,
            "external_identity_id": SERIES_IDENTITY,
        }),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
}

#[tokio::test]
async fn release_subscription_rejects_a_thread_outside_the_list() {
    let (state, token, _user_id, _guard) = setup().await;

    let (status, body) = send_json(
        &state,
        &token,
        "POST",
        "/api/v2/releases/sources",
        json!({
            "list_id": LIST_ID,
            "thread_id": THREAD_ID + 999,
            "external_identity_id": SERIES_IDENTITY,
        }),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
}

#[tokio::test]
async fn canonical_list_deletion_does_not_require_relinking_a_retired_plan() {
    let (state, token, user_id, _guard) = setup().await;
    let conn = state.pool.get().await.unwrap();
    conn.batch_execute(&format!(
        "INSERT INTO continuity_plans
           (id, user_id, name, ordering_mode, nodes_json, lanes_json, created_at, updated_at)
         VALUES (930501, {user_id}, 'Retired Plan', 'informational', '[]'::json, '[]'::json, NOW(), NOW());
         INSERT INTO reading_plan_sources (plan_id, raw_source_path, custom_cbl_list_id, recorded_at)
         VALUES (930501, 'custom-cbl:{LIST_ID}', {LIST_ID}, NOW());
         INSERT INTO reading_plan_release_sources
           (id, plan_id, custom_cbl_list_id, thread_id, external_identity_id, enabled, created_at, updated_at)
         VALUES (930601, 930501, {LIST_ID}, {THREAD_ID}, {SERIES_IDENTITY}, TRUE, NOW(), NOW());"
    ))
    .await
    .expect("seed obsolete plan references");
    drop(conn);

    let (status, body) = send_json(
        &state,
        &token,
        "DELETE",
        &format!("/api/v2/reading-lists/{LIST_ID}"),
        Value::Null,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");

    let conn = state.pool.get().await.unwrap();
    let row = conn
        .query_one(
            "SELECT EXISTS(SELECT 1 FROM custom_cbl_lists WHERE id = $1),
                    EXISTS(SELECT 1 FROM issues WHERE id = $2),
                    EXISTS(SELECT 1 FROM continuity_plans WHERE id = 930501),
                    EXISTS(SELECT 1 FROM reading_plan_release_sources
                           WHERE id = 930601 AND custom_cbl_list_id IS NULL)",
            &[&LIST_ID, &ISSUE_ID],
        )
        .await
        .expect("verify deletion");
    assert!(!row.get::<_, bool>(0));
    assert!(row.get::<_, bool>(1));
    assert!(row.get::<_, bool>(2));
    assert!(row.get::<_, bool>(3));
    drop(conn);

    let (status, body) = get(&state, &token, "/api/v2/releases/sync/status").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["total_sources"], 0);
}
