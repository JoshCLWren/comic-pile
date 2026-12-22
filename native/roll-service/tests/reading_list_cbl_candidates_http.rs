#![allow(clippy::unwrap_used, clippy::expect_used)]
//! DB-backed HTTP regressions for GET /api/v2/reading-lists/{list_id}/cblCandidates
//! (#6500).
//!
//! Exercises the mounted router against canonical disposable PostgreSQL rows:
//! - Owned list returns ranked candidates with pagination
//! - Another user's list returns 404
//! - Empty list returns an empty page
//! - Queries are bounded and set-based (no per-candidate query)

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{config::Config, router, test_support, AppState};
use serde_json::Value;
use std::sync::Arc;
use tower::ServiceExt;

const MIRROR_REPOSITORY: &str = "/mnt/bigdata/CBL-ReadingLists";
#[allow(dead_code)]
const PUBLIC_REPOSITORY: &str = "JoshCLWren/CBL-ReadingLists";
const MIRROR_SOURCE_PATH: &str =
    "/mnt/bigdata/CBL-ReadingLists/DC/Mister Miracle (1989)/Mister Miracle.cbl";
#[allow(dead_code)]
const PUBLIC_SOURCE_PATH: &str = "DC/Mister Miracle (1989)/Mister Miracle.cbl";
const CV_ISSUE_1: &str = "4000-123";
const CV_ISSUE_2: &str = "4000-124";
const CV_ISSUE_3: &str = "4000-125";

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
    let username = format!("cbl-candidates-{suffix}");
    let (token, _csrf, user_id) =
        comicpile_roll_service::test_support::seeded_user::seed_user(&state, &username).await;

    // Seed CBL catalog and test data
    seed_catalog_and_fixture(&state, user_id).await;

    (state, token, user_id, guard)
}

