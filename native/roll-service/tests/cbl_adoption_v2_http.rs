#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Focused HTTP regressions for v2 CBL adoption preview/plan/graph preview (#5714).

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

async fn setup() -> (
    Arc<AppState>,
    String,
    String,
    tokio::sync::MutexGuard<'static, ()>,
) {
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
    let username = format!("cbl-adopt-v2-{suffix}");
    let (status, body) = send(&state, Request::builder().method("POST").uri("/api/v2/auth/register")
        .header("x-forwarded-for", format!("2001:db8::{:x}", NEXT_CLIENT.fetch_add(1, Ordering::Relaxed)))
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(json!({"username": username, "email": format!("{username}@example.com"), "password": "correct-horse-battery"}).to_string())).unwrap()).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let token = body["access_token"].as_str().unwrap().to_owned();
    let csrf = format!("csrf-{suffix}");
    seed(&state).await;
    (state, token, csrf, guard)
}

async fn send(state: &Arc<AppState>, request: Request<Body>) -> (StatusCode, Value) {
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
async fn post_json(
    state: &Arc<AppState>,
    token: &str,
    csrf: &str,
    uri: &str,
    body: Value,
) -> (StatusCode, Value) {
    send(
        state,
        Request::builder()
            .method("POST")
            .uri(uri)
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .header("x-csrf-token", csrf)
            .header(header::COOKIE, format!("csrf_token={csrf}"))
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .unwrap(),
    )
    .await
}

async fn seed(state: &Arc<AppState>) {
    let conn = state.pool.get().await.unwrap();
    conn.batch_execute(r#"
        INSERT INTO cbl_sources (id, repository, revision_sha, synced_at, created_at, updated_at)
        VALUES (1, 'JoshCLWren/CBL-ReadingLists', 'rev-1', NOW(), NOW(), NOW());
        INSERT INTO cbl_source_lists
          (id, source_id, source_path, name, declared_issue_count, content_hash, revision_sha, active, created_at, updated_at)
        VALUES (40, 1, 'DC/Test/Test.cbl', 'Test List', 1, 'h-test', 'rev-test', TRUE, NOW(), NOW());
        INSERT INTO external_identities
          (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
        VALUES
          (400, 'comicvine', 'issue', '4000-2001', '{}'::json, NOW(), NOW()),
          (401, 'comicvine', 'series', '4050-2000', '{}'::json, NOW(), NOW());
        INSERT INTO cbl_source_entries
          (id, list_id, "position", series_name, issue_number, volume_year, publication_year,
           external_issue_identity_id, external_series_identity_id, created_at)
        VALUES (400, 40, 1, 'Beta', '1', 2020, 2020, 400, 401, NOW());
        INSERT INTO threads
          (id, user_id, title, issues_remaining, queue_position, status, total_issues, reading_progress, created_at)
        VALUES (940, (SELECT id FROM users ORDER BY id DESC LIMIT 1), 'Beta', 1, 90, 'active', 1, 'in_progress', NOW());
        INSERT INTO issues (id, thread_id, issue_number, position, status, created_at)
        VALUES (9401, 940, '1', 1, 'unread', NOW());
        INSERT INTO thread_external_series_mappings
          (thread_id, external_identity_id, status, evidence_source, created_at, updated_at)
        VALUES (940, 401, 'confirmed', 'test', NOW(), NOW());
        INSERT INTO issue_external_identity_mappings
          (issue_id, external_identity_id, status, evidence_source, evidence_json, created_at, updated_at)
        VALUES (9401, 400, 'confirmed', 'test', '{}'::json, NOW(), NOW());
    "#).await.unwrap();
}

#[tokio::test]
async fn v2_adoption_preview_is_read_only_repeatable_and_scoped() {
    let (state, token, csrf, _guard) = setup().await;
    let (status, preview) = get(&state, &token, "/api/v2/cblSources/40/adoptionPreview").await;
    assert_eq!(status, StatusCode::OK, "{preview}");
    assert_eq!(preview["source"]["source_list_id"], 40);
    assert_eq!(preview["source"]["content_hash"], "h-test");
    assert_eq!(preview["source"]["revision_sha"], "rev-test");
    assert_eq!(
        preview["entries"][0]["resolved_issue_id"], 9401,
        "canonical resolution must match the reader's mapped issue: {preview}"
    );

    let (status, plan) = post_json(
        &state,
        &token,
        &csrf,
        "/api/v2/cblSources/40:planAdoption",
        json!({"series_decisions": {}, "entry_decisions": {}}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{plan}");
    assert_eq!(preview, plan);

    let (status, preview2) = get(&state, &token, "/api/v2/cblSources/40/adoptionPreview").await;
    assert_eq!(status, StatusCode::OK, "{preview2}");
    assert_eq!(preview, preview2);

    // cross-user: different registered reader sees unresolved (no owned issues)
    let suffix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let other = format!("cbl-other-{suffix}");
    let (status, body) = send(&state, Request::builder().method("POST").uri("/api/v2/auth/register")
        .header("x-forwarded-for", format!("2001:db8::{:x}", NEXT_CLIENT.fetch_add(1, Ordering::Relaxed)))
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(json!({"username": other, "email": format!("{other}@example.com"), "password": "correct-horse-battery"}).to_string())).unwrap()).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let other_token = body["access_token"].as_str().unwrap();
    let (status, other_preview) =
        get(&state, other_token, "/api/v2/cblSources/40/adoptionPreview").await;
    assert_eq!(status, StatusCode::OK, "{other_preview}");
    for entry in other_preview["entries"].as_array().unwrap() {
        assert!(
            entry["resolved_issue_id"].is_null(),
            "cross-user leak: {other_preview}"
        );
    }

    // read-only: no lists/sessions/exclusions created
    let conn = state.pool.get().await.unwrap();
    let lists: i64 = conn
        .query_one("SELECT count(*) FROM custom_cbl_lists", &[])
        .await
        .unwrap()
        .get(0);
    let sessions: i64 = conn
        .query_one("SELECT count(*) FROM sessions", &[])
        .await
        .unwrap()
        .get(0);
    let exclusions: i64 = conn
        .query_one("SELECT count(*) FROM collection_exclusions", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(lists, 0);
    assert_eq!(sessions, 0);
    assert_eq!(exclusions, 0);
}

#[tokio::test]
async fn v2_reading_graph_preview_is_read_only_repeatable_and_scoped() {
    let (state, token, csrf, _guard) = setup().await;
    let (status, body) = post_json(
        &state,
        &token,
        &csrf,
        "/api/v2/cblSources/40:previewReadingGraph",
        json!({"included_positions": [1]}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["source_list_id"], 40);
    assert_eq!(body["content_hash"], "h-test");
    assert_eq!(body["revision_sha"], "rev-test");

    let (status, body2) = post_json(
        &state,
        &token,
        &csrf,
        "/api/v2/cblSources/40:previewReadingGraph",
        json!({"included_positions": [1]}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body2}");
    assert_eq!(body, body2);

    let conn = state.pool.get().await.unwrap();
    let lists: i64 = conn
        .query_one("SELECT count(*) FROM custom_cbl_lists", &[])
        .await
        .unwrap()
        .get(0);
    let sessions: i64 = conn
        .query_one("SELECT count(*) FROM sessions", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(lists, 0);
    assert_eq!(sessions, 0);
}
