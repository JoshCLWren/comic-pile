#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Native HTTP regressions for the three read-only CBL source discovery
//! endpoints migrated for #4843.
//!
//! These exercise the mounted router against canonical disposable PostgreSQL
//! rows and lock down the wire contract that the pre-repair placeholders got
//! wrong: real column names, a 1:1 SELECT/`row.get` mapping, reader-safe
//! repository/path projections, paging echoes, 404s, and FastAPI-compatible
//! 422 validation envelopes.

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

const MIRROR_REPOSITORY: &str = "/mnt/bigdata/CBL-ReadingLists";
const PUBLIC_REPOSITORY: &str = "JoshCLWren/CBL-ReadingLists";
const MIRROR_SOURCE_PATH: &str =
    "/mnt/bigdata/CBL-ReadingLists/DC/Mister Miracle (1989)/Mister Miracle.cbl";
const PUBLIC_SOURCE_PATH: &str = "DC/Mister Miracle (1989)/Mister Miracle.cbl";
const ISSUE_ID: &str = "4000-123";
const VOLUME_ID: &str = "4050-9";

async fn setup() -> (
    Arc<AppState>,
    String,
    String,
    tokio::sync::MutexGuard<'static, ()>,
) {
    // This process's private clone of the canonical schema (test_support).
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

    let (token, csrf) = create_test_user(&state, "issue-identity").await;
    seed_catalog(&state).await;
    (state, token, csrf, guard)
}

/// Mint a valid access token for a reader without the bcrypt/HTTP registration
/// round trip. Auth only needs a `users` row with a matching `sub` claim plus a
/// non-empty `jti` (see `auth::identity::authenticate_claims`).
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

/// Create an authenticated test user directly in the private database. The
/// CBL route assertions below are unchanged; this only removes a timing-
/// dependent bcrypt registration from setup so parallel/loaded runs are
/// deterministic (no retries and no longer timeouts).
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
    // Large adoption responses carry a node per issue (#5522); allow enough
    // body room to assert the full atomic result instead of truncating it.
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
          (1, 1, '{MIRROR_SOURCE_PATH}', 'Mister Miracle 1989', 5, 'h-mm', 'rev-1', TRUE, NOW(), NOW()),
          (2, 1, 'DC/JLI/JLI.cbl', 'JLI', 10, 'h-jli', 'rev-1', TRUE, NOW(), NOW()),
          (3, 1, 'DC/Archived/Dead.cbl', 'Archived', 1, 'h-dead', 'rev-1', FALSE, NOW(), NOW());

        INSERT INTO external_identities
          (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
        VALUES
          (1, 'comicvine', 'issue', '{ISSUE_ID}', '{{}}'::json, NOW(), NOW()),
          (2, 'comicvine', 'series', '{VOLUME_ID}', '{{}}'::json, NOW(), NOW());

        INSERT INTO cbl_source_entries
          (id, list_id, "position", series_name, issue_number, volume_year,
           publication_year, external_issue_identity_id, external_series_identity_id, created_at)
        VALUES
          (1, 1, 0, 'Mister Miracle', '1', 1989, 1989, 1, 2, NOW()),
          (2, 1, 1, 'Mister Miracle', '2', 1989, 1989, 1, 2, NOW()),
          (3, 2, 0, 'Justice League', '1', 1987, NULL, NULL, NULL, NOW());
        "#
    ))
    .await
    .unwrap();
}

