#![allow(clippy::unwrap_used, clippy::expect_used)]
//! DB-backed HTTP regressions for the canonical v2 CBL source comparison and
//! Reading List candidate discovery (#5713).
//!
//! These exercise the mounted router against the canonical disposable
//! PostgreSQL schema and prove: AIP-136 stateless bulk ranking never gates
//! Roll; the AIP-132 owned candidate collection ranks coverage and provenance
//! with cross-account denial; unknown identities return no matches; a large
//! source set returns a bounded page; retired v1 paths return 404.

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

async fn setup() -> (Arc<AppState>, String, tokio::sync::MutexGuard<'static, ()>) {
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
    let username = format!("cbl-sources-v2-{suffix}");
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
    seed_catalog(&state).await;
    (state, token, guard)
}

async fn send(state: &Arc<AppState>, request: Request<Body>) -> (StatusCode, Value) {
    let response = router(state.clone()).oneshot(request).await.unwrap();
    let status = response.status();
    // Comparison on a large source set returns up to 100 ranked candidates.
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
          (3, 1, 'Special/Percent%List.cbl', 'Percent%List', 1, 'h-pct', 'rev-1', TRUE, NOW(), NOW()),
          (4, 1, 'DC/Archived/Dead.cbl', 'Archived', 1, 'h-dead', 'rev-1', FALSE, NOW(), NOW()),
          -- Root-level lists are the direct children the folder browse page
          -- selects; two of them make the one-item page continue to page two.
          (5, 1, 'Root One.cbl', 'Root One', 1, 'h-root-1', 'rev-1', TRUE, NOW(), NOW()),
          (6, 1, 'Root Two.cbl', 'Root Two', 1, 'h-root-2', 'rev-1', TRUE, NOW(), NOW());

        INSERT INTO external_identities
          (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
        VALUES
          (1, 'comicvine', 'issue', '{ISSUE_ID}', '{{}}'::json, NOW(), NOW()),
          (2, 'comicvine', 'series', '4050-9', '{{}}'::json, NOW(), NOW()),
          (3, 'other-provider', 'issue', '{ISSUE_ID}', '{{}}'::json, NOW(), NOW());

        INSERT INTO cbl_source_entries
          (id, list_id, "position", series_name, issue_number, volume_year,
           publication_year, external_issue_identity_id, external_series_identity_id, created_at)
        VALUES
          (1, 1, 0, 'Mister Miracle', '1', 1989, 1989, 1, 2, NOW()),
          (2, 1, 1, 'Mister Miracle', '2', 1989, 1989, 1, 2, NOW()),
          (3, 2, 0, 'Justice League', '1', 1987, NULL, NULL, NULL, NOW());

        -- A reader-owned list must never appear in the shared catalog.
        INSERT INTO custom_cbl_lists (id, user_id, name, mode, created_at, updated_at)
        VALUES (101, (SELECT id FROM users ORDER BY id DESC LIMIT 1),
                'PRIVATE READER LIST SHOULD NOT LEAK', 'loose', NOW(), NOW());
        "#
    ))
    .await
    .unwrap();
}

const CSRF: &str = "synthetic-cbl-csrf";

async fn post_json(
    state: &Arc<AppState>,
    token: &str,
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
            .header("x-csrf-token", CSRF)
            .header(header::COOKIE, format!("csrf_token={CSRF}"))
            .body(Body::from(body.to_string()))
            .unwrap(),
    )
    .await
}

async fn current_user_id(state: &Arc<AppState>, token: &str) -> i32 {
    let (status, me) = get(state, token, "/api/v2/auth/me").await;
    assert_eq!(status, StatusCode::OK, "{me}");
    me["id"].as_i64().unwrap() as i32
}

