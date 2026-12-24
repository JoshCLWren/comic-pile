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
use std::sync::Arc;
use tower::ServiceExt;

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
    let (token, _csrf, user_id) =
        comicpile_roll_service::test_support::seeded_user::seed_user(&state, &username).await;
    let conn = state.pool.get().await.unwrap();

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

        INSERT INTO comicvine_volumes
          (external_identity_id, comicvine_id, name, start_year,
           publisher_comicvine_id, publisher_name, issue_count, image_url, site_url)
        VALUES ({SERIES_IDENTITY}, 9303, 'Mister Miracle', 1989,
                NULL, 'DC Comics', 28, NULL, NULL);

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
    assert_eq!(candidate["provider_start_year"], 1989);
    assert_eq!(candidate["provider_issue_count"], 28);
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
    assert_eq!(created["provider_title"], "Mister Miracle");
    assert_eq!(created["provider_publisher"], "DC Comics");
    assert_eq!(created["provider_start_year"], 1989);
    assert_eq!(created["provider_issue_count"], 28);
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
async fn canonical_list_deletion_detaches_release_source_without_legacy_plan_link() {
    let (state, token, _user_id, _guard) = setup().await;
    let conn = state.pool.get().await.unwrap();
    conn.batch_execute(&format!(
        "INSERT INTO thread_release_follows
           (id, append_list_id, thread_id, external_identity_id, enabled, created_at, updated_at)
         VALUES (930601, {LIST_ID}, {THREAD_ID}, {SERIES_IDENTITY}, TRUE, NOW(), NOW());"
    ))
    .await
    .expect("seed release subscription reference");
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
                    EXISTS(SELECT 1 FROM thread_release_follows
                           WHERE id = 930601 AND append_list_id IS NULL AND enabled)",
            &[&LIST_ID, &ISSUE_ID],
        )
        .await
        .expect("verify deletion");
    assert!(!row.get::<_, bool>(0));
    assert!(row.get::<_, bool>(1));
    assert!(row.get::<_, bool>(2));
    drop(conn);

    // The thread owns the follow, so deleting the list it appended to leaves
    // the follow counted and enabled for its owner.
    let (status, body) = get(&state, &token, "/api/v2/releases/sync/status").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["total_sources"], 1, "{body}");
    assert_eq!(body["enabled_sources"], 1, "{body}");
    assert_eq!(body["sources"][0]["thread_id"], THREAD_ID, "{body}");
}

#[tokio::test]
async fn update_release_source_handles_null_append_list_id() {
    let (state, token, _user_id, _guard) = setup().await;
    let conn = state.pool.get().await.unwrap();
    // A thread-only follow (append_list_id NULL) is valid after a list is
    // deleted or when followed directly from the thread (#7406).
    conn.batch_execute(&format!(
        "INSERT INTO thread_release_follows
           (id, append_list_id, thread_id, external_identity_id, enabled, created_at, updated_at)
         VALUES (930701, NULL, {THREAD_ID}, {SERIES_IDENTITY}, TRUE, NOW(), NOW());"
    ))
    .await
    .expect("seed thread-only follow");
    drop(conn);

    let (status, body) = send_json(
        &state,
        &token,
        "PATCH",
        "/api/v2/releases/sources/930701",
        json!({ "enabled": false }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["source_id"], 930701);
    assert_eq!(body["list_id"], Value::Null);
    assert_eq!(body["enabled"], false);
}

#[tokio::test]
async fn thread_release_follow_supports_read_follow_unfollow() {
    let (state, token, _user_id, _guard) = setup().await;
    let uri = format!("/api/v2/threads/{THREAD_ID}/release-follow");

    let (status, body) = get(&state, &token, &uri).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["thread_id"], THREAD_ID);
    assert_eq!(body["eligible"], true);
    assert_eq!(body["following"], false);

    let (status, body) = send_json(&state, &token, "PUT", &uri, json!({})).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["following"], true);
    assert_eq!(body["enabled"], true);
    assert_eq!(body["thread_id"], THREAD_ID);
    assert_eq!(body["external_identity_id"], SERIES_IDENTITY);
    assert_eq!(body["provider_volume_id"], "4050-9303");
    assert_eq!(body["append_list_id"], Value::Null);

    let (status, body) = get(&state, &token, &uri).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["following"], true);
    assert_eq!(body["enabled"], true);

    let (status, _body) = send(
        &state,
        Request::builder()
            .method("DELETE")
            .uri(&uri)
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .header(header::COOKIE, format!("csrf_token={CSRF}"))
            .header("x-csrf-token", CSRF)
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let (status, body) = get(&state, &token, &uri).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["following"], false);
    assert_eq!(body["follow_id"], Value::Null);
}

#[tokio::test]
async fn thread_release_follow_rejects_cross_reader_and_unresolvable_thread() {
    let (state, token, user_id, _guard) = setup().await;

    // Another reader cannot read/follow/unfollow someone else's thread.
    let (other_token, _csrf, _other_id) =
        comicpile_roll_service::test_support::seeded_user::seed_user(
            &state,
            "release-subs-other-reader",
        )
        .await;
    let uri = format!("/api/v2/threads/{THREAD_ID}/release-follow");
    let (status, body) = get(&state, &other_token, &uri).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    let (status, body) = send_json(&state, &other_token, "PUT", &uri, json!({})).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    let (status, _body) = send(
        &state,
        Request::builder()
            .method("DELETE")
            .uri(&uri)
            .header(header::AUTHORIZATION, format!("Bearer {other_token}"))
            .header(header::COOKIE, format!("csrf_token={CSRF}"))
            .header("x-csrf-token", CSRF)
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // A thread with no confirmed ComicVine series is not followable.
    let conn = state.pool.get().await.unwrap();
    conn.batch_execute(&format!(
        "INSERT INTO threads
          (id, user_id, title, issues_remaining, queue_position, status,
           manual_creator_credits, is_test, is_blocked, queue_position_is_manual, created_at)
        VALUES (930199, {user_id}, 'No mapping', 0, 99, 'active',
                '[]'::json, false, false, false, NOW());"
    ))
    .await
    .expect("seed unmapped thread");
    drop(conn);
    let (status, body) = send_json(
        &state,
        &token,
        "PUT",
        "/api/v2/threads/930199/release-follow",
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
}