#[tokio::test]
async fn discover_lists_active_sources_with_public_repository() {
    let (state, token, _csrf, _guard) = setup().await;
    let (status, body) = get(
        &state,
        &token,
        "/api/v1/issue-identity/cbl-sources?limit=25",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let items = body.as_array().unwrap();
    assert_eq!(items.len(), 2, "inactive list must be excluded: {body}");
    assert_eq!(items[0]["name"], "JLI");
    assert_eq!(items[1]["name"], "Mister Miracle 1989");
    // Python's discovery response deliberately returns the stored path and the
    // reader-safe repository (never the local mirror repository).
    assert_eq!(items[1]["source_path"], MIRROR_SOURCE_PATH);
    assert_eq!(items[1]["source_repository"], PUBLIC_REPOSITORY);
    assert_eq!(items[1]["declared_issue_count"], 5);
    assert_eq!(items[1]["content_hash"], "h-mm");
    assert_eq!(items[1]["revision_sha"], "rev-1");
}

#[tokio::test]
async fn discover_search_is_case_insensitive_and_bounded() {
    let (state, token, _csrf, _guard) = setup().await;
    let (status, body) = get(
        &state,
        &token,
        "/api/v1/issue-identity/cbl-sources?q=mister%20miracle&limit=1",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body.as_array().unwrap().len(), 1);
    assert_eq!(body[0]["name"], "Mister Miracle 1989");
}

#[tokio::test]
async fn discover_validation_matches_fastapi_422() {
    let (state, token, _csrf, _guard) = setup().await;
    for (suffix, field, error_type) in [
        ("?limit=abc", "limit", "int_parsing"),
        ("?limit=0", "limit", "greater_than_equal"),
        ("?limit=101", "limit", "less_than_equal"),
    ] {
        let uri = format!("/api/v1/issue-identity/cbl-sources{suffix}");
        let (status, body) = get(&state, &token, &uri).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{uri} -> {body}");
        assert_eq!(body["detail"][0]["type"], error_type, "{uri} -> {body}");
        assert_eq!(body["detail"][0]["loc"], json!(["query", field]));
    }

    let long_q = "x".repeat(201);
    let uri = format!("/api/v1/issue-identity/cbl-sources?q={long_q}");
    let (status, body) = get(&state, &token, &uri).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(body["detail"][0]["type"], "string_too_long");
    assert_eq!(body["detail"][0]["loc"], json!(["query", "q"]));
    assert_eq!(body["detail"][0]["ctx"]["max_length"], 200);
}

#[tokio::test]
async fn detail_projects_paths_and_echoes_paging() {
    let (state, token, _csrf, _guard) = setup().await;
    let (status, body) = get(
        &state,
        &token,
        "/api/v1/issue-identity/cbl-sources/1?offset=1&limit=1",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["id"], 1);
    assert_eq!(body["name"], "Mister Miracle 1989");
    assert_eq!(body["source_path"], PUBLIC_SOURCE_PATH, "{body}");
    assert_eq!(body["source_repository"], PUBLIC_REPOSITORY);
    assert_eq!(
        body["source_ref"],
        format!("{PUBLIC_REPOSITORY}:{PUBLIC_SOURCE_PATH}")
    );
    assert_eq!(body["entries_total"], 2);
    assert_eq!(body["entries_offset"], 1);
    assert_eq!(body["entries_limit"], 1);
    let entries = body["entries"].as_array().unwrap();
    assert_eq!(entries.len(), 1, "{body}");
    assert_eq!(entries[0]["position"], 1);
    assert_eq!(entries[0]["series_name"], "Mister Miracle");
    assert_eq!(entries[0]["issue_number"], "2");
    assert_eq!(entries[0]["volume_year"], 1989);
    assert_eq!(entries[0]["comicvine_issue_id"], ISSUE_ID);
    assert_eq!(entries[0]["comicvine_volume_id"], VOLUME_ID);
}

#[tokio::test]
async fn detail_missing_or_inactive_list_returns_404() {
    let (state, token, _csrf, _guard) = setup().await;
    for id in [3, 999_999] {
        let uri = format!("/api/v1/issue-identity/cbl-sources/{id}");
        let (status, body) = get(&state, &token, &uri).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{uri} -> {body}");
        assert_eq!(body["detail"], "CBL source list not found");
    }
}

#[tokio::test]
async fn detail_validation_matches_fastapi_422() {
    let (state, token, _csrf, _guard) = setup().await;
    for (suffix, field, error_type) in [
        ("?offset=-1", "offset", "greater_than_equal"),
        ("?limit=0", "limit", "greater_than_equal"),
        ("?limit=2001", "limit", "less_than_equal"),
        ("?limit=abc", "limit", "int_parsing"),
    ] {
        let uri = format!("/api/v1/issue-identity/cbl-sources/1{suffix}");
        let (status, body) = get(&state, &token, &uri).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{uri} -> {body}");
        assert_eq!(body["detail"][0]["type"], error_type, "{uri} -> {body}");
        assert_eq!(body["detail"][0]["loc"], json!(["query", field]));
    }
}

#[tokio::test]
async fn comicvine_lookup_maps_every_selected_column() {
    let (state, token, _csrf, _guard) = setup().await;
    let (status, body) = get(
        &state,
        &token,
        &format!("/api/v1/issue-identity/cbl-sources/by-comicvine-issue/{ISSUE_ID}"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["comicvine_issue_id"], ISSUE_ID);
    assert_eq!(body["occurrences_total"], 2);
    assert_eq!(body["lists_total"], 1);
    assert_eq!(body["occurrences_offset"], 0);
    assert_eq!(body["occurrences_limit"], 50);
    let occurrences = body["occurrences"].as_array().unwrap();
    assert_eq!(occurrences.len(), 2, "{body}");
    // A single off-by-one in the SELECT/`row.get` mapping used to read an int4
    // position into a String and panic here, or read past the last column.
    let first = &occurrences[0];
    assert_eq!(first["list_id"], 1);
    assert_eq!(first["list_name"], "Mister Miracle 1989");
    assert_eq!(first["source_path"], PUBLIC_SOURCE_PATH);
    assert_eq!(first["source_repository"], PUBLIC_REPOSITORY);
    assert_eq!(
        first["source_ref"],
        format!("{PUBLIC_REPOSITORY}:{PUBLIC_SOURCE_PATH}")
    );
    assert_eq!(first["revision_sha"], "rev-1");
    assert_eq!(first["position"], 0);
    assert_eq!(first["series_name"], "Mister Miracle");
    assert_eq!(first["issue_number"], "1");
    assert_eq!(first["volume_year"], 1989);
    assert_eq!(first["publication_year"], 1989);
    assert_eq!(first["comicvine_issue_id"], ISSUE_ID);
    assert_eq!(first["comicvine_volume_id"], VOLUME_ID);
    assert_eq!(occurrences[1]["position"], 1);
}

#[tokio::test]
async fn comicvine_lookup_blank_id_uses_422_plain_detail() {
    let (state, token, _csrf, _guard) = setup().await;
    let (status, body) = get(
        &state,
        &token,
        "/api/v1/issue-identity/cbl-sources/by-comicvine-issue/%20%20",
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(body["detail"], "Comic Vine issue ID must not be blank");
}

#[tokio::test]
async fn comicvine_lookup_validation_matches_fastapi_422() {
    let (state, token, _csrf, _guard) = setup().await;
    for (suffix, field, error_type) in [
        ("?offset=-1", "offset", "greater_than_equal"),
        ("?limit=0", "limit", "greater_than_equal"),
        ("?limit=201", "limit", "less_than_equal"),
        ("?limit=abc", "limit", "int_parsing"),
    ] {
        let uri =
            format!("/api/v1/issue-identity/cbl-sources/by-comicvine-issue/{ISSUE_ID}{suffix}");
        let (status, body) = get(&state, &token, &uri).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{uri} -> {body}");
        assert_eq!(body["detail"][0]["type"], error_type, "{uri} -> {body}");
        assert_eq!(body["detail"][0]["loc"], json!(["query", field]));
    }

    let long_id = "x".repeat(101);
    let uri = format!("/api/v1/issue-identity/cbl-sources/by-comicvine-issue/{long_id}");
    let (status, body) = get(&state, &token, &uri).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(body["detail"][0]["type"], "string_too_long");
    assert_eq!(
        body["detail"][0]["loc"],
        json!(["path", "comicvine_issue_id"])
    );
    assert_eq!(body["detail"][0]["ctx"]["max_length"], 100);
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

#[tokio::test]
async fn compare_cbl_sources_ranks_and_validates() {
    let (state, token, csrf, _guard) = setup().await;
    let (status, body) = post_json(
        &state,
        &token,
        &csrf,
        "/api/v1/issue-identity/cbl-sources/compare",
        json!({"comicvine_issue_ids": [ISSUE_ID, "4000-999"]}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["input_total"], 2);
    assert_eq!(body["comicvine_issue_ids"], json!([ISSUE_ID, "4000-999"]));
    assert!(body["candidates_total"].as_i64().unwrap() >= 1, "{body}");
    let first = &body["candidates"][0];
    assert_eq!(first["list_id"], 1);
    assert_eq!(first["matched_input_count"], 1);
    assert_eq!(first["missing_input_ids"], json!(["4000-999"]));

    let (status, body) = post_json(
        &state,
        &token,
        &csrf,
        "/api/v1/issue-identity/cbl-sources/compare?limit=0",
        json!({"comicvine_issue_ids": [ISSUE_ID]}),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(body["detail"][0]["loc"], json!(["query", "limit"]));
}

#[tokio::test]
async fn reading_list_candidates_reports_gaps_and_ranks() {
    let (state, token, _csrf, _guard) = setup().await;

    // Resolve the authenticated user's id from /api/v2/auth/me.
    let (status, me) = get(&state, &token, "/api/v2/auth/me").await;
    assert_eq!(status, StatusCode::OK, "{me}");
    let user_id = me["id"].as_i64().unwrap() as i32;

    let conn = state.pool.get().await.unwrap();
    conn.batch_execute(&format!(
        r#"
        INSERT INTO threads (id, user_id, title, issues_remaining, queue_position, status, total_issues, reading_progress, created_at)
        VALUES (910, {user_id}, 'Owned Series', 1, 1, 'active', 2, 'in_progress', NOW());
        INSERT INTO issues (id, thread_id, issue_number, position, status, created_at)
        VALUES (9101, 910, '1', 0, 'unread', NOW()),
               (9102, 910, '2', 1, 'unread', NOW());
        INSERT INTO external_identities (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
        VALUES (911, 'comicvine', 'issue', '{ISSUE_ID}', '{{}}'::json, NOW(), NOW())
        ON CONFLICT DO NOTHING;
        INSERT INTO issue_external_identity_mappings (issue_id, external_identity_id, status, evidence_source, evidence_json, created_at, updated_at)
        SELECT 9101, ei.id, 'confirmed', 'test', '{{}}'::json, NOW(), NOW()
        FROM external_identities ei
        WHERE ei.provider = 'comicvine' AND ei.entity_type = 'issue' AND ei.external_id = '{ISSUE_ID}';
        INSERT INTO custom_cbl_lists (id, user_id, name, description, mode, created_at, updated_at, overlap_decisions_updated_at)
        VALUES (910, {user_id}, 'My List', NULL, 'loose', NOW(), NOW(), NOW());
        INSERT INTO custom_cbl_entries (id, list_id, issue_id, position, created_at, is_checkpoint, checkpoint_target_issue_ids, gate, skipped)
        VALUES (9101, 910, 9101, 0, NOW(), false, '[]'::json, 'none', false),
               (9102, 910, 9102, 1, NOW(), false, '[]'::json, 'none', false);
        "#
    ))
    .await
    .unwrap();

    let (status, body) = get(
        &state,
        &token,
        "/api/v1/issue-identity/reading-lists/910/cbl-candidates",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["list_id"], 910);
    assert_eq!(body["list_name"], "My List");
    assert_eq!(body["input_entry_count"], 2);
    assert_eq!(body["input_confirmed_total"], 1);
    assert_eq!(body["input_missing_count"], 1);
    assert_eq!(body["input_conflict_count"], 0);
    assert_eq!(body["input_ids"], json!([ISSUE_ID]));
    let entries = body["entries"].as_array().unwrap();
    assert_eq!(entries.len(), 2, "{body}");
    assert_eq!(entries[0]["identity_status"], "confirmed");
    assert_eq!(entries[0]["comicvine_issue_id"], ISSUE_ID);
    assert_eq!(entries[1]["identity_status"], "missing");
    assert!(entries[1]["comicvine_issue_id"].is_null(), "{body}");
    assert!(body["candidates_total"].as_i64().unwrap() >= 1, "{body}");
    let first = &body["candidates"][0];
    assert_eq!(first["list_id"], 1);
    assert_eq!(first["matched_input_count"], 1);
    assert_eq!(first["missing_input_ids"], json!([]));
}

#[tokio::test]
async fn adoption_preview_returns_preview_shape_for_active_list() {
    let (state, token, _csrf, _guard) = setup().await;
    let (status, body) = get(
        &state,
        &token,
        "/api/v1/issue-identity/cbl/1/adoption-preview",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["source"]["source_list_id"], 1);
    assert_eq!(
        body["source"]["source_path"], MIRROR_SOURCE_PATH,
        "adoption preview must return raw stored source_path like Python"
    );
    assert!(body["total_positions"].as_i64().unwrap() >= 1, "{body}");
    assert!(body["entries"].is_array(), "{body}");
    assert!(body["summary"]["final_adopted_count"].is_number(), "{body}");
}

#[tokio::test]
async fn adoption_plan_returns_preview_shape_for_active_list() {
    let (state, token, csrf, _guard) = setup().await;
    let (status, body) = post_json(
        &state,
        &token,
        &csrf,
        "/api/v1/issue-identity/cbl/1/adoption-plan",
        json!({"series_decisions": {}, "entry_decisions": {}}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["source"]["source_list_id"], 1);
    assert_eq!(
        body["source"]["source_path"], MIRROR_SOURCE_PATH,
        "adoption plan must return raw stored source_path like Python"
    );
    assert!(body["total_positions"].as_i64().unwrap() >= 1, "{body}");
    assert!(body["entries"].is_array(), "{body}");
    assert!(body["summary"]["final_adopted_count"].is_number(), "{body}");
}

#[tokio::test]
async fn adoption_commit_rejects_stale_fingerprint() {
    let (state, token, csrf, _guard) = setup().await;
    let (status, body) = post_json(
        &state,
        &token,
        &csrf,
        "/api/v2/reading-lists/1/adoption-commits",
        json!({
            "entry_decisions": {},
            "series_decisions": [],
            "series_overrides": [],
            "content_hash": "wrong",
            "revision_sha": "rev-1"
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["detail"]["code"], "stale_preview");
}

#[tokio::test]
async fn adoption_commit_creates_plan_with_valid_fingerprint() {
    let (state, token, csrf, _guard) = setup().await;
    let (status, body) = post_json(
        &state,
        &token,
        &csrf,
        "/api/v2/reading-lists/1/adoption-commits",
        json!({
            "entry_decisions": {},
            "series_decisions": [],
            "series_overrides": [],
            "content_hash": "h-mm",
            "revision_sha": "rev-1"
        }),
    )
    .await;
    assert!(
        status == StatusCode::CREATED || status == StatusCode::OK,
        "{status} {body}"
    );
    assert!(body["id"].as_i64().unwrap() > 0, "{body}");
    assert!(body["lanes"].is_array(), "{body}");
    assert!(body["nodes"].is_array(), "{body}");
    assert!(body["reused_positions"].is_array(), "{body}");
    assert!(body["created_positions"].is_array(), "{body}");
    assert!(body["excluded_positions"].is_array(), "{body}");
    assert!(body["unresolved_positions"].is_array(), "{body}");
}

#[tokio::test]
async fn adoption_commit_persists_canonical_reading_list_and_plan_projection_issue_5523() {
    let (state, token, csrf, _guard) = setup().await;
    let (status, body) = post_json(
        &state,
        &token,
        &csrf,
        "/api/v2/reading-lists/1/adoption-commits",
        json!({
            "entry_decisions": {},
            "series_decisions": [],
            "series_overrides": [
                {"cbl_position": 0, "decision": "include"},
                {"cbl_position": 1, "decision": "exclude"}
            ],
            "content_hash": "h-mm",
            "revision_sha": "rev-1"
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{status} {body}");
    let plan_id = body["id"].as_i64().unwrap() as i32;
    assert_eq!(body["created_positions"], json!([0]), "{body}");
    assert_eq!(body["excluded_positions"], json!([1]), "{body}");

    let conn = state.pool.get().await.unwrap();
    let source_row = conn
        .query_one(
            "SELECT custom_cbl_list_id FROM reading_plan_sources
             WHERE plan_id = $1 AND custom_cbl_list_id IS NOT NULL
             ORDER BY id DESC LIMIT 1",
            &[&plan_id],
        )
        .await
        .unwrap();
    let list_id: i32 = source_row.get(0);
    assert!(list_id > 0, "canonical reading list must be created");

    let entries: Vec<(i32, i32)> = conn
        .query(
            "SELECT issue_id, position FROM custom_cbl_entries WHERE list_id = $1 ORDER BY position, id",
            &[&list_id],
        )
        .await
        .unwrap()
        .into_iter()
        .map(|row| (row.get(0), row.get(1)))
        .collect();
    assert_eq!(
        entries.len(),
        1,
        "exactly the approved entry should be persisted: {entries:?}"
    );

    let (reader_status, reader_body) = get(
        &state,
        &token,
        &format!("/api/v2/continuity-plans/{plan_id}/reader"),
    )
    .await;
    assert_eq!(reader_status, StatusCode::OK, "{reader_body}");
    assert_eq!(reader_body["progress"]["total_issues"], 1, "{reader_body}");
    assert_eq!(reader_body["progress"]["read_issues"], 0, "{reader_body}");
    let lanes = reader_body["lanes"].as_array().unwrap();
    let issue_count: usize = lanes
        .iter()
        .map(|lane| lane["issues"].as_array().map(|a| a.len()).unwrap_or(0))
        .sum();
    assert_eq!(issue_count, 1, "{reader_body}");

    // Canonical list is discoverable/reopenable by stable ID.
    let (list_status, list_body) =
        get(&state, &token, &format!("/api/v2/reading-lists/{list_id}")).await;
    assert_eq!(list_status, StatusCode::OK, "{list_body}");
    assert_eq!(list_body["id"], list_id, "{list_body}");
    let list_entries = list_body["entries"].as_array().unwrap();
    assert_eq!(list_entries.len(), 1, "{list_body}");

    // Repeat Add/Update keeps same source-linked list ID and no duplicate unrelated legacy plan.
    let plans_before: i64 = conn
        .query_one("SELECT COUNT(*)::bigint FROM continuity_plans WHERE user_id = (SELECT id FROM users WHERE username LIKE 'issue-identity-%' ORDER BY id DESC LIMIT 1)", &[])
        .await
        .unwrap()
        .get(0);
    let (status2, body2) = post_json(
        &state,
        &token,
        &csrf,
        &format!("/api/v2/reading-lists/1/reading-plans/{plan_id}/adoption-commits"),
        json!({
            "entry_decisions": {},
            "series_decisions": [],
            "series_overrides": [
                {"cbl_position": 0, "decision": "include"},
                {"cbl_position": 1, "decision": "exclude"}
            ],
            "content_hash": "h-mm",
            "revision_sha": "rev-1"
        }),
    )
    .await;
    assert_eq!(status2, StatusCode::OK, "{status2} {body2}");
    let source_row2 = conn
        .query_one(
            "SELECT custom_cbl_list_id FROM reading_plan_sources
             WHERE plan_id = $1 AND custom_cbl_list_id IS NOT NULL
             ORDER BY id DESC LIMIT 1",
            &[&plan_id],
        )
        .await
        .unwrap();
    let list_id2: i32 = source_row2.get(0);
    assert_eq!(
        list_id2, list_id,
        "repeat add/update must keep same source-linked list ID"
    );
    let plans_after: i64 = conn
        .query_one("SELECT COUNT(*)::bigint FROM continuity_plans WHERE user_id = (SELECT id FROM users WHERE username LIKE 'issue-identity-%' ORDER BY id DESC LIMIT 1)", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        plans_after, plans_before,
        "repeat add/update must not create duplicate unrelated legacy plan"
    );
}
