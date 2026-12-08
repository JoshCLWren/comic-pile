#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Focused regressions for #6418: a CBL source entry often names a series
//! without its volume year (`Nova`) while the owned thread carries it
//! (`Nova (2007)`). These drive the real adoption-plan resolver against
//! canonical disposable PostgreSQL rows, so the year-strip and exact-match
//! behavior is verified end to end rather than only on the normalization
//! helper.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{config::Config, router, test_support, AppState};
use serde_json::{json, Value};
use std::sync::Arc;
use tower::ServiceExt;

const REPOSITORY: &str = "/mnt/bigdata/CBL-ReadingLists";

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
            "RUST_ROLL_JWT_SECRET" => {
                Some(comicpile_roll_service::test_support::TEST_JWT_SECRET.into())
            }
            "RUST_ROLL_POOL_SIZE" => Some("2".into()),
            _ => None,
        })
        .unwrap(),
    ));
    let guard = comicpile_roll_service::test_support::reset_for_test(&state).await;
    let (token, csrf) = create_test_user(&state, "issue-identity-year").await;
    (state, token, csrf, guard)
}

fn mint_test_token(username: &str, jti: &str) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let key = jsonwebtoken::EncodingKey::from_secret(
        comicpile_roll_service::test_support::TEST_JWT_SECRET.as_bytes(),
    )
    .unwrap();
    jsonwebtoken::encode(
        &jsonwebtoken::Header::new(jsonwebtoken::Algorithm::HS256),
        &json!({"sub": username, "jti": jti, "type": "access", "exp": now + 3600}),
        &key,
    )
    .unwrap()
}

async fn create_test_user(state: &Arc<AppState>, label: &str) -> (String, String) {
    let suffix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let username = format!("{label}-{suffix}");
    let conn = state.pool.get().await.unwrap();
    conn.execute(
        "INSERT INTO users (username, created_at) VALUES ($1, NOW())",
        &[&username],
    )
    .await
    .unwrap();
    let token = mint_test_token(&username, &format!("jti-{suffix}"));
    let csrf = format!("csrf-{suffix}");
    (token, csrf)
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
            .header(header::CONTENT_TYPE, "application/json")
            .header("x-csrf-token", csrf)
            .header(header::COOKIE, format!("csrf_token={csrf}"))
            .body(Body::from(body.to_string()))
            .unwrap(),
    )
    .await
}

async fn seeded_user(state: &Arc<AppState>, token: &str) -> i32 {
    let (status, me) = get(state, token, "/api/v2/auth/me").await;
    assert_eq!(status, StatusCode::OK, "{me}");
    me["id"].as_i64().unwrap() as i32
}

