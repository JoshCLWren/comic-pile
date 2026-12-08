#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Native HTTP regressions for the #6418 CBL adoption title/number fallback.
//!
//! CBL source entries often name a series without its volume year (`Nova #1`)
//! while owned threads store the year (`Nova (2007)`). The batched adoption
//! resolver must strip a trailing four-digit parenthesized year before comparing
//! series titles, and must keep same-name volumes ambiguous.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{config::Config, router, test_support, AppState};
use serde_json::{json, Value};
use std::sync::Arc;
use tower::ServiceExt;

const MIRROR_REPOSITORY: &str = "/mnt/bigdata/CBL-ReadingLists";
const MIRROR_SOURCE_PATH: &str =
    "/mnt/bigdata/CBL-ReadingLists/DC/Mister Miracle (1989)/Mister Miracle.cbl";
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

    let (token, csrf) = create_test_user(&state, "issue-identity-6418").await;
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
            .header("cookie", format!("csrf_token={csrf}"))
            .body(Body::from(body.to_string()))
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

/// #6418: a CBL source entry naming a series without its volume year
/// (`Nova #1`) must resolve through the batched title/number fallback against
/// an owned thread that stores the year (`Nova (2007)`), while a sibling entry
/// without a year suffix keeps matching exactly as before.
#[tokio::test]
async fn adoption_plan_resolves_year_less_cbl_series_to_owned_thread_issue_6418() {
    let (state, token, csrf, _guard) = setup().await;

    let (status, me) = get(&state, &token, "/api/v2/auth/me").await;
    assert_eq!(status, StatusCode::OK, "{me}");
    let user_id = me["id"].as_i64().unwrap() as i32;

    let conn = state.pool.get().await.unwrap();
    conn.batch_execute(&format!(
        r#"
        INSERT INTO cbl_sources (id, repository, revision_sha, synced_at, created_at, updated_at)
        VALUES (41, '{MIRROR_REPOSITORY}-nova', 'rev-41', NOW(), NOW(), NOW());
        INSERT INTO cbl_source_lists
          (id, source_id, source_path, name, declared_issue_count, content_hash,
           revision_sha, active, created_at, updated_at)
        VALUES
          (41, 41, 'DC/Nova/Nova.cbl', 'Nova', 2, 'h-nova', 'rev-41', TRUE, NOW(), NOW());
        INSERT INTO external_identities
          (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
        VALUES
          (41, 'comicvine', 'issue', '4000-nova', '{{}}'::json, NOW(), NOW()),
          (43, 'comicvine', 'issue', '4000-exalted', '{{}}'::json, NOW(), NOW()),
          (45, 'comicvine', 'series', '4050-exalted', '{{}}'::json, NOW(), NOW()),
          (46, 'comicvine', 'series', '4050-nova', '{{}}'::json, NOW(), NOW());
        INSERT INTO cbl_source_entries
          (id, list_id, "position", series_name, issue_number, volume_year,
           publication_year, external_issue_identity_id, external_series_identity_id, created_at)
        VALUES
          (41, 41, 0, 'Nova', '1', NULL, NULL, 41, 46, NOW()),
          (43, 41, 1, 'Exalted', '1', 2001, 2001, 43, 45, NOW());
        INSERT INTO threads (id, user_id, title, issues_remaining, queue_position, status, total_issues, reading_progress, created_at)
        VALUES
          (931, {user_id}, 'Nova (2007)', 1, 90, 'active', 1, 'in_progress', NOW()),
          (932, {user_id}, 'Exalted', 1, 91, 'active', 1, 'in_progress', NOW());
        INSERT INTO issues (id, thread_id, issue_number, position, status, created_at)
        VALUES (9311, 931, '1', 0, 'unread', NOW()),
               (9321, 932, '1', 0, 'unread', NOW());
        INSERT INTO thread_external_series_mappings (thread_id, external_identity_id, status, evidence_source, created_at, updated_at)
        VALUES (931, 46, 'confirmed', 'test', NOW(), NOW()),
               (932, 45, 'confirmed', 'test', NOW(), NOW());
        "#
    ))
    .await
    .unwrap();

    let (status, body) = post_json(
        &state,
        &token,
        &csrf,
        "/api/v1/issue-identity/cbl/41/adoption-plan",
        json!({"series_decisions": {}, "entry_decisions": {}}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["total_positions"], 2, "{body}");
    let entries = body["entries"].as_array().unwrap();
    assert_eq!(entries[0]["series_name"], "Nova", "{body}");
    assert_eq!(entries[0]["issue_number"], "1", "{body}");
    assert_eq!(
        entries[0]["resolution_status"], "resolved_via_title_number_fallback",
        "{body}"
    );
    assert_eq!(
        entries[0]["adoption_decision"], "included_existing",
        "{body}"
    );
    assert_eq!(entries[0]["adopted"], true, "{body}");
    assert_eq!(entries[0]["resolved_issue_id"], 9311, "{body}");
    // A title without a year suffix keeps matching exactly as before.
    assert_eq!(
        entries[1]["resolution_status"], "resolved_via_title_number_fallback",
        "{body}"
    );
    assert_eq!(
        entries[1]["adoption_decision"], "included_existing",
        "{body}"
    );
    assert_eq!(entries[1]["resolved_issue_id"], 9321, "{body}");
}

/// #6418: two same-named volumes holding the same issue number stay ambiguous
/// and source-only instead of claiming one of them after year normalization.
#[tokio::test]
async fn adoption_plan_keeps_same_name_year_volumes_ambiguous_issue_6418() {
    let (state, token, csrf, _guard) = setup().await;

    let (status, me) = get(&state, &token, "/api/v2/auth/me").await;
    assert_eq!(status, StatusCode::OK, "{me}");
    let user_id = me["id"].as_i64().unwrap() as i32;

    let conn = state.pool.get().await.unwrap();
    conn.batch_execute(&format!(
        r#"
        INSERT INTO cbl_sources (id, repository, revision_sha, synced_at, created_at, updated_at)
        VALUES (42, '{MIRROR_REPOSITORY}-nova', 'rev-42', NOW(), NOW(), NOW());
        INSERT INTO cbl_source_lists
          (id, source_id, source_path, name, declared_issue_count, content_hash,
           revision_sha, active, created_at, updated_at)
        VALUES
          (42, 42, 'DC/Nova2/Nova.cbl', 'Nova', 1, 'h-nova2', 'rev-42', TRUE, NOW(), NOW());
        INSERT INTO external_identities
          (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
        VALUES
          (42, 'comicvine', 'issue', '4000-nova', '{{}}'::json, NOW(), NOW()),
          (47, 'comicvine', 'series', '4050-nova', '{{}}'::json, NOW(), NOW());
        INSERT INTO cbl_source_entries
          (id, list_id, "position", series_name, issue_number, volume_year,
           publication_year, external_issue_identity_id, external_series_identity_id, created_at)
        VALUES
          (42, 42, 0, 'Nova', '1', NULL, NULL, 42, 47, NOW());
        INSERT INTO threads (id, user_id, title, issues_remaining, queue_position, status, total_issues, reading_progress, created_at)
        VALUES
          (944, {user_id}, 'Nova (2007)', 1, 90, 'active', 1, 'in_progress', NOW()),
          (945, {user_id}, 'Nova (2011)', 1, 91, 'active', 1, 'in_progress', NOW());
        INSERT INTO issues (id, thread_id, issue_number, position, status, created_at)
        VALUES (9441, 944, '1', 0, 'unread', NOW()),
               (9451, 945, '1', 0, 'unread', NOW());
        INSERT INTO thread_external_series_mappings (thread_id, external_identity_id, status, evidence_source, created_at, updated_at)
        VALUES (944, 47, 'confirmed', 'test', NOW(), NOW()),
               (945, 47, 'confirmed', 'test', NOW(), NOW());
        "#
    ))
    .await
    .unwrap();

    let (status, body) = post_json(
        &state,
        &token,
        &csrf,
        "/api/v1/issue-identity/cbl/42/adoption-plan",
        json!({"series_decisions": {}, "entry_decisions": {}}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["total_positions"], 1, "{body}");
    let entry = &body["entries"][0];
    assert_eq!(
        entry["resolution_status"], "ambiguous_title_number_multiple_matches",
        "{body}"
    );
    assert_eq!(entry["adoption_decision"], "unresolved", "{body}");
    assert!(entry["resolved_issue_id"].is_null(), "{body}");
}

/// #6418: titles whose parenthesized suffix is not a four-digit year keep
/// matching exactly as before; only a trailing `<digits>` year is stripped.
#[tokio::test]
async fn adoption_plan_matches_titles_with_non_year_parentheticals_exactly_issue_6418() {
    let (state, token, csrf, _guard) = setup().await;

    let (status, me) = get(&state, &token, "/api/v2/auth/me").await;
    assert_eq!(status, StatusCode::OK, "{me}");
    let user_id = me["id"].as_i64().unwrap() as i32;

    let conn = state.pool.get().await.unwrap();
    conn.batch_execute(&format!(
        r#"
        INSERT INTO cbl_sources (id, repository, revision_sha, synced_at, created_at, updated_at)
        VALUES (43, '{MIRROR_REPOSITORY}-saga', 'rev-43', NOW(), NOW(), NOW());
        INSERT INTO cbl_source_lists
          (id, source_id, source_path, name, declared_issue_count, content_hash,
           revision_sha, active, created_at, updated_at)
        VALUES
          (43, 43, 'DC/Saga/Saga.cbl', 'Saga', 1, 'h-saga', 'rev-43', TRUE, NOW(), NOW());
        INSERT INTO external_identities
          (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
        VALUES
          (48, 'comicvine', 'issue', '4000-saga', '{{}}'::json, NOW(), NOW());
        INSERT INTO cbl_source_entries
          (id, list_id, "position", series_name, issue_number, volume_year,
           publication_year, external_issue_identity_id, external_series_identity_id, created_at)
        VALUES
          (48, 43, 0, 'Saga (Preludes)', '1', NULL, NULL, 48, NULL, NOW());
        INSERT INTO threads (id, user_id, title, issues_remaining, queue_position, status, total_issues, reading_progress, created_at)
        VALUES
          (948, {user_id}, 'Saga (Preludes)', 1, 90, 'active', 1, 'in_progress', NOW());
        INSERT INTO issues (id, thread_id, issue_number, position, status, created_at)
        VALUES (9481, 948, '1', 0, 'unread', NOW());
        "#
    ))
    .await
    .unwrap();

    let (status, body) = post_json(
        &state,
        &token,
        &csrf,
        "/api/v1/issue-identity/cbl/43/adoption-plan",
        json!({"series_decisions": {}, "entry_decisions": {}}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["total_positions"], 1, "{body}");
    let entry = &body["entries"][0];
    assert_eq!(
        entry["resolution_status"], "resolved_via_title_number_fallback",
        "{body}"
    );
    assert_eq!(entry["adoption_decision"], "included_existing", "{body}");
    assert_eq!(entry["resolved_issue_id"], 9481, "{body}");
}
