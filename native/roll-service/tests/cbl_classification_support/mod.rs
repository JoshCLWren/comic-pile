#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]
//! Shared DB-backed fixture support for Reading List CBL candidate
//! classification regressions (#6942).

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{config::Config, router, test_support, AppState};
use serde_json::{json, Value};
use std::{collections::HashMap, sync::Arc};
use tower::ServiceExt;

const MIRROR_REPOSITORY: &str = "/mnt/bigdata/CBL-ReadingLists";

pub struct Fixture {
    pub state: Arc<AppState>,
    pub token: String,
    pub user_id: i32,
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
    let username = format!("cbl-classify-{suffix}");
    let conn = state.pool.get().await.unwrap();
    let row = conn
        .query_one(
            "INSERT INTO users (username, created_at) VALUES ($1, NOW()) RETURNING id",
            &[&username],
        )
        .await
        .unwrap();
    let user_id: i32 = row.get(0);
    conn.execute(
        "INSERT INTO cbl_sources (id, repository, revision_sha, synced_at, created_at, updated_at) \
         VALUES (1, $1, 'rev-root', NOW(), NOW(), NOW())",
        &[&MIRROR_REPOSITORY],
    )
    .await
    .unwrap();
    drop(conn);

    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let key =
        jsonwebtoken::EncodingKey::from_secret(test_support::TEST_JWT_SECRET.as_bytes()).unwrap();
    let token = jsonwebtoken::encode(
        &jsonwebtoken::Header::new(jsonwebtoken::Algorithm::HS256),
        &json!({"sub": username, "jti": format!("jti-{suffix}"), "type": "access", "exp": now + 3600}),
        &key,
    )
    .unwrap();

    Fixture {
        state,
        token,
        user_id,
        _guard: guard,
    }
}

pub async fn send(state: &Arc<AppState>, request: Request<Body>) -> (StatusCode, Value) {
    let response = router(state.clone()).oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 8 * 1024 * 1024)
        .await
        .unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

pub async fn get(state: &Arc<AppState>, token: &str, uri: &str) -> (StatusCode, Value) {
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

pub fn candidate<'a>(body: &'a Value, list_id: i64) -> &'a Value {
    body["candidates"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["list_id"].as_i64() == Some(list_id))
        .unwrap_or_else(|| panic!("candidate {list_id} missing: {body}"))
}

pub fn ids(prefix: &str, count: usize) -> Vec<String> {
    (0..count)
        .map(|index| format!("{prefix}-{index}"))
        .collect()
}

fn sql_lit(value: &str) -> String {
    value.replace('\'', "''")
}

/// Resolve a sequence to stable external-identity row ids, inserting each new
/// identity once per test database.
fn resolve_identities(
    sequence: &[String],
    identity_ids: &mut HashMap<String, i32>,
    next_identity: &mut i32,
) -> (Vec<i32>, Vec<(String, i32)>) {
    let mut resolved = Vec::new();
    let mut inserted = Vec::new();
    for external in sequence {
        let id = *identity_ids.entry(external.clone()).or_insert_with(|| {
            let id = *next_identity;
            *next_identity += 1;
            inserted.push((external.clone(), id));
            id
        });
        resolved.push(id);
    }
    (resolved, inserted)
}

fn identity_sql(inserted: &[(String, i32)]) -> String {
    inserted
        .iter()
        .map(|(external, id)| {
            format!(
                "INSERT INTO external_identities \
                 (id, provider, entity_type, external_id, metadata_json, created_at, updated_at) \
                 VALUES ({id}, 'comicvine', 'issue', '{}', '{{}}'::json, NOW(), NOW());\n",
                sql_lit(external)
            )
        })
        .collect()
}

pub async fn seed_owned_list(
    state: &Arc<AppState>,
    user_id: i32,
    list_id: i32,
    name: &str,
    sequence: &[String],
    identity_ids: &mut HashMap<String, i32>,
    next_identity: &mut i32,
) -> Vec<i32> {
    let (resolved, inserted) = resolve_identities(sequence, identity_ids, next_identity);
    let thread_id = 900_000 + list_id;
    let mut sql = identity_sql(&inserted);
    sql.push_str(&format!(
        "INSERT INTO threads \
         (id, user_id, title, issues_remaining, queue_position, status, total_issues, reading_progress, created_at) \
         VALUES ({thread_id}, {user_id}, '{}', 1, 1, 'active', {}, 'in_progress', NOW());\n",
        sql_lit(name),
        sequence.len()
    ));
    sql.push_str(&format!(
        "INSERT INTO custom_cbl_lists (id, user_id, name, mode, created_at, updated_at) \
         VALUES ({list_id}, {user_id}, '{}', 'loose', NOW(), NOW());\n",
        sql_lit(name)
    ));
    let mut issue_ids = Vec::new();
    for (index, identity_id) in resolved.iter().enumerate() {
        let issue_id = list_id * 1000 + index as i32;
        issue_ids.push(issue_id);
        sql.push_str(&format!(
            "INSERT INTO issues (id, thread_id, issue_number, position, status, created_at) \
             VALUES ({issue_id}, {thread_id}, '{index}', {index}, 'unread', NOW());\n\
             INSERT INTO issue_external_identity_mappings \
             (issue_id, external_identity_id, status, evidence_source, evidence_json, created_at, updated_at) \
             VALUES ({issue_id}, {identity_id}, 'confirmed', 'test', '{{}}'::json, NOW(), NOW());\n\
             INSERT INTO custom_cbl_entries \
             (list_id, issue_id, position, created_at, is_checkpoint, gate, skipped) \
             VALUES ({list_id}, {issue_id}, {index}, NOW(), false, 'none', false);\n"
        ));
    }
    let conn = state.pool.get().await.unwrap();
    conn.batch_execute(&sql).await.unwrap();
    issue_ids
}

pub async fn seed_source_list(
    state: &Arc<AppState>,
    source_list_id: i32,
    name: &str,
    revision: &str,
    sequence: &[String],
    identity_ids: &mut HashMap<String, i32>,
    next_identity: &mut i32,
) {
    let (resolved, inserted) = resolve_identities(sequence, identity_ids, next_identity);
    let mut sql = identity_sql(&inserted);
    sql.push_str(&format!(
        "INSERT INTO cbl_source_lists \
         (id, source_id, source_path, name, declared_issue_count, content_hash, revision_sha, active, created_at, updated_at) \
         VALUES ({source_list_id}, 1, '/mnt/bigdata/CBL-ReadingLists/Test/{source_list_id}.cbl', '{}', {}, 'hash-{source_list_id}', '{}', TRUE, NOW(), NOW());\n",
        sql_lit(name),
        sequence.len(),
        sql_lit(revision)
    ));
    for (index, identity_id) in resolved.iter().enumerate() {
        sql.push_str(&format!(
            "INSERT INTO cbl_source_entries \
             (list_id, position, series_name, issue_number, external_issue_identity_id, created_at) \
             VALUES ({source_list_id}, {index}, 'Series', '{index}', {identity_id}, NOW());\n"
        ));
    }
    let conn = state.pool.get().await.unwrap();
    conn.batch_execute(&sql).await.unwrap();
}
