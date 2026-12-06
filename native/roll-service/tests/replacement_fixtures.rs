#![allow(clippy::unwrap_used, clippy::expect_used)]
#![allow(dead_code)]
//! Shared #4026 fixture for DB-backed replacement HTTP regressions.
//!
//! Each test binary mounts the real axum router against a disposable
//! PostgreSQL database loaded from the canonical migrations, then seeds one
//! owned source, two identically named target lists and resolved issues.
//! Keeping the fixture here lets the replacement and Undo suites share the
//! exact same ownership topology without exceeding a file-size ratchet.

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

pub const SOURCE_LIST_ID: i32 = 4026100;
pub const TARGET_LIST_ID: i32 = 4026200;
pub const OTHER_LIST_ID: i32 = 4026201;
pub const ISSUE_A: i32 = 4026301;
pub const ISSUE_B: i32 = 4026302;
pub const ISSUE_MANUAL: i32 = 4026303;
pub const HASH: &str = "4026-content-hash";
pub const REVISION: &str = "4026-revision";

pub struct Fixture {
    pub state: Arc<AppState>,
    pub token: String,
    pub csrf: String,
    pub _guard: tokio::sync::MutexGuard<'static, ()>,
}

pub async fn setup() -> Fixture {
    let url = test_support::database_url().await;
    let state = Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some(test_support::TEST_JWT_SECRET.into()),
            "RUST_ROLL_POOL_SIZE" => Some("2".into()),
            _ => None,
        })
        .unwrap(),
    ));
    let guard = test_support::reset_for_test(&state).await;

    let suffix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let username = format!("replacement-{suffix}");
    let register = Request::builder()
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
        .unwrap();
    let response = router(state.clone()).oneshot(register).await.unwrap();
    let status = response.status();
    let csrf = response
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .find_map(|value| value.strip_prefix("csrf_token="))
        .and_then(|value| value.split(';').next())
        .unwrap()
        .to_owned();
    let bytes = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    assert_eq!(status, StatusCode::OK, "{body}");
    let token = body["access_token"].as_str().unwrap().to_owned();

    let conn = state.pool.get().await.unwrap();
    let user_id: i32 = conn
        .query_one("SELECT id FROM users WHERE username = $1", &[&username])
        .await
        .unwrap()
        .get(0);

    // Shared CBL source with two resolved occurrences.
    conn.batch_execute(&format!(
        r#"
        INSERT INTO cbl_sources (id, repository, revision_sha, synced_at, created_at, updated_at)
        VALUES (40261, 'JoshCLWren/CBL-ReadingLists', '{REVISION}', NOW(), NOW(), NOW());
        INSERT INTO cbl_source_lists
          (id, source_id, source_path, name, declared_issue_count, content_hash,
           revision_sha, active, created_at, updated_at)
        VALUES ({SOURCE_LIST_ID}, 40261, 'Marvel/AlphaFlight/AlphaFlight.cbl',
                'Alpha Flight', 2, '{HASH}', '{REVISION}', TRUE, NOW(), NOW());
        INSERT INTO external_identities
          (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
        VALUES
          (4026110, 'comicvine', 'issue', '4026-cv-a', '{{}}'::json, NOW(), NOW()),
          (4026111, 'comicvine', 'issue', '4026-cv-b', '{{}}'::json, NOW(), NOW()),
          (4026112, 'comicvine', 'series', '4026-cv-vol', '{{}}'::json, NOW(), NOW());
        INSERT INTO cbl_source_entries
          (id, list_id, "position", series_name, issue_number, volume_year,
           publication_year, external_issue_identity_id, external_series_identity_id, created_at)
        VALUES
          (4026120, {SOURCE_LIST_ID}, 0, 'Alpha Flight', '1', 1983, 1983, 4026110, 4026112, NOW()),
          (4026121, {SOURCE_LIST_ID}, 1, 'Alpha Flight', '2', 1983, 1983, 4026111, 4026112, NOW());

        INSERT INTO threads
          (id, user_id, title, issues_remaining, queue_position, status,
           manual_creator_credits, is_test, is_blocked, queue_position_is_manual, created_at)
        VALUES (4026300, {user_id}, 'Alpha Flight', 3, 1, 'active',
                '[]'::json, false, false, false, NOW());
        INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
        VALUES ({ISSUE_A}, 4026300, '1', 'unread', NOW(), 0),
               ({ISSUE_B}, 4026300, '2', 'unread', NOW(), 1),
               ({ISSUE_MANUAL}, 4026300, '3', 'unread', NOW(), 2);
        INSERT INTO issue_external_identity_mappings
          (issue_id, external_identity_id, status, evidence_source, evidence_json, created_at, updated_at)
        SELECT {ISSUE_A}, ei.id, 'confirmed', 'test', '{{}}'::json, NOW(), NOW()
          FROM external_identities ei
          WHERE ei.provider = 'comicvine' AND ei.external_id = '4026-cv-a';
        INSERT INTO issue_external_identity_mappings
          (issue_id, external_identity_id, status, evidence_source, evidence_json, created_at, updated_at)
        SELECT {ISSUE_B}, ei.id, 'confirmed', 'test', '{{}}'::json, NOW(), NOW()
          FROM external_identities ei
          WHERE ei.provider = 'comicvine' AND ei.external_id = '4026-cv-b';

        -- Two identically named owned lists (the #3933 Alpha Flight fixture).
        INSERT INTO custom_cbl_lists
          (id, user_id, name, description, mode, created_at, updated_at, overlap_decisions_updated_at)
        VALUES
          ({TARGET_LIST_ID}, {user_id}, 'Alpha Flight', 'target', 'loose', NOW(), NOW(), NOW()),
          ({OTHER_LIST_ID}, {user_id}, 'Alpha Flight', 'other', 'loose', NOW(), NOW(), NOW());
        INSERT INTO custom_cbl_entries
          (id, list_id, issue_id, position, created_at, is_checkpoint,
           checkpoint_target_issue_ids, gate, skipped)
        VALUES
          (4026400, {TARGET_LIST_ID}, {ISSUE_MANUAL}, 0, NOW(), true, '[]'::json, 'hold', true),
          (4026401, {TARGET_LIST_ID}, {ISSUE_B}, 1, NOW(), false, '[]'::json, 'none', false),
          (4026402, {OTHER_LIST_ID}, {ISSUE_A}, 0, NOW(), false, '[]'::json, 'none', false);
        INSERT INTO custom_cbl_overlap_decisions
          (id, user_id, list_id, continuing_external_identity_id,
           waiting_external_identity_id, created_at, updated_at)
        VALUES (4026410, {user_id}, {TARGET_LIST_ID}, 4026110, 4026111, NOW(), NOW());
        "#
    ))
    .await
    .expect("seed replacement fixture");
    drop(conn);

    Fixture {
        state,
        token,
        csrf,
        _guard: guard,
    }
}

pub async fn send(state: &Arc<AppState>, request: Request<Body>) -> (StatusCode, Value) {
    let response = router(state.clone()).oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 4 * 1024 * 1024)
        .await
        .unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

pub async fn post(fixture: &Fixture, uri: &str, body: Value) -> (StatusCode, Value) {
    send(
        &fixture.state,
        Request::builder()
            .method("POST")
            .uri(uri)
            .header(header::AUTHORIZATION, format!("Bearer {}", fixture.token))
            .header("x-csrf-token", &fixture.csrf)
            .header(header::COOKIE, format!("csrf_token={}", fixture.csrf))
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .unwrap(),
    )
    .await
}

pub async fn get(fixture: &Fixture, uri: &str) -> (StatusCode, Value) {
    send(
        &fixture.state,
        Request::builder()
            .method("GET")
            .uri(uri)
            .header(header::AUTHORIZATION, format!("Bearer {}", fixture.token))
            .body(Body::empty())
            .unwrap(),
    )
    .await
}

pub async fn put(fixture: &Fixture, uri: &str, body: Value) -> (StatusCode, Value) {
    send(
        &fixture.state,
        Request::builder()
            .method("PUT")
            .uri(uri)
            .header(header::AUTHORIZATION, format!("Bearer {}", fixture.token))
            .header("x-csrf-token", &fixture.csrf)
            .header(header::COOKIE, format!("csrf_token={}", fixture.csrf))
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .unwrap(),
    )
    .await
}

pub fn preview_body() -> Value {
    json!({
        "source_list_id": SOURCE_LIST_ID,
        "series_decisions": {},
        "entry_decisions": {},
    })
}

pub async fn list_ids(state: &Arc<AppState>, list_id: i32) -> Vec<i32> {
    let conn = state.pool.get().await.unwrap();
    conn.query(
        "SELECT issue_id FROM custom_cbl_entries WHERE list_id = $1 ORDER BY position, id",
        &[&list_id],
    )
    .await
    .unwrap()
    .iter()
    .map(|row| row.get::<_, i32>(0))
    .collect()
}

pub async fn updated_at(state: &Arc<AppState>, list_id: i32) -> String {
    let conn = state.pool.get().await.unwrap();
    conn.query_one(
        "SELECT updated_at::text FROM custom_cbl_lists WHERE id = $1",
        &[&list_id],
    )
    .await
    .unwrap()
    .get(0)
}
