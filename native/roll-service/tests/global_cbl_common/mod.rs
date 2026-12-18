#![allow(clippy::unwrap_used, clippy::expect_used)]
#![allow(dead_code)]
//! #6288: global CBL definition discovery and trusted authored edits.
//!
//! DB-backed HTTP tests over the canonical migration schema: two synthetic
//! readers discover the same source-backed and custom definitions, adoption
//! state is per-reader, unauthorized edits fail 403, stale revisions fail
//! 409, and a successful authority edit propagates authored fields into
//! every participation while preserving personal skipped/overlap state.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{config::Config, router, test_support, AppState};
use serde_json::Value;
use std::sync::Arc;
use tower::ServiceExt;

pub const SOURCE_DEF: i32 = 9401;
pub const CUSTOM_DEF: i32 = 9402;

pub struct Reader {
    pub id: i32,
    pub token: String,
    pub csrf: String,
}

pub async fn send(
    state: &Arc<AppState>,
    request: Request<Body>,
) -> (StatusCode, Value, Vec<String>) {
    let response = router(state.clone()).oneshot(request).await.unwrap();
    let status = response.status();
    let cookies = response
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok().map(str::to_owned))
        .collect();
    let bytes = to_bytes(response.into_body(), 1 << 20).await.unwrap();
    let body = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, body, cookies)
}

pub async fn register(state: &Arc<AppState>, label: &str) -> Reader {
    let suffix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let username = format!("{label}-{suffix}");
    let (token, csrf, id) =
        comicpile_roll_service::test_support::seeded_user::seed_user(state, &username).await;
    Reader { id, token, csrf }
}

pub async fn authed(
    state: &Arc<AppState>,
    method: &str,
    uri: &str,
    reader: &Reader,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut builder = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::AUTHORIZATION, format!("Bearer {}", reader.token))
        .header("x-csrf-token", &reader.csrf)
        .header(header::COOKIE, format!("csrf_token={}", reader.csrf));
    if body.is_some() {
        builder = builder.header(header::CONTENT_TYPE, "application/json");
    }
    let (status, value, _) = send(
        state,
        builder
            .body(body.map_or_else(Body::empty, |value| Body::from(value.to_string())))
            .unwrap(),
    )
    .await;
    (status, value)
}