async fn adoption_plan(
    state: &Arc<AppState>,
    token: &str,
    csrf: &str,
    list_id: i32,
) -> Value {
    let (status, body) = post_json(
        state,
        token,
        csrf,
        &format!("/api/v1/issue-identity/cbl/{list_id}/adoption-plan"),
        json!({"series_decisions": {}, "entry_decisions": {}}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body
}

#[tokio::test]
async fn adoption_plan_reports_title_number_ambiguity_statuses() {
    let (state, token, csrf, _guard) = setup().await;
    let user_id = seeded_user(&state, &token).await;

    let conn = state.pool.get().await.unwrap();
    conn.batch_execute(&format!(
        r#"
        INSERT INTO cbl_sources (id, repository, revision_sha, synced_at, created_at, updated_at)
        VALUES (20, '{REPOSITORY}-amb', 'rev-20', NOW(), NOW(), NOW());
        INSERT INTO cbl_source_lists
          (id, source_id, source_path, name, declared_issue_count, content_hash,
           revision_sha, active, created_at, updated_at)
        VALUES
          (20, 20, 'DC/Ambiguous/Ambiguous.cbl', 'Ambiguous', 1, 'h-amb', 'rev-20', TRUE, NOW(), NOW());
        INSERT INTO external_identities
          (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
        VALUES
          (20, 'comicvine', 'issue', '4000-amb', '{{}}'::json, NOW(), NOW()),
          (21, 'comicvine', 'series', '4050-amb', '{{}}'::json, NOW(), NOW());
        INSERT INTO cbl_source_entries
          (id, list_id, "position", series_name, issue_number, volume_year,
           publication_year, external_issue_identity_id, external_series_identity_id, created_at)
        VALUES
          (20, 20, 0, 'Ambiguous Series', '1', 2000, 2000, 20, 21, NOW());

        INSERT INTO threads (id, user_id, title, issues_remaining, queue_position, status, total_issues, reading_progress, created_at)
        VALUES
          (920, {user_id}, 'Ambiguous Series', 1, 90, 'active', 1, 'in_progress', NOW()),
          (921, {user_id}, 'Ambiguous Series', 1, 91, 'active', 1, 'in_progress', NOW());
        INSERT INTO issues (id, thread_id, issue_number, position, status, created_at)
        VALUES
          (9201, 920, '1', 0, 'unread', NOW()),
          (9211, 921, '1', 0, 'unread', NOW());
        INSERT INTO thread_external_series_mappings (thread_id, external_identity_id, status, evidence_source, created_at, updated_at)
        VALUES
          (920, 21, 'confirmed', 'test', NOW(), NOW()),
          (921, 21, 'confirmed', 'test', NOW(), NOW());
        "#
    ))
    .await
    .unwrap();

    let body = adoption_plan(&state, &token, &csrf, 20).await;
    assert_eq!(body["total_positions"], 1, "{body}");
    let entry = &body["entries"][0];
    assert_eq!(
        entry["resolution_status"], "ambiguous_title_number_multiple_matches",
        "{body}"
    );
    assert_eq!(entry["adoption_decision"], "unresolved", "{body}");
    assert!(entry["resolved_issue_id"].is_null(), "{body}");
}

#[tokio::test]
async fn adoption_plan_keeps_same_name_different_volume_years_ambiguous() {
    let (state, token, csrf, _guard) = setup().await;
    let user_id = seeded_user(&state, &token).await;

    let conn = state.pool.get().await.unwrap();
    conn.batch_execute(&format!(
        r#"
        INSERT INTO cbl_sources (id, repository, revision_sha, synced_at, created_at, updated_at)
        VALUES (50, '{REPOSITORY}-years', 'rev-50', NOW(), NOW(), NOW());
        INSERT INTO cbl_source_lists
          (id, source_id, source_path, name, declared_issue_count, content_hash,
           revision_sha, active, created_at, updated_at)
        VALUES
          (50, 50, 'Marvel/Nova/Nova.cbl', 'Nova', 1, 'h-nova', 'rev-50', TRUE, NOW(), NOW());
        INSERT INTO external_identities
          (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
        VALUES
          (50, 'comicvine', 'issue', '4000-nova', '{{}}'::json, NOW(), NOW());
        INSERT INTO cbl_source_entries
          (id, list_id, "position", series_name, issue_number, volume_year,
           publication_year, external_issue_identity_id, external_series_identity_id, created_at)
        VALUES
          (50, 50, 0, 'Nova', '1', NULL, NULL, 50, NULL, NOW());

        INSERT INTO threads (id, user_id, title, issues_remaining, queue_position, status, total_issues, reading_progress, created_at)
        VALUES
          (950, {user_id}, 'Nova (2007)', 1, 50, 'active', 1, 'in_progress', NOW()),
          (951, {user_id}, 'Nova (2013)', 1, 51, 'active', 1, 'in_progress', NOW());
        INSERT INTO issues (id, thread_id, issue_number, position, status, created_at)
        VALUES
          (9501, 950, '1', 0, 'unread', NOW()),
          (9511, 951, '1', 0, 'unread', NOW());
        "#
    ))
    .await
    .unwrap();

    let body = adoption_plan(&state, &token, &csrf, 50).await;
    assert_eq!(body["total_positions"], 1, "{body}");
    let entry = &body["entries"][0];
    assert_eq!(
        entry["resolution_status"], "ambiguous_title_number_multiple_matches",
        "{body}"
    );
    assert_eq!(entry["adoption_decision"], "unresolved", "{body}");
    assert!(entry["resolved_issue_id"].is_null(), "{body}");
    assert!(entry["canonical_issue_id"].is_null(), "{body}");
}

#[tokio::test]
async fn adoption_plan_matches_non_year_parentheses_exactly() {
    let (state, token, csrf, _guard) = setup().await;
    let user_id = seeded_user(&state, &token).await;

    let conn = state.pool.get().await.unwrap();
    conn.batch_execute(&format!(
        r#"
        INSERT INTO cbl_sources (id, repository, revision_sha, synced_at, created_at, updated_at)
        VALUES (60, '{REPOSITORY}-rebirth', 'rev-60', NOW(), NOW(), NOW());
        INSERT INTO cbl_source_lists
          (id, source_id, source_path, name, declared_issue_count, content_hash,
           revision_sha, active, created_at, updated_at)
        VALUES
          (60, 60, 'DC/Batman/Batman.cbl', 'Batman', 1, 'h-batman', 'rev-60', TRUE, NOW(), NOW());
        INSERT INTO external_identities
          (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
        VALUES
          (60, 'comicvine', 'issue', '4000-batman', '{{}}'::json, NOW(), NOW());
        INSERT INTO cbl_source_entries
          (id, list_id, "position", series_name, issue_number, volume_year,
           publication_year, external_issue_identity_id, external_series_identity_id, created_at)
        VALUES
          (60, 60, 0, 'Batman (Rebirth)', '1', NULL, NULL, 60, NULL, NOW());

        INSERT INTO threads (id, user_id, title, issues_remaining, queue_position, status, total_issues, reading_progress, created_at)
        VALUES
          (960, {user_id}, 'Batman', 1, 60, 'active', 1, 'in_progress', NOW()),
          (961, {user_id}, 'Batman (Rebirth)', 1, 61, 'active', 1, 'in_progress', NOW());
        INSERT INTO issues (id, thread_id, issue_number, position, status, created_at)
        VALUES
          (9601, 960, '1', 0, 'unread', NOW()),
          (9611, 961, '1', 0, 'unread', NOW());
        "#
    ))
    .await
    .unwrap();

    let body = adoption_plan(&state, &token, &csrf, 60).await;
    assert_eq!(body["total_positions"], 1, "{body}");
    let entry = &body["entries"][0];
    assert_eq!(
        entry["resolution_status"], "resolved_via_title_number_fallback",
        "{body}"
    );
    assert_eq!(entry["resolved_issue_id"], 9611, "{body}");
    assert_eq!(entry["canonical_issue_id"], 9611, "{body}");
}

#[tokio::test]
async fn adoption_plan_matches_exact_title_without_year() {
    let (state, token, csrf, _guard) = setup().await;
    let user_id = seeded_user(&state, &token).await;

    let conn = state.pool.get().await.unwrap();
    conn.batch_execute(&format!(
        r#"
        INSERT INTO cbl_sources (id, repository, revision_sha, synced_at, created_at, updated_at)
        VALUES (70, '{REPOSITORY}-saga', 'rev-70', NOW(), NOW(), NOW());
        INSERT INTO cbl_source_lists
          (id, source_id, source_path, name, declared_issue_count, content_hash,
           revision_sha, active, created_at, updated_at)
        VALUES
          (70, 70, 'Image/Saga/Saga.cbl', 'Saga', 1, 'h-saga', 'rev-70', TRUE, NOW(), NOW());
        INSERT INTO external_identities
          (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
        VALUES
          (70, 'comicvine', 'issue', '4000-saga', '{{}}'::json, NOW(), NOW());
        INSERT INTO cbl_source_entries
          (id, list_id, "position", series_name, issue_number, volume_year,
           publication_year, external_issue_identity_id, external_series_identity_id, created_at)
        VALUES
          (70, 70, 0, 'Saga', '1', NULL, NULL, 70, NULL, NOW());

        INSERT INTO threads (id, user_id, title, issues_remaining, queue_position, status, total_issues, reading_progress, created_at)
        VALUES
          (970, {user_id}, 'Saga', 1, 70, 'active', 1, 'in_progress', NOW());
        INSERT INTO issues (id, thread_id, issue_number, position, status, created_at)
        VALUES
          (9701, 970, '1', 0, 'unread', NOW());
        "#
    ))
    .await
    .unwrap();

    let body = adoption_plan(&state, &token, &csrf, 70).await;
    assert_eq!(body["total_positions"], 1, "{body}");
    let entry = &body["entries"][0];
    assert_eq!(
        entry["resolution_status"], "resolved_via_title_number_fallback",
        "{body}"
    );
    assert_eq!(entry["resolved_issue_id"], 9701, "{body}");
    assert_eq!(entry["canonical_issue_id"], 9701, "{body}");
}
