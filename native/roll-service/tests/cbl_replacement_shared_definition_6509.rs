#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Regression for #6509 Replace-path shared-definition integration:
//! replacement commits link the target list into the shared-definition
//! contract in-transaction; equivalent replacements converge on one
//! definition, divergent replacements never re-point an existing link,
//! and legacy Plan storage stays untouched.

#[path = "reading_list_replacement/support.rs"]
mod support;

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use serde_json::{json, Value};
use support::*;

#[allow(dead_code)]
const _DB_ROUTE_GUARD: &str = "test_support::database_url test_support::reset_for_test";

const B_THREAD: i32 = 650971;
const B_ISSUE_A: i32 = 650972;
const B_ISSUE_B: i32 = 650973;
const B_LIST: i32 = 650974;

async fn legacy_snapshot(state: &support::Fixture) -> (String, String, String) {
    let conn = state.state.pool.get().await.unwrap();
    let mut tables = Vec::new();
    for (table, order) in [
        ("continuity_plans", "t.id"),
        ("reading_plan_issues", "t.plan_id, t.occurrence_id"),
        ("reading_plan_sources", "t.id"),
    ] {
        let sql = format!(
            "SELECT COALESCE(jsonb_agg(to_jsonb(t) ORDER BY {order}), '[]'::jsonb)::text FROM {table} t"
        );
        let text: String = conn
            .query_one(&sql, &[])
            .await
            .expect("legacy snapshot")
            .get(0);
        tables.push(text);
    }
    (tables[0].clone(), tables[1].clone(), tables[2].clone())
}

async fn definition_id_for_list(state: &support::Fixture, list_id: i32) -> Option<i32> {
    let conn = state.state.pool.get().await.unwrap();
    conn.query_opt(
        "SELECT definition_id FROM global_cbl_definition_adoptions WHERE custom_cbl_list_id = $1",
        &[&list_id],
    )
    .await
    .expect("adoption lookup")
    .map(|row| row.get(0))
}

async fn register_second(state: &support::Fixture) -> (String, String) {
    use tower::ServiceExt;
    let request = Request::builder()
        .method("POST")
        .uri("/api/v2/auth/register")
        .header("x-forwarded-for", "198.51.100.77")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(
            json!({
                "username": "cp-6509-replace-b",
                "email": "cp-6509-replace-b@example.com",
                "password": "correct-horse-battery"
            })
            .to_string(),
        ))
        .unwrap();
    let response = comicpile_roll_service::router(state.state.clone())
        .oneshot(request)
        .await
        .unwrap();
    let status = response.status();
    let csrf = response
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .find_map(|value| value.strip_prefix("csrf_token="))
        .and_then(|value| value.split(';').next())
        .expect("csrf cookie")
        .to_string();
    let bytes = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    assert_eq!(status, StatusCode::OK, "{body}");
    (
        body["access_token"].as_str().expect("token").to_string(),
        csrf,
    )
}

async fn authed(
    state: &support::Fixture,
    method: &str,
    uri: &str,
    token: &str,
    csrf: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut builder = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header("x-csrf-token", csrf)
        .header("x-requested-with", "XMLHttpRequest")
        .header("origin", "https://example.com")
        .header("cookie", format!("csrf_token={csrf}"))
        .header("x-forwarded-for", "198.51.100.78");
    if body.is_some() {
        builder = builder.header(header::CONTENT_TYPE, "application/json");
    }
    let request = builder
        .body(body.map_or_else(Body::empty, |value| Body::from(value.to_string())))
        .unwrap();
    support::send(&state.state, request).await
}