/// Seed the shared world: authority A, readers B and C, one source-backed
/// and one custom shared definition, canonical identities, and the
/// authority's own seeded participations (as the #6287 backfill left them).
pub async fn seed_world(state: &Arc<AppState>, a: i32, b: i32, c: i32) {
    let conn = state.pool.get().await.unwrap();
    for (thread_id, user_id, label, queue) in [
        (6101, a, "authority", 11),
        (6102, b, "reader b", 22),
        (6103, c, "reader c", 33),
    ] {
        let rating: Option<f64> = if user_id == b { Some(4.5) } else { None };
        conn.execute(
            "INSERT INTO threads (id, user_id, title, format, issues_remaining, queue_position, status, last_rating, created_at, total_issues)              VALUES ($1,$2,$3,'Comic',3,$4,'active',$5,NOW(),3)",
            &[&thread_id, &user_id, &format!("Shared Series ({label})"), &queue, &rating],
        )
        .await
        .unwrap();
    }
    for (base, thread_id) in [(7101, 6101), (7201, 6102), (7301, 6103)] {
        for n in 1..=3 {
            let (status, read_at) = if base == 7201 && n == 1 {
                ("read", "NOW()")
            } else {
                ("unread", "NULL")
            };
            conn.execute(
                &format!("INSERT INTO issues (id, thread_id, issue_number, position, status, read_at, created_at) VALUES ({}, {}, '{}', {}, '{}', {}, NOW())", base + n - 1, thread_id, n, n, status, read_at),
                &[],
            )
            .await
            .unwrap();
        }
    }
    conn.batch_execute(
        r#"
        INSERT INTO external_identities (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
        VALUES
          (8100, 'comicvine', 'series', 'cv-series-800', '{}'::json, NOW(), NOW()),
          (8109, 'comicvine', 'series', 'cv-series-809', '{}'::json, NOW(), NOW()),
          (8101, 'comicvine', 'issue', 'cv-800-1', '{}'::json, NOW(), NOW()),
          (8102, 'comicvine', 'issue', 'cv-800-2', '{}'::json, NOW(), NOW()),
          (8103, 'comicvine', 'issue', 'cv-800-3', '{}'::json, NOW(), NOW());
        INSERT INTO cbl_sources (id, repository, revision_sha, synced_at, created_at, updated_at)
        VALUES (9101, 'JoshCLWren/CBL-ReadingLists', 'rev-global', NOW(), NOW(), NOW());
        INSERT INTO cbl_source_lists
          (id, source_id, source_path, name, declared_issue_count, content_hash, revision_sha, active, created_at, updated_at)
        VALUES (9201, 9101, 'Marvel/Shared Event.cbl', 'Shared Source Event', 3, 'hash-global', 'rev-global', TRUE, NOW(), NOW());
        "#,
    )
    .await
    .unwrap();
    for (id, issue_id, identity_id) in [
        (8501, 7101, 8101),
        (8502, 7102, 8102),
        (8503, 7103, 8103),
        (8504, 7201, 8101),
        (8505, 7202, 8102),
        (8506, 7203, 8103),
        (8507, 7301, 8101),
    ] {
        conn.execute(
            "INSERT INTO issue_external_identity_mappings (id, issue_id, external_identity_id, status, evidence_source, confidence, created_at, updated_at, evidence_json)              VALUES ($1,$2,$3,'confirmed','seed',1.0,NOW(),NOW(),'{}'::json)",
            &[&id, &issue_id, &identity_id],
        )
        .await
        .unwrap();
    }
    conn.batch_execute(&format!(
        r#"
        INSERT INTO custom_cbl_lists (id, user_id, name, description, mode, created_at, updated_at)
        VALUES
          (9501, {a}, 'Shared Source Event', 'source backed', 'loose', NOW(), NOW()),
          (9502, {a}, 'Custom Shared Path', 'custom', 'strict', NOW(), NOW());
        INSERT INTO custom_cbl_entries
          (id, list_id, issue_id, "position", created_at, is_checkpoint, checkpoint_target_issue_ids, gate, skipped)
        VALUES
          (9551, 9501, 7101, 0, NOW(), false, '[]'::json, 'none', false),
          (9552, 9501, 7102, 1, NOW(), true, '[7101]'::json, 'after_previous', true),
          (9553, 9501, 7103, 2, NOW(), false, '[]'::json, 'none', false),
          (9571, 9502, 7101, 0, NOW(), false, '[]'::json, 'none', false),
          (9572, 9502, 7102, 1, NOW(), false, '[]'::json, 'hold', false);
        INSERT INTO custom_cbl_overlap_decisions
          (id, user_id, list_id, continuing_external_identity_id, waiting_external_identity_id, created_at, updated_at)
        VALUES (9751, {a}, 9501, 8100, 8109, NOW(), NOW());
        INSERT INTO global_cbl_definitions
          (id, definition_key, name, description, mode, authority_user_id, authority_custom_cbl_list_id,
           source_cbl_source_list_id, source_revision_sha, source_content_hash, created_at, updated_at)
        VALUES
          ({SOURCE_DEF}, 'source_list:9201:deadbeef', 'Shared Source Event', 'source backed', 'loose',
           {a}, 9501, 9201, 'rev-global', 'hash-global', NOW(), '2026-01-01 10:00:00+00'),
          ({CUSTOM_DEF}, 'authored:synthetic-custom', 'Custom Shared Path', 'custom', 'strict',
           {a}, 9502, NULL, NULL, NULL, NOW(), '2026-01-01 11:00:00+00');
        INSERT INTO global_cbl_definition_entries
          (id, definition_id, "position", issue_id, external_issue_identity_id, is_checkpoint, checkpoint_target_issue_ids, gate, created_at)
        VALUES
          (9511, {SOURCE_DEF}, 0, 7101, 8101, false, '[]'::json, 'none', NOW()),
          (9512, {SOURCE_DEF}, 1, 7102, 8102, true, '[7101]'::json, 'after_previous', NOW()),
          (9513, {SOURCE_DEF}, 2, 7103, 8103, false, '[]'::json, 'none', NOW()),
          (9514, {CUSTOM_DEF}, 0, 7101, 8101, false, '[]'::json, 'none', NOW()),
          (9515, {CUSTOM_DEF}, 1, 7102, NULL, false, '[]'::json, 'hold', NOW());
        INSERT INTO global_cbl_definition_source_links
          (id, definition_id, cbl_source_list_id, source_revision_sha, source_content_hash, created_at)
        VALUES (9601, {SOURCE_DEF}, 9201, 'rev-global', 'hash-global', NOW());
        INSERT INTO global_cbl_definition_adoptions (id, definition_id, user_id, custom_cbl_list_id, adopted_at)
        VALUES
          (9651, {SOURCE_DEF}, {a}, 9501, NOW()),
          (9652, {CUSTOM_DEF}, {a}, 9502, NOW());
        INSERT INTO global_cbl_definition_unresolved_references
          (id, definition_id, custom_cbl_list_id, "position", external_series_identity_id,
           series_name, issue_number, volume_year, publication_year, evidence_json, created_at)
        VALUES (9701, {SOURCE_DEF}, 9501, 3, 8100, 'Shared Series', '4', 2020, 2020,
                '{{"source":"cbl_source_entry","reason":"missing_external_issue_identity"}}'::jsonb, NOW());
        "#
    ))
    .await
    .unwrap();
}

pub fn entry_issue_ids(list: &Value) -> Vec<i64> {
    list["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["issue_id"].as_i64().unwrap())
        .collect()
}

/// App state for the shared-definition HTTP suites, with fixture-only budgets.
pub async fn setup() -> (Arc<AppState>, tokio::sync::MutexGuard<'static, ()>) {
    let url = test_support::database_url().await;
    let state = Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some(test_support::TEST_JWT_SECRET.into()),
            "RUST_ROLL_POOL_SIZE" => Some("4".into()),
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
    (state, guard)
}

pub async fn insert_definition(
    state: &Arc<AppState>,
    id: i32,
    definition_key: &str,
    name: &str,
    description: &str,
    authority_user_id: i32,
    source_cbl_source_list_id: Option<i32>,
) {
    let conn = state.pool.get().await.unwrap();
    conn.execute(
        "INSERT INTO global_cbl_definitions \
           (id, definition_key, name, description, mode, authority_user_id, \
            source_cbl_source_list_id, created_at, updated_at) \
         VALUES ($1, $2, $3, $4, 'loose', $5, $6, NOW(), NOW())",
        &[
            &id,
            &definition_key,
            &name,
            &description,
            &authority_user_id,
            &source_cbl_source_list_id,
        ],
    )
    .await
    .unwrap();
}

pub fn definition_ids(body: &Value) -> Vec<i32> {
    body["definitions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|definition| definition["id"].as_i64().unwrap() as i32)
        .collect()
}

pub fn definition_by_id(body: &Value, id: i32) -> &Value {
    body["definitions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|definition| definition["id"].as_i64() == Some(i64::from(id)))
        .unwrap_or_else(|| panic!("definition {id} missing from {body}"))
}