/// Seed a three-entry owned list: one confirmed identity, one missing entry and
/// one entry with two confirmed identities (a conflict). It also adds an active
/// source list whose entry points at the same external id from another provider,
/// so the exclusion assertion cannot pass merely because the list is inactive.
async fn seed_ranked_owned_list(state: &Arc<AppState>, user_id: i32) {
    let conn = state.pool.get().await.unwrap();
    conn.batch_execute(&format!(
        r#"
        INSERT INTO threads (id, user_id, title, issues_remaining, queue_position, status, total_issues, reading_progress, created_at)
        VALUES (910, {user_id}, 'Owned Series', 1, 1, 'active', 3, 'in_progress', NOW());
        INSERT INTO issues (id, thread_id, issue_number, position, status, created_at)
        VALUES (9101, 910, '1', 0, 'unread', NOW()),
               (9102, 910, '2', 1, 'unread', NOW()),
               (9103, 910, '3', 2, 'unread', NOW());
        INSERT INTO external_identities (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
        VALUES (910, 'comicvine', 'issue', '4000-777', '{{}}'::json, NOW(), NOW()),
               (911, 'comicvine', 'issue', '4000-778', '{{}}'::json, NOW(), NOW());
        INSERT INTO issue_external_identity_mappings (issue_id, external_identity_id, status, evidence_source, evidence_json, created_at, updated_at)
        VALUES (9101, 1, 'confirmed', 'test', '{{}}'::json, NOW(), NOW()),
               (9103, 910, 'confirmed', 'test', '{{}}'::json, NOW(), NOW()),
               (9103, 911, 'confirmed', 'test', '{{}}'::json, NOW(), NOW());
        INSERT INTO custom_cbl_lists (id, user_id, name, description, mode, created_at, updated_at, overlap_decisions_updated_at)
        VALUES (910, {user_id}, 'Owned Candidates', NULL, 'loose', NOW(), NOW(), NOW());
        INSERT INTO custom_cbl_entries (id, list_id, issue_id, position, created_at, is_checkpoint, checkpoint_target_issue_ids, gate, skipped)
        VALUES (9101, 910, 9101, 0, NOW(), false, '[]'::json, 'none', false),
               (9102, 910, 9102, 1, NOW(), false, '[]'::json, 'none', false),
               (9103, 910, 9103, 2, NOW(), false, '[]'::json, 'none', false);
        INSERT INTO cbl_source_lists (id, source_id, source_path, name, declared_issue_count, content_hash, revision_sha, active, created_at, updated_at)
        VALUES (7, 1, 'DC/Other/Other.cbl', 'Other Provider', 1, 'h-other', 'rev-1', TRUE, NOW(), NOW());
        INSERT INTO cbl_source_entries (id, list_id, "position", series_name, issue_number, volume_year, publication_year, external_issue_identity_id, external_series_identity_id, created_at)
        VALUES (7, 7, 0, 'Other', '1', 2020, 2020, 3, NULL, NOW());
        "#
    ))
    .await
    .unwrap();
}

async fn seed_single_owned_issue(
    state: &Arc<AppState>,
    user_id: i32,
    list_id: i32,
    thread_id: i32,
    issue_id: i32,
    external_id: &str,
) {
    let conn = state.pool.get().await.unwrap();
    conn.batch_execute(&format!(
        r#"
        INSERT INTO threads (id, user_id, title, issues_remaining, queue_position, status, total_issues, reading_progress, created_at)
        VALUES ({thread_id}, {user_id}, 'Single Series', 1, 1, 'active', 1, 'not_started', NOW());
        INSERT INTO issues (id, thread_id, issue_number, position, status, created_at)
        VALUES ({issue_id}, {thread_id}, '1', 0, 'unread', NOW());
        INSERT INTO external_identities (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
        VALUES ({list_id}, 'comicvine', 'issue', '{external_id}', '{{}}'::json, NOW(), NOW());
        INSERT INTO issue_external_identity_mappings (issue_id, external_identity_id, status, evidence_source, evidence_json, created_at, updated_at)
        VALUES ({issue_id}, {list_id}, 'confirmed', 'test', '{{}}'::json, NOW(), NOW());
        INSERT INTO custom_cbl_lists (id, user_id, name, description, mode, created_at, updated_at, overlap_decisions_updated_at)
        VALUES ({list_id}, {user_id}, 'Single List', NULL, 'loose', NOW(), NOW(), NOW());
        INSERT INTO custom_cbl_entries (id, list_id, issue_id, position, created_at, is_checkpoint, checkpoint_target_issue_ids, gate, skipped)
        VALUES ({list_id}, {list_id}, {issue_id}, 0, NOW(), false, '[]'::json, 'none', false);
        "#
    ))
    .await
    .unwrap();
}

#[tokio::test]
async fn owned_candidates_rank_coverage_and_provenance_without_gating_roll() {
    let (state, token, _guard) = setup().await;
    let user_id = current_user_id(&state, &token).await;
    seed_ranked_owned_list(&state, user_id).await;

    let conn = state.pool.get().await.unwrap();
    let events_before: i64 = conn
        .query_one(
            "SELECT COUNT(*)::bigint FROM events WHERE user_id = $1",
            &[&user_id],
        )
        .await
        .unwrap()
        .get(0);

    let (status, body) = get(
        &state,
        &token,
        "/api/v2/readingLists/910/cblCandidates?limit=50",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["list_id"], 910);
    assert_eq!(body["list_name"], "Owned Candidates");
    assert_eq!(body["input_entry_count"], 3);
    assert_eq!(body["input_confirmed_total"], 1);
    assert_eq!(body["input_missing_count"], 1);
    assert_eq!(body["input_conflict_count"], 1);
    assert_eq!(body["input_ids"], json!([ISSUE_ID]));
    let entries = body["entries"].as_array().unwrap();
    assert_eq!(entries.len(), 3, "{body}");
    assert_eq!(entries[0]["identity_status"], "confirmed");
    assert_eq!(entries[0]["comicvine_issue_id"], ISSUE_ID);
    assert_eq!(entries[1]["identity_status"], "missing");
    assert!(entries[1]["comicvine_issue_id"].is_null(), "{body}");
    assert_eq!(entries[2]["identity_status"], "conflict");
    assert_eq!(
        entries[2]["comicvine_issue_ids"],
        json!(["4000-777", "4000-778"])
    );

    let candidates = body["candidates"].as_array().unwrap();
    assert_eq!(candidates.len(), 1, "{body}");
    let first = &candidates[0];
    assert_eq!(first["list_id"], 1);
    assert_eq!(first["list_name"], "Mister Miracle 1989");
    assert_eq!(first["matched_input_count"], 1);
    assert_eq!(first["matched_occurrence_count"], 2);
    assert_eq!(first["duplicate_match_count"], 1);
    assert_eq!(first["missing_input_ids"], json!([]));
    assert_eq!(first["input_coverage_percentage"], 100);
    assert_eq!(first["source_coverage_percentage"], 100);
    assert_eq!(first["order_status"], "not_comparable");
    assert_eq!(first["source_repository"], PUBLIC_REPOSITORY);
    assert_eq!(first["source_path"], PUBLIC_SOURCE_PATH);
    // The inactive list and the other-provider list must never be candidates.
    assert!(candidates.iter().all(|item| item["list_id"] != 3));
    assert!(candidates.iter().all(|item| item["list_id"] != 7));

    // Comparison is read-only: it must not append a Roll event or otherwise
    // gate the reader's Roll eligibility.
    let events_after: i64 = conn
        .query_one(
            "SELECT COUNT(*)::bigint FROM events WHERE user_id = $1",
            &[&user_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(events_before, events_after);

    let (status, compared) = post_json(
        &state,
        &token,
        "/api/v2/cblSources:compare?limit=50",
        json!({"comicvine_issue_ids": [ISSUE_ID, "4000-999"]}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{compared}");
    assert_eq!(compared["input_total"], 2);
    assert_eq!(
        compared["comicvine_issue_ids"],
        json!([ISSUE_ID, "4000-999"])
    );
    assert_eq!(compared["candidates"][0]["list_id"], 1);
    assert_eq!(
        compared["candidates"][0]["missing_input_ids"],
        json!(["4000-999"])
    );

    let events_after_compare: i64 = conn
        .query_one(
            "SELECT COUNT(*)::bigint FROM events WHERE user_id = $1",
            &[&user_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(events_before, events_after_compare);
}

#[tokio::test]
async fn owned_candidates_and_compare_return_no_matches_for_unknown_identities() {
    let (state, token, _guard) = setup().await;
    let user_id = current_user_id(&state, &token).await;
    seed_single_owned_issue(&state, user_id, 920, 920, 9201, "4000-999").await;

    let (status, body) = get(&state, &token, "/api/v2/readingLists/920/cblCandidates").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["input_entry_count"], 1);
    assert_eq!(body["input_confirmed_total"], 1);
    assert_eq!(body["input_missing_count"], 0);
    assert_eq!(body["input_conflict_count"], 0);
    assert_eq!(body["input_ids"], json!(["4000-999"]));
    assert_eq!(body["candidates_total"], 0);
    assert_eq!(body["candidates"], json!([]));

    let (status, compared) = post_json(
        &state,
        &token,
        "/api/v2/cblSources:compare",
        json!({"comicvine_issue_ids": ["4000-999"]}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{compared}");
    assert_eq!(compared["candidates_total"], 0);
    assert_eq!(compared["candidates"], json!([]));
}

#[tokio::test]
async fn compare_bounds_a_large_source_set_to_the_requested_limit() {
    let (state, token, _guard) = setup().await;
    let conn = state.pool.get().await.unwrap();
    conn.batch_execute(
        r#"
        INSERT INTO cbl_source_lists
          (id, source_id, source_path, name, declared_issue_count, content_hash,
           revision_sha, active, created_at, updated_at)
        SELECT 1000 + g, 1, 'Large/List ' || g || '.cbl', 'Large ' || g, 1,
               'h-' || g, 'rev-1', TRUE, NOW(), NOW()
        FROM generate_series(1, 120) AS g;
        INSERT INTO cbl_source_entries
          (id, list_id, "position", series_name, issue_number, volume_year,
           publication_year, external_issue_identity_id, external_series_identity_id, created_at)
        SELECT 10000 + g, 1000 + g, 0, 'Mister Miracle', '1', 1989, 1989, 1, NULL, NOW()
        FROM generate_series(1, 120) AS g;
        "#,
    )
    .await
    .unwrap();

    let (status, body) = post_json(
        &state,
        &token,
        "/api/v2/cblSources:compare?limit=100",
        json!({"comicvine_issue_ids": [ISSUE_ID]}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(
        body["candidates_total"].as_i64().unwrap() >= 120,
        "the full matching set is counted: {body}"
    );
    let candidates = body["candidates"].as_array().unwrap();
    assert_eq!(candidates.len(), 100, "the returned page stays bounded");
    let mut ids: Vec<i64> = candidates
        .iter()
        .map(|item| item["list_id"].as_i64().unwrap())
        .collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), 100, "candidates are distinct sources");
}

#[tokio::test]
async fn owned_candidates_deny_a_foreign_list_with_404() {
    let (state, token, _guard) = setup().await;
    let conn = state.pool.get().await.unwrap();
    let other_user: i32 = conn
        .query_one(
            "INSERT INTO users (username, created_at) VALUES ('other-candidate-owner', NOW()) RETURNING id",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    conn.execute(
        "INSERT INTO custom_cbl_lists (id, user_id, name, description, mode, created_at, updated_at, overlap_decisions_updated_at)
         VALUES (930, $1, 'Foreign List', NULL, 'loose', NOW(), NOW(), NOW())",
        &[&other_user],
    )
    .await
    .unwrap();

    let (status, body) = get(&state, &token, "/api/v2/readingLists/930/cblCandidates").await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    assert_eq!(body["detail"], "Custom CBL 930 not found", "{body}");
}

#[tokio::test]
async fn retired_v1_comparison_and_candidate_paths_return_404() {
    let (state, token, _guard) = setup().await;
    let (status, body) = post_json(
        &state,
        &token,
        "/api/v1/issue-identity/cbl-sources/compare",
        json!({"comicvine_issue_ids": [ISSUE_ID]}),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    assert_eq!(body["detail"], "Not Found", "{body}");

    let (status, body) = get(
        &state,
        &token,
        "/api/v1/issue-identity/reading-lists/101/cbl-candidates",
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    assert_eq!(body["detail"], "Not Found", "{body}");
}