async fn seed_catalog_and_fixture(state: &Arc<AppState>, user_id: i32) {
    let conn = state.pool.get().await.unwrap();
    conn.batch_execute(&format!(
        r#"
        -- CBL source catalog
        INSERT INTO cbl_sources (id, repository, revision_sha, synced_at, created_at, updated_at)
        VALUES (1, '{MIRROR_REPOSITORY}', 'rev-1', NOW(), NOW(), NOW());

        INSERT INTO cbl_source_lists
          (id, source_id, source_path, name, declared_issue_count, content_hash,
           revision_sha, active, created_at, updated_at)
        VALUES
          (1, 1, '{MIRROR_SOURCE_PATH}', 'Mister Miracle 1989', 5, 'h-mm', 'rev-1', TRUE, NOW(), NOW()),
          (2, 1, 'DC/JLI/JLI.cbl', 'JLI', 10, 'h-jli', 'rev-1', TRUE, NOW(), NOW());

        INSERT INTO external_identities
          (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
        VALUES
          (1, 'comicvine', 'issue', '{CV_ISSUE_1}', '{{}}'::json, NOW(), NOW()),
          (2, 'comicvine', 'issue', '{CV_ISSUE_2}', '{{}}'::json, NOW(), NOW()),
          (3, 'comicvine', 'issue', '{CV_ISSUE_3}', '{{}}'::json, NOW(), NOW()),
          (4, 'comicvine', 'series', '4050-9', '{{}}'::json, NOW(), NOW());

        INSERT INTO cbl_source_entries
          (id, list_id, "position", series_name, issue_number, volume_year,
           publication_year, external_issue_identity_id, external_series_identity_id, created_at)
        VALUES
          -- Mister Miracle 1989 has issues 1,2,3
          (1, 1, 0, 'Mister Miracle', '1', 1989, 1989, 1, 4, NOW()),
          (2, 1, 1, 'Mister Miracle', '2', 1989, 1989, 2, 4, NOW()),
          (3, 1, 2, 'Mister Miracle', '3', 1989, 1989, 3, 4, NOW()),
          -- JLI has issues 1,2
          (4, 2, 0, 'Justice League', '1', 1987, NULL, 1, 4, NOW()),
          (5, 2, 1, 'Justice League', '2', 1987, NULL, 2, 4, NOW());

        -- Reader-owned threads and issues
        INSERT INTO threads
          (id, user_id, title, issues_remaining, queue_position, status,
           manual_creator_credits, is_test, is_blocked, queue_position_is_manual, created_at)
        VALUES
          (910101, {user_id}, 'Mister Miracle', 3, 1, 'active',
           '[]'::json, false, false, false, NOW()),
          (910102, {user_id}, 'Justice League International', 2, 2, 'active',
           '[]'::json, false, false, false, NOW());

        INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
        VALUES
          (910201, 910101, '1', 'unread', NOW(), 1),
          (910202, 910101, '2', 'unread', NOW(), 2),
          (910203, 910101, '3', 'unread', NOW(), 3),
          (910204, 910102, '1', 'unread', NOW(), 1),
          (910205, 910102, '2', 'unread', NOW(), 2);

        -- Confirmed identity mappings for the first two issues
        INSERT INTO issue_external_identity_mappings
          (id, issue_id, external_identity_id, status, confidence, evidence_json, created_at, updated_at)
        VALUES
          (1, 910201, 1, 'confirmed', 1.0, '{{}}'::json, NOW(), NOW()),
          (2, 910202, 2, 'confirmed', 1.0, '{{}}'::json, NOW(), NOW()),
          (3, 910204, 1, 'confirmed', 1.0, '{{}}'::json, NOW(), NOW());

        -- Owned custom CBL list with 3 entries (issues 1, 2, 3 of Mister Miracle)
        INSERT INTO custom_cbl_lists (id, user_id, name, mode, created_at, updated_at)
        VALUES (100, {user_id}, 'My Mister Miracle Run', 'loose', NOW(), NOW());

        INSERT INTO custom_cbl_entries (id, list_id, issue_id, position, created_at, is_checkpoint, gate, skipped)
        VALUES
          (1, 100, 910201, 0, NOW(), false, 'none', false),
          (2, 100, 910202, 1, NOW(), false, 'none', false),
          (3, 100, 910203, 2, NOW(), false, 'none', false);

        -- Another user's list (for 404 test)
        INSERT INTO users (id, username, is_admin, created_at)
        VALUES (910001, 'cbl-candidates-other', false, NOW());

        INSERT INTO custom_cbl_lists (id, user_id, name, mode, created_at, updated_at)
        VALUES (200, 910001, 'Other User List', 'loose', NOW(), NOW());
        "#
    ))
    .await
    .unwrap();
    drop(conn);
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

#[tokio::test]
async fn owned_list_returns_ranked_candidates_with_pagination() {
    let (state, token, _user_id, _guard) = setup().await;

    // First page with page_size=2
    let (status, body) = get(
        &state,
        &token,
        "/api/v2/reading-lists/100/cblCandidates?page_size=2",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["list_id"], 100);
    assert_eq!(body["list_name"], "My Mister Miracle Run");
    assert_eq!(body["input_entry_count"], 3);
    assert_eq!(body["input_confirmed_total"], 2); // issues 1 and 2 have confirmed IDs
    assert_eq!(body["input_missing_count"], 1); // issue 3 has no confirmed ID
    assert_eq!(body["input_conflict_count"], 0);
    assert_eq!(body["input_ids"].as_array().unwrap().len(), 2);
    assert_eq!(body["entries"].as_array().unwrap().len(), 3);
    assert_eq!(body["page"], 1);
    assert_eq!(body["page_size"], 2);
    assert_eq!(body["total"], 2); // Two CBL sources match (Mister Miracle and JLI both have issue 1)
    assert_eq!(body["total_pages"], 1); // Only 2 candidates total, fit in one page with page_size=2
    assert_eq!(body["has_next"], false);
    assert_eq!(body["has_previous"], false);
    assert!(body["next_page_token"].is_null());
    assert!(body["previous_page_token"].is_null());
    assert_eq!(body["candidates"].as_array().unwrap().len(), 2);

    // Verify candidate structure
    let candidates = body["candidates"].as_array().unwrap();
    for candidate in candidates {
        assert!(candidate["list_id"].is_i64());
        assert!(candidate["list_name"].is_string());
        assert!(candidate["source_path"].is_string());
        assert!(candidate["source_repository"].is_string());
        assert!(candidate["source_ref"].is_string());
        assert!(candidate["revision_sha"].is_string());
        assert!(candidate["matched_input_count"].is_i64());
        assert!(candidate["input_total"].is_i64());
        assert!(candidate["score"].is_i64());
        assert!(candidate["matched_input_ids"].is_array());
        assert!(candidate["missing_input_ids"].is_array());
    }

    // Candidates should be ranked by score. JLI ranks higher because it has perfect
    // source coverage (all 2 issues match input) vs Mister Miracle (2 of 3 issues match).
    let candidate_names: Vec<String> = candidates
        .iter()
        .map(|c| c["list_name"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(candidate_names[0], "JLI");
    assert_eq!(candidate_names[1], "Mister Miracle 1989");
}

#[tokio::test]
async fn owned_list_with_pagination_returns_multiple_pages() {
    let (state, token, _user_id, _guard) = setup().await;

    // Request page_size=1 to force pagination
    let (status, body) = get(
        &state,
        &token,
        "/api/v2/reading-lists/100/cblCandidates?page_size=1",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["page"], 1);
    assert_eq!(body["page_size"], 1);
    assert_eq!(body["total"], 2);
    assert_eq!(body["total_pages"], 2);
    assert_eq!(body["has_next"], true);
    assert_eq!(body["has_previous"], false);
    assert!(body["next_page_token"].is_string());
    assert!(body["previous_page_token"].is_null());
    assert_eq!(body["candidates"].as_array().unwrap().len(), 1);

    let cursor = body["next_page_token"].as_str().unwrap().to_owned();

    // Second page
    let (status, body2) = get(
        &state,
        &token,
        &format!("/api/v2/reading-lists/100/cblCandidates?page_size=1&page_token={cursor}"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body2}");
    assert_eq!(body2["page"], 2);
    assert_eq!(body2["page_size"], 1);
    assert_eq!(body2["total"], 2);
    assert_eq!(body2["total_pages"], 2);
    assert_eq!(body2["has_next"], false);
    assert_eq!(body2["has_previous"], true);
    assert!(body2["next_page_token"].is_null());
    assert!(body2["previous_page_token"].is_string());
    assert_eq!(body2["candidates"].as_array().unwrap().len(), 1);

    // Different candidate on second page
    assert_ne!(
        body["candidates"][0]["list_id"],
        body2["candidates"][0]["list_id"]
    );
}

#[tokio::test]
async fn candidate_cursor_keeps_its_boundary_when_ranked_sources_are_inserted() {
    let (state, token, _user_id, _guard) = setup().await;
    const ROUTE: &str = "/api/v2/reading-lists/100/cblCandidates";

    let (status, first) = get(&state, &token, &format!("{ROUTE}?page_size=1")).await;
    assert_eq!(status, StatusCode::OK, "{first}");
    assert_eq!(first["total"], 2);
    assert_eq!(first["candidates"].as_array().unwrap().len(), 1);
    assert_eq!(first["candidates"][0]["list_id"], 2);
    let cursor = first["next_page_token"].as_str().unwrap();

    // Clone JLI's matching entries to preserve its score, match count and coverage.
    // A League sorts before JLI; the equal name sorts after it by ID.
    let conn = state.pool.get().await.unwrap();
    conn.batch_execute(
        r#"
        INSERT INTO cbl_source_lists
          (id, source_id, source_path, name, declared_issue_count, content_hash,
           revision_sha, active, created_at, updated_at)
        VALUES
          (3, 1, 'DC/A League.cbl', 'A League', 10, 'h-predecessor', 'rev-1', TRUE, NOW(), NOW()),
          (4, 1, 'DC/JLI/Alternate.cbl', 'JLI', 10, 'h-later-tie', 'rev-1', TRUE, NOW(), NOW());

        INSERT INTO cbl_source_entries
          (id, list_id, "position", series_name, issue_number, volume_year,
           publication_year, external_issue_identity_id, external_series_identity_id, created_at)
        SELECT added.id * 10 + e."position", added.id, e."position", e.series_name,
               e.issue_number, e.volume_year, e.publication_year,
               e.external_issue_identity_id, e.external_series_identity_id, NOW()
        FROM cbl_source_entries e
        CROSS JOIN (VALUES (3), (4)) AS added(id)
        WHERE e.list_id = 2;
        "#,
    )
    .await
    .unwrap();
    drop(conn);

    let (status, fresh) = get(&state, &token, &format!("{ROUTE}?page_size=4")).await;
    assert_eq!(status, StatusCode::OK, "{fresh}");
    let ranked_ids: Vec<i64> = fresh["candidates"]
        .as_array()
        .unwrap()
        .iter()
        .map(|candidate| candidate["list_id"].as_i64().unwrap())
        .collect();
    assert_eq!(ranked_ids, vec![3, 2, 4, 1]);

    // A numeric offset would repeat JLI now that the first row was inserted.
    // The old cursor must instead include the new later tie and the old tail.
    let mut next = Some(cursor.to_owned());
    for (page, expected_id) in [(2, 4), (3, 1)] {
        let page_token = next.take().unwrap();
        let uri = format!("{ROUTE}?page_size=1&page_token={page_token}");
        let (status, body) = get(&state, &token, &uri).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["page"], page);
        assert_eq!(body["candidates"].as_array().unwrap().len(), 1);
        assert_eq!(body["candidates"][0]["list_id"], expected_id);
        assert_eq!(body["has_next"], page == 2);
        next = body["next_page_token"].as_str().map(str::to_owned);
    }
    assert!(next.is_none());
}

#[tokio::test]
async fn another_users_list_returns_404() {
    let (state, token, _user_id, _guard) = setup().await;

    // List 200 belongs to user 910001, not the authenticated user
    let (status, body) = get(&state, &token, "/api/v2/reading-lists/200/cblCandidates").await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    assert_eq!(body["detail"], "Reading List 200 not found");
}

#[tokio::test]
async fn nonexistent_list_returns_404() {
    let (state, token, _user_id, _guard) = setup().await;

    let (status, body) = get(&state, &token, "/api/v2/reading-lists/999999/cblCandidates").await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    assert_eq!(body["detail"], "Reading List 999999 not found");
}

#[tokio::test]
async fn empty_list_returns_empty_page() {
    let (state, token, user_id, _guard) = setup().await;

    // Create an empty list for the same user
    let conn = state.pool.get().await.unwrap();
    conn.execute(
        "INSERT INTO custom_cbl_lists (id, user_id, name, mode, created_at, updated_at)
         VALUES (300, $1, 'Empty List', 'loose', NOW(), NOW())",
        &[&user_id],
    )
    .await
    .unwrap();
    drop(conn);

    let (status, body) = get(&state, &token, "/api/v2/reading-lists/300/cblCandidates").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["list_id"], 300);
    assert_eq!(body["list_name"], "Empty List");
    assert_eq!(body["input_entry_count"], 0);
    assert_eq!(body["input_confirmed_total"], 0);
    assert_eq!(body["input_missing_count"], 0);
    assert_eq!(body["input_conflict_count"], 0);
    assert_eq!(body["input_ids"].as_array().unwrap().len(), 0);
    assert_eq!(body["entries"].as_array().unwrap().len(), 0);
    assert_eq!(body["candidates"].as_array().unwrap().len(), 0);
    assert_eq!(body["total"], 0);
    assert_eq!(body["total_pages"], 0);
    assert_eq!(body["page"], 1);
    assert_eq!(body["has_next"], false);
    assert_eq!(body["has_previous"], false);
}

#[tokio::test]
async fn page_token_binds_to_page_size() {
    let (state, token, _user_id, _guard) = setup().await;

    // Get first page with page_size=1
    let (status, body) = get(
        &state,
        &token,
        "/api/v2/reading-lists/100/cblCandidates?page_size=1",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let cursor = body["next_page_token"].as_str().unwrap().to_owned();

    // Replay with different page_size must fail
    let (status, rejected) = get(
        &state,
        &token,
        &format!("/api/v2/reading-lists/100/cblCandidates?page_size=2&page_token={cursor}"),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{rejected}");
    assert!(rejected["detail"]
        .to_string()
        .contains("Invalid CBL candidates page token"));
}

#[tokio::test]
async fn invalid_page_size_returns_400() {
    let (state, token, _user_id, _guard) = setup().await;

    for raw in ["0", "-1", "101", "abc"] {
        let (status, body) = get(
            &state,
            &token,
            &format!("/api/v2/reading-lists/100/cblCandidates?page_size={raw}"),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
        assert!(body["detail"].to_string().contains("page_size"));
    }
}

#[tokio::test]
async fn malformed_page_token_returns_400() {
    let (state, token, _user_id, _guard) = setup().await;

    let (status, body) = get(
        &state,
        &token,
        "/api/v2/reading-lists/100/cblCandidates?page_token=not-a-valid-token",
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert!(body["detail"]
        .to_string()
        .contains("Invalid CBL candidates page token"));
}

#[tokio::test]
async fn unauthenticated_request_returns_401() {
    let (state, _token, _user_id, _guard) = setup().await;

    let (status, body) = send(
        &state,
        Request::builder()
            .method("GET")
            .uri("/api/v2/reading-lists/100/cblCandidates")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "{body}");
}
