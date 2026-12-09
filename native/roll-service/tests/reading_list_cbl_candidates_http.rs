#![allow(clippy::unwrap_used, clippy::expect_used)]
//! DB-backed HTTP regressions for `GET /api/v2/reading-lists/{list_id}/cblCandidates` (#6500).

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{config::Config, router, test_support, AppState};
use serde_json::{json, Value};
use std::sync::Arc;
use tower::ServiceExt;

const MIRROR_REPOSITORY: &str = "/mnt/bigdata/CBL-ReadingLists";
const ISSUE_ID: &str = "4000-123";
const LIST_ID: i32 = 650001;
const EMPTY_LIST_ID: i32 = 650002;
const THREAD_ID: i32 = 650010;

async fn setup() -> (
    Arc<AppState>,
    String,
    String,
    i32,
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

    let suffix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let username = format!("cbl-candidates-{suffix}");
    let conn = state.pool.get().await.unwrap();
    let user_row = conn
        .query_one(
            "INSERT INTO users (username, created_at) VALUES ($1, NOW()) RETURNING id",
            &[&username],
        )
        .await
        .unwrap();
    let user_id: i32 = user_row.get(0);
    let token = mint_test_token(&username, &format!("jti-{suffix}"));
    let csrf = format!("csrf-{suffix}");

    seed_catalog(&state).await;
    seed_owned_lists(&state, user_id).await;
    (state, token, csrf, user_id, guard)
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

/// Three active shared sources all containing `ISSUE_ID`, plus one inactive
/// source that must never be ranked.
async fn seed_catalog(state: &Arc<AppState>) {
    let conn = state.pool.get().await.unwrap();
    conn.batch_execute(&format!(
        r#"
        INSERT INTO cbl_sources (id, repository, revision_sha, synced_at, created_at, updated_at)
        VALUES (1, '{MIRROR_REPOSITORY}', 'rev-1', NOW(), NOW(), NOW());

        INSERT INTO cbl_source_lists
          (id, source_id, source_path, name, declared_issue_count, content_hash,
           revision_sha, active, created_at, updated_at)
        VALUES
          (1, 1, 'DC/Alpha/Alpha.cbl', 'Alpha Source', 5, 'h-a', 'rev-1', TRUE, NOW(), NOW()),
          (2, 1, 'DC/Beta/Beta.cbl', 'Beta Source', 5, 'h-b', 'rev-1', TRUE, NOW(), NOW()),
          (3, 1, 'DC/Gamma/Gamma.cbl', 'Gamma Source', 5, 'h-g', 'rev-1', TRUE, NOW(), NOW()),
          (4, 1, 'DC/Archived/Dead.cbl', 'Archived Source', 1, 'h-d', 'rev-1', FALSE, NOW(), NOW());

        INSERT INTO external_identities
          (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
        VALUES
          (1, 'comicvine', 'issue', '{ISSUE_ID}', '{{}}'::json, NOW(), NOW()),
          (2, 'comicvine', 'series', '4050-9', '{{}}'::json, NOW(), NOW());

        INSERT INTO cbl_source_entries
          (id, list_id, "position", series_name, issue_number, volume_year,
           publication_year, external_issue_identity_id, external_series_identity_id, created_at)
        VALUES
          (1, 1, 0, 'Mister Miracle', '1', 1989, 1989, 1, 2, NOW()),
          (2, 2, 0, 'Mister Miracle', '1', 1989, 1989, 1, 2, NOW()),
          (3, 3, 0, 'Mister Miracle', '1', 1989, 1989, 1, 2, NOW()),
          (4, 4, 0, 'Mister Miracle', '1', 1989, 1989, 1, 2, NOW());
        "#
    ))
    .await
    .unwrap();
}

/// Owned list with one confirmed identity and one missing identity, plus an
/// owned empty list.
async fn seed_owned_lists(state: &Arc<AppState>, user_id: i32) {
    let conn = state.pool.get().await.unwrap();
    conn.batch_execute(&format!(
        r#"
        INSERT INTO threads (id, user_id, title, issues_remaining, queue_position, status, total_issues, reading_progress, created_at)
        VALUES ({THREAD_ID}, {user_id}, 'Owned Series', 1, 1, 'active', 2, 'in_progress', NOW());
        INSERT INTO issues (id, thread_id, issue_number, position, status, created_at)
        VALUES (650101, {THREAD_ID}, '1', 0, 'unread', NOW()),
               (650102, {THREAD_ID}, '2', 1, 'unread', NOW());
        INSERT INTO issue_external_identity_mappings (issue_id, external_identity_id, status, evidence_source, evidence_json, created_at, updated_at)
        SELECT 650101, ei.id, 'confirmed', 'test', '{{}}'::json, NOW(), NOW()
        FROM external_identities ei
        WHERE ei.provider = 'comicvine' AND ei.entity_type = 'issue' AND ei.external_id = '{ISSUE_ID}';
        INSERT INTO custom_cbl_lists (id, user_id, name, description, mode, created_at, updated_at, overlap_decisions_updated_at)
        VALUES ({LIST_ID}, {user_id}, 'My List', NULL, 'loose', NOW(), NOW(), NOW()),
               ({EMPTY_LIST_ID}, {user_id}, 'Empty List', NULL, 'loose', NOW(), NOW(), NOW());
        INSERT INTO custom_cbl_entries (id, list_id, issue_id, position, created_at, is_checkpoint, checkpoint_target_issue_ids, gate, skipped)
        VALUES (650201, {LIST_ID}, 650101, 0, NOW(), false, '[]'::json, 'none', false),
               (650202, {LIST_ID}, 650102, 1, NOW(), false, '[]'::json, 'none', false);
        "#
    ))
    .await
    .unwrap();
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

fn candidate_list_ids(body: &Value) -> Vec<i64> {
    body["candidates"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["list_id"].as_i64().unwrap())
        .collect()
}

#[tokio::test]
async fn owned_list_returns_ranked_candidates_with_pagination() {
    let (state, token, _csrf, _user_id, _guard) = setup().await;

    let (status, body) = get(
        &state,
        &token,
        &format!("/api/v2/reading-lists/{LIST_ID}/cblCandidates?page_size=2"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["list_id"], LIST_ID);
    assert_eq!(body["list_name"], "My List");
    assert_eq!(body["input_entry_count"], 2);
    assert_eq!(body["input_confirmed_total"], 1);
    assert_eq!(body["input_missing_count"], 1);
    assert_eq!(body["input_ids"], json!([ISSUE_ID]));
    let entries = body["entries"].as_array().unwrap();
    assert_eq!(entries[0]["identity_status"], "confirmed");
    assert_eq!(entries[1]["identity_status"], "missing");
    assert_eq!(body["page_size"], 2);
    assert_eq!(body["candidates_total"], 3);
    let first_page = candidate_list_ids(&body);
    assert_eq!(first_page.len(), 2, "{body}");
    assert!(!first_page.contains(&4), "inactive source ranked: {body}");
    let next_token = body["next_page_token"].as_str().unwrap().to_string();

    let (status, body) = get(
        &state,
        &token,
        &format!(
            "/api/v2/reading-lists/{LIST_ID}/cblCandidates?page_size=2&page_token={next_token}"
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["candidates_total"], 3);
    let second_page = candidate_list_ids(&body);
    assert_eq!(second_page.len(), 1, "{body}");
    assert!(body["next_page_token"].is_null(), "{body}");
    let mut all = first_page;
    all.extend(second_page);
    all.sort_unstable();
    assert_eq!(all, vec![1, 2, 3], "pages must partition the ranked set");

    // A token replayed with a different page size must be rejected.
    let (status, body) = get(
        &state,
        &token,
        &format!(
            "/api/v2/reading-lists/{LIST_ID}/cblCandidates?page_size=1&page_token={next_token}"
        ),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
}

#[tokio::test]
async fn limit_alias_bounds_the_first_page() {
    let (state, token, _csrf, _user_id, _guard) = setup().await;
    let (status, body) = get(
        &state,
        &token,
        &format!("/api/v2/reading-lists/{LIST_ID}/cblCandidates?limit=1"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["page_size"], 1);
    assert_eq!(body["candidates"].as_array().unwrap().len(), 1);
    assert_eq!(body["candidates_total"], 3);
    assert!(!body["next_page_token"].is_null());

    let (status, body) = get(
        &state,
        &token,
        &format!("/api/v2/reading-lists/{LIST_ID}/cblCandidates?page_size=0"),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
}

#[tokio::test]
async fn another_users_list_returns_404() {
    let (state, _token, _csrf, _user_id, _guard) = setup().await;
    let suffix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let other_username = format!("cbl-candidates-other-{suffix}");
    let other_token = mint_test_token(&other_username, &format!("jti-other-{suffix}"));
    {
        let conn = state.pool.get().await.unwrap();
        conn.execute(
            "INSERT INTO users (username, created_at) VALUES ($1, NOW())",
            &[&other_username],
        )
        .await
        .unwrap();
    }
    let (status, body) = get(
        &state,
        &other_token,
        &format!("/api/v2/reading-lists/{LIST_ID}/cblCandidates"),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    assert_eq!(body["detail"], format!("Custom CBL {LIST_ID} not found"));

    // Unauthenticated callers get no list data at all.
    let (status, _body) = send(
        &state,
        Request::builder()
            .method("GET")
            .uri(format!("/api/v2/reading-lists/{LIST_ID}/cblCandidates"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn empty_list_returns_empty_page() {
    let (state, token, _csrf, _user_id, _guard) = setup().await;
    let (status, body) = get(
        &state,
        &token,
        &format!("/api/v2/reading-lists/{EMPTY_LIST_ID}/cblCandidates"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["list_id"], EMPTY_LIST_ID);
    assert_eq!(body["input_entry_count"], 0);
    assert_eq!(body["input_confirmed_total"], 0);
    assert_eq!(body["candidates_total"], 0);
    assert!(body["candidates"].as_array().unwrap().is_empty());
    assert!(body["entries"].as_array().unwrap().is_empty());
    assert!(body["next_page_token"].is_null());
}

#[tokio::test]
async fn v2_matches_v1_for_the_same_fixture() {
    let (state, token, _csrf, _user_id, _guard) = setup().await;
    let (v1_status, v1) = get(
        &state,
        &token,
        &format!("/api/v1/issue-identity/reading-lists/{LIST_ID}/cbl-candidates"),
    )
    .await;
    let (v2_status, v2) = get(
        &state,
        &token,
        &format!("/api/v2/reading-lists/{LIST_ID}/cblCandidates"),
    )
    .await;
    assert_eq!(v1_status, StatusCode::OK, "{v1}");
    assert_eq!(v2_status, StatusCode::OK, "{v2}");
    for field in [
        "list_id",
        "list_name",
        "input_entry_count",
        "input_confirmed_total",
        "input_missing_count",
        "input_conflict_count",
        "input_ids",
        "entries",
        "candidates_total",
        "candidates",
    ] {
        assert_eq!(v2[field], v1[field], "field {field} diverged");
    }
}
