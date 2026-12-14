#![allow(clippy::unwrap_used, clippy::expect_used)]
//! DB-backed HTTP regressions for exact/adaptation/incomplete classification
//! of Reading List CBL candidates (#6942).
//!
//! Distinct-ID coverage alone is not exactness: these fixtures prove ordered
//! occurrence equality, adaptation counts, repeats/reordering, unresolved
//! identity evidence, canonical definition sequences, and source-link lineage.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{config::Config, router, test_support, AppState};
use serde_json::{json, Value};
use std::{collections::HashMap, sync::Arc};
use tower::ServiceExt;

const MIRROR_REPOSITORY: &str = "/mnt/bigdata/CBL-ReadingLists";

struct Fixture {
    state: Arc<AppState>,
    token: String,
    user_id: i32,
    _guard: tokio::sync::MutexGuard<'static, ()>,
}

async fn setup() -> Fixture {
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
    let key = jsonwebtoken::EncodingKey::from_secret(test_support::TEST_JWT_SECRET.as_bytes());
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

async fn send(state: &Arc<AppState>, request: Request<Body>) -> (StatusCode, Value) {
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

fn candidate(body: &Value, list_id: i64) -> &Value {
    body["candidates"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["list_id"].as_i64() == Some(list_id))
        .unwrap_or_else(|| panic!("candidate {list_id} missing: {body}"))
}

fn ids(prefix: &str, count: usize) -> Vec<String> {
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

async fn seed_owned_list(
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

async fn seed_source_list(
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

#[tokio::test]
async fn ultimate_universe_130_identical_ordered_ids_is_exact_without_source_link() {
    let fixture = setup().await;
    let mut identity_ids = HashMap::new();
    let mut next_identity = 1000;
    let sequence = ids("4100", 130);
    seed_owned_list(
        &fixture.state,
        fixture.user_id,
        100,
        "Ultimate Universe",
        &sequence,
        &mut identity_ids,
        &mut next_identity,
    )
    .await;
    seed_source_list(
        &fixture.state,
        500,
        "Ultimate Universe Source",
        "rev-ultimate",
        &sequence,
        &mut identity_ids,
        &mut next_identity,
    )
    .await;

    let conn = fixture.state.pool.get().await.unwrap();
    let before: i64 = conn
        .query_one("SELECT count(*) FROM custom_cbl_entries", &[])
        .await
        .unwrap()
        .get(0);
    drop(conn);

    let (status, body) = get(
        &fixture.state,
        &fixture.token,
        "/api/v2/reading-lists/100/cblCandidates",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["input_entry_count"], 130);
    assert_eq!(body["input_confirmed_total"], 130);
    let exact = candidate(&body, 500);
    assert_eq!(exact["classification"], "exact", "{exact}");
    assert_eq!(exact["occurrence_status"], "exact", "{exact}");
    assert_eq!(exact["list_occurrence_count"], 130);
    assert_eq!(exact["source_occurrence_count"], 130);
    assert_eq!(exact["ordered_common_occurrence_count"], 130);
    assert_eq!(exact["list_only_occurrence_count"], 0);
    assert_eq!(exact["source_only_occurrence_count"], 0);
    assert_eq!(exact["list_unresolved_occurrence_count"], 0);
    assert_eq!(exact["source_link_status"], "unlinked", "{exact}");

    // The candidate read is read-only: no list membership is written.
    let conn = fixture.state.pool.get().await.unwrap();
    let after: i64 = conn
        .query_one("SELECT count(*) FROM custom_cbl_entries", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(before, after);
}

#[tokio::test]
async fn absolute_universe_105_vs_100_is_an_adaptation_not_exact() {
    let fixture = setup().await;
    let mut identity_ids = HashMap::new();
    let mut next_identity = 2000;
    let mut list_sequence = ids("4200", 76);
    list_sequence.extend(ids("4201", 29));
    let mut source_sequence = ids("4200", 76);
    source_sequence.extend(ids("4202", 24));
    assert_eq!(list_sequence.len(), 105);
    assert_eq!(source_sequence.len(), 100);

    seed_owned_list(
        &fixture.state,
        fixture.user_id,
        101,
        "Absolute Universe",
        &list_sequence,
        &mut identity_ids,
        &mut next_identity,
    )
    .await;
    seed_source_list(
        &fixture.state,
        501,
        "Absolute Universe Source",
        "rev-absolute",
        &source_sequence,
        &mut identity_ids,
        &mut next_identity,
    )
    .await;

    let (status, body) = get(
        &fixture.state,
        &fixture.token,
        "/api/v2/reading-lists/101/cblCandidates",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let adaptation = candidate(&body, 501);
    assert_eq!(adaptation["classification"], "adaptation", "{adaptation}");
    assert_ne!(adaptation["classification"], "exact");
    assert_eq!(adaptation["occurrence_status"], "partial", "{adaptation}");
    assert_eq!(adaptation["list_occurrence_count"], 105);
    assert_eq!(adaptation["source_occurrence_count"], 100);
    assert_eq!(adaptation["ordered_common_occurrence_count"], 76);
    assert_eq!(adaptation["list_only_occurrence_count"], 29);
    assert_eq!(adaptation["source_only_occurrence_count"], 24);
    // The shared 76 are in relative order even though the sets differ.
    assert_eq!(adaptation["order_status"], "same_order", "{adaptation}");
}

#[tokio::test]
async fn reordered_repeats_and_unresolved_identities_are_never_exact() {
    let fixture = setup().await;
    let mut identity_ids = HashMap::new();
    let mut next_identity = 3000;

    // Equal counts and the same multiset, but occurrences are reordered.
    seed_owned_list(
        &fixture.state,
        fixture.user_id,
        102,
        "Reordered",
        &["4300-1".into(), "4300-2".into(), "4300-1".into()],
        &mut identity_ids,
        &mut next_identity,
    )
    .await;
    seed_source_list(
        &fixture.state,
        502,
        "Reordered Source",
        "rev-reordered",
        &["4300-1".into(), "4300-1".into(), "4300-2".into()],
        &mut identity_ids,
        &mut next_identity,
    )
    .await;

    let (status, body) = get(
        &fixture.state,
        &fixture.token,
        "/api/v2/reading-lists/102/cblCandidates",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let reordered = candidate(&body, 502);
    assert_eq!(reordered["classification"], "adaptation", "{reordered}");
    assert_eq!(reordered["occurrence_status"], "reordered", "{reordered}");
    assert_eq!(reordered["repeated_list_occurrence_count"], 1);
    assert_eq!(reordered["repeated_source_occurrence_count"], 1);
    assert_ne!(reordered["classification"], "exact");

    // A missing local identity keeps the sequence unresolved.
    seed_owned_list(
        &fixture.state,
        fixture.user_id,
        103,
        "Missing Identity",
        &["4300-1".into()],
        &mut identity_ids,
        &mut next_identity,
    )
    .await;
    let conn = fixture.state.pool.get().await.unwrap();
    conn.batch_execute(
        "INSERT INTO issues (id, thread_id, issue_number, position, status, created_at) \
         VALUES (103999, 900103, '2', 1, 'unread', NOW());\
         INSERT INTO custom_cbl_entries \
         (list_id, issue_id, position, created_at, is_checkpoint, gate, skipped) \
         VALUES (103, 103999, 1, NOW(), false, 'none', false);",
    )
    .await
    .unwrap();
    drop(conn);
    seed_source_list(
        &fixture.state,
        503,
        "Missing Identity Source",
        "rev-missing",
        &["4300-1".into()],
        &mut identity_ids,
        &mut next_identity,
    )
    .await;

    let (status, body) = get(
        &fixture.state,
        &fixture.token,
        "/api/v2/reading-lists/103/cblCandidates",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let incomplete = candidate(&body, 503);
    assert_eq!(incomplete["classification"], "incomplete", "{incomplete}");
    assert_eq!(incomplete["list_unresolved_occurrence_count"], 1);
    assert_ne!(incomplete["classification"], "exact");

    // A conflicting local identity is unresolved, never silently one of them.
    seed_owned_list(
        &fixture.state,
        fixture.user_id,
        104,
        "Conflict Identity",
        &["4300-1".into(), "4300-2".into()],
        &mut identity_ids,
        &mut next_identity,
    )
    .await;
    seed_source_list(
        &fixture.state,
        504,
        "Conflict Identity Source",
        "rev-conflict",
        &["4300-1".into(), "4300-3".into()],
        &mut identity_ids,
        &mut next_identity,
    )
    .await;
    let conflict_identity = identity_ids["4300-3"];
    let conn = fixture.state.pool.get().await.unwrap();
    conn.execute(
        "INSERT INTO issue_external_identity_mappings \
         (issue_id, external_identity_id, status, evidence_source, evidence_json, created_at, updated_at) \
         VALUES (104001, $1, 'confirmed', 'test', '{}'::json, NOW(), NOW())",
        &[&conflict_identity],
    )
    .await
    .unwrap();
    drop(conn);

    let (status, body) = get(
        &fixture.state,
        &fixture.token,
        "/api/v2/reading-lists/104/cblCandidates",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let conflict = candidate(&body, 504);
    assert_eq!(conflict["classification"], "incomplete", "{conflict}");
    assert_eq!(conflict["list_conflict_occurrence_count"], 1);
    assert_ne!(conflict["classification"], "exact");
}

#[tokio::test]
async fn linked_revision_change_is_distinguished_from_unlinked_similarity() {
    let fixture = setup().await;
    let mut identity_ids = HashMap::new();
    let mut next_identity = 4000;
    let sequence = ids("4400", 3);
    seed_owned_list(
        &fixture.state,
        fixture.user_id,
        105,
        "Linked List",
        &sequence,
        &mut identity_ids,
        &mut next_identity,
    )
    .await;
    seed_source_list(
        &fixture.state,
        505,
        "Linked Source",
        "new-revision",
        &sequence,
        &mut identity_ids,
        &mut next_identity,
    )
    .await;
    seed_source_list(
        &fixture.state,
        506,
        "Unlinked Source",
        "new-revision",
        &sequence,
        &mut identity_ids,
        &mut next_identity,
    )
    .await;
    let conn = fixture.state.pool.get().await.unwrap();
    conn.execute(
        "INSERT INTO custom_cbl_source_links \
         (user_id, cbl_source_list_id, custom_cbl_list_id, source_revision_sha, \
          source_content_hash, created_at, updated_at) \
         VALUES ($1, 505, 105, 'old-revision', 'old-hash', NOW(), NOW())",
        &[&fixture.user_id],
    )
    .await
    .unwrap();
    drop(conn);

    let (status, body) = get(
        &fixture.state,
        &fixture.token,
        "/api/v2/reading-lists/105/cblCandidates",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let linked = candidate(&body, 505);
    let unlinked = candidate(&body, 506);
    assert_eq!(linked["classification"], "exact", "{linked}");
    assert_eq!(unlinked["classification"], "exact", "{unlinked}");
    assert_eq!(
        linked["source_link_status"], "linked_revision_changed",
        "{linked}"
    );
    assert_eq!(unlinked["source_link_status"], "unlinked", "{unlinked}");
    assert_ne!(linked["source_link_status"], unlinked["source_link_status"]);
}

#[tokio::test]
async fn canonical_definition_sequence_certifies_exact_without_local_mappings() {
    let fixture = setup().await;
    let mut identity_ids = HashMap::new();
    let mut next_identity = 5000;
    let sequence = ids("4500", 2);
    let issue_ids = seed_owned_list(
        &fixture.state,
        fixture.user_id,
        106,
        "Adopted Definition",
        &sequence,
        &mut identity_ids,
        &mut next_identity,
    )
    .await;
    seed_source_list(
        &fixture.state,
        507,
        "Definition Source",
        "rev-definition",
        &sequence,
        &mut identity_ids,
        &mut next_identity,
    )
    .await;
    let first_identity = identity_ids[&sequence[0]];
    let second_identity = identity_ids[&sequence[1]];
    let conn = fixture.state.pool.get().await.unwrap();
    conn.batch_execute(&format!(
        "INSERT INTO global_cbl_definitions \
         (id, definition_key, name, mode, authority_user_id, created_at, updated_at) \
         VALUES (700, 'definition-6942', 'Canonical Definition', 'loose', {}, NOW(), NOW());\
         INSERT INTO global_cbl_definition_entries \
         (definition_id, position, issue_id, external_issue_identity_id, created_at) \
         VALUES (700, 0, NULL, {first_identity}, NOW()),\
                (700, 1, NULL, {second_identity}, NOW());\
         INSERT INTO global_cbl_definition_adoptions \
         (definition_id, user_id, custom_cbl_list_id, adopted_at) \
         VALUES (700, {}, 106, NOW());\
         DELETE FROM issue_external_identity_mappings WHERE issue_id = ANY(ARRAY[{}]::int[]);",
        fixture.user_id,
        fixture.user_id,
        issue_ids
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(",")
    ))
    .await
    .unwrap();
    drop(conn);

    let (status, body) = get(
        &fixture.state,
        &fixture.token,
        "/api/v2/reading-lists/106/cblCandidates",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    // Local participation has no confirmed mappings, but the canonical
    // definition sequence is complete and ordered.
    assert_eq!(body["input_missing_count"], 2, "{body}");
    let exact = candidate(&body, 507);
    assert_eq!(exact["classification"], "exact", "{exact}");
    assert_eq!(exact["list_occurrence_count"], 2, "{exact}");
    assert_eq!(exact["list_unresolved_occurrence_count"], 0, "{exact}");
}