#[tokio::test]
async fn replacement_commit_integrates_shared_definition_6509() {
    let fixture = setup().await;
    let conn = fixture.state.pool.get().await.unwrap();
    let user_a: i32 = conn
        .query_one(
            "SELECT user_id FROM custom_cbl_lists WHERE id = $1",
            &[&TARGET_LIST_ID],
        )
        .await
        .expect("owner A")
        .get(0);
    conn.batch_execute(&format!(
        r#"
        INSERT INTO continuity_plans
          (id, user_id, name, ordering_mode, nodes_json, lanes_json, created_at, updated_at)
        VALUES (650960, {user_a}, 'Legacy sentinel', 'informational',
           '[{{"id":"sentinel","node_type":"issue","ref_id":{ISSUE_A}}}]'::json, '[]'::json, NOW(), NOW());
        INSERT INTO reading_plan_issues (plan_id, occurrence_id, issue_id, lane_id, display_position, label)
        VALUES (650960, 'sentinel-occurrence', {ISSUE_A}, 'default', 0, 'Legacy sentinel');
        INSERT INTO reading_plan_sources (plan_id, raw_source_path, recorded_at)
        VALUES (650960, 'custom-cbl:650999', NOW());
        "#
    ))
    .await
    .expect("legacy sentinel");
    drop(conn);
    let legacy_before = legacy_snapshot(&fixture).await;

    // A explicitly replaces TARGET with the two source issues (manual dropped
    // only by explicit confirmation): first integration creates the definition.
    let token = updated_at(&fixture.state, TARGET_LIST_ID).await;
    let (status, result) = post(
        &fixture,
        &format!("/api/v2/reading-lists/{TARGET_LIST_ID}/replacements"),
        json!({
            "source_list_id": SOURCE_LIST_ID,
            "content_hash": HASH,
            "revision_sha": REVISION,
            "expected_updated_at": token,
            "issue_ids": [ISSUE_A, ISSUE_B],
            "confirm_manual_removals": true,
            "idempotency_key": "i3-a-first",
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{status} {result}");
    assert_eq!(
        list_ids(&fixture.state, TARGET_LIST_ID).await,
        vec![ISSUE_A, ISSUE_B]
    );

    let definition_a = definition_id_for_list(&fixture, TARGET_LIST_ID)
        .await
        .expect("TARGET linked after replace");
    let conn = fixture.state.pool.get().await.unwrap();
    let header = conn
        .query_one(
            "SELECT definition_key, authority_custom_cbl_list_id, source_cbl_source_list_id \
             FROM global_cbl_definitions WHERE id = $1",
            &[&definition_a],
        )
        .await
        .expect("definition header");
    let key: String = header.get(0);
    assert!(key.starts_with("source_list:4026100:"), "key={key}");
    assert_eq!(header.get::<_, i32>(1), TARGET_LIST_ID);
    assert_eq!(header.get::<_, Option<i32>>(2), Some(SOURCE_LIST_ID));
    let def_entries: i64 = conn
        .query_one(
            "SELECT count(*) FROM global_cbl_definition_entries WHERE definition_id = $1",
            &[&definition_a],
        )
        .await
        .expect("definition entries")
        .get(0);
    assert_eq!(def_entries, 2);
    drop(conn);
    let (status, body) = get(
        &fixture,
        &format!("/api/v2/reading-lists/{TARGET_LIST_ID}/sharedDefinition"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["definition"]["id"], definition_a, "{body}");
    assert_eq!(
        body["definition"]["my_custom_cbl_list_id"], TARGET_LIST_ID,
        "{body}"
    );

    // Reader B with the equivalent replacement converges on the same definition.
    let (token_b, csrf_b) = register_second(&fixture).await;
    let conn = fixture.state.pool.get().await.unwrap();
    let user_b: i32 = conn
        .query_one(
            "SELECT id FROM users WHERE username = 'cp-6509-replace-b'",
            &[],
        )
        .await
        .expect("owner B")
        .get(0);
    conn.batch_execute(&format!(
        r#"
        INSERT INTO threads (id, user_id, title, issues_remaining, queue_position, status, total_issues, reading_progress, created_at)
        VALUES ({B_THREAD}, {user_b}, 'Alpha Flight', 2, 1, 'active', 2, 'not_started', NOW());
        INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
        VALUES ({B_ISSUE_A}, {B_THREAD}, '1', 'unread', NOW(), 0),
               ({B_ISSUE_B}, {B_THREAD}, '2', 'unread', NOW(), 1);
        INSERT INTO issue_external_identity_mappings (issue_id, external_identity_id, status, evidence_source, evidence_json, created_at, updated_at)
        VALUES ({B_ISSUE_A}, 4026110, 'confirmed', 'test', '{{}}'::json, NOW(), NOW()),
               ({B_ISSUE_B}, 4026111, 'confirmed', 'test', '{{}}'::json, NOW(), NOW());
        INSERT INTO custom_cbl_lists (id, user_id, name, description, mode, created_at, updated_at)
        VALUES ({B_LIST}, {user_b}, 'B target', NULL, 'loose', NOW(), NOW());
        "#
    ))
    .await
    .expect("seed reader B");
    let token_b_updated: String = conn
        .query_one(
            "SELECT updated_at::text FROM custom_cbl_lists WHERE id = $1",
            &[&B_LIST],
        )
        .await
        .expect("B updated_at")
        .get(0);
    drop(conn);
    let (status, result) = authed(
        &fixture,
        "POST",
        &format!("/api/v2/reading-lists/{B_LIST}/replacements"),
        &token_b,
        &csrf_b,
        Some(json!({
            "source_list_id": SOURCE_LIST_ID,
            "content_hash": HASH,
            "revision_sha": REVISION,
            "expected_updated_at": token_b_updated,
            "issue_ids": [B_ISSUE_A, B_ISSUE_B],
            "idempotency_key": "i3-b-first",
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{status} {result}");
    assert_eq!(
        definition_id_for_list(&fixture, B_LIST).await,
        Some(definition_a),
        "equivalent replacement must converge on one definition"
    );
    let (status, _) = authed(
        &fixture,
        "GET",
        &format!("/api/v2/reading-lists/{TARGET_LIST_ID}/sharedDefinition"),
        &token_b,
        &csrf_b,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "foreign readers get 404");

    // Divergence keeps the original link: OTHER_LIST is pre-linked to a dummy
    // definition; replacing it must not re-point the adoption.
    let conn = fixture.state.pool.get().await.unwrap();
    let dummy: i32 = conn
        .query_one(
            "INSERT INTO global_cbl_definitions (definition_key, name, description, mode, authority_user_id, authority_custom_cbl_list_id, source_cbl_source_list_id, source_revision_sha, source_content_hash, created_at, updated_at) \
             VALUES ('test-dummy-6509', 'Dummy', NULL, 'loose', $1, $2, NULL, NULL, NULL, NOW(), NOW()) RETURNING id",
            &[&user_a, &OTHER_LIST_ID],
        )
        .await
        .expect("dummy definition")
        .get(0);
    conn.execute(
        "INSERT INTO global_cbl_definition_adoptions (definition_id, user_id, custom_cbl_list_id, adopted_at) VALUES ($1, $2, $3, NOW())",
        &[&dummy, &user_a, &OTHER_LIST_ID],
    )
    .await
    .expect("dummy adoption");
    drop(conn);
    let token_other = updated_at(&fixture.state, OTHER_LIST_ID).await;
    let (status, result) = post(
        &fixture,
        &format!("/api/v2/reading-lists/{OTHER_LIST_ID}/replacements"),
        json!({
            "source_list_id": SOURCE_LIST_ID,
            "content_hash": HASH,
            "revision_sha": REVISION,
            "expected_updated_at": token_other,
            "issue_ids": [ISSUE_A, ISSUE_B],
            "idempotency_key": "i3-a-other",
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{status} {result}");
    assert_eq!(
        definition_id_for_list(&fixture, OTHER_LIST_ID).await,
        Some(dummy),
        "replacement must never silently re-point an existing link"
    );
    let conn = fixture.state.pool.get().await.unwrap();
    let def_a_entries: i64 = conn
        .query_one(
            "SELECT count(*) FROM global_cbl_definition_entries WHERE definition_id = $1",
            &[&definition_a],
        )
        .await
        .expect("definition A entries after divergence")
        .get(0);
    assert_eq!(
        def_a_entries, 2,
        "divergent replacement never rewrites a definition"
    );
    drop(conn);
    assert_eq!(legacy_snapshot(&fixture).await, legacy_before);
}
