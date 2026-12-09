#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Regression for #6424: adopting a second CBL source must not disturb the
//! canonical Reading List the first source is linked to. The legacy Plan that
//! used to hold a single superseding authority no longer participates in
//! adoption at all (#3677): each source keeps its own source-linked list.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{db, router, test_support, AppState};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::Arc;
use tower::ServiceExt;

static NEXT_IP: AtomicU16 = AtomicU16::new(10);

async fn database() -> (Arc<AppState>, tokio::sync::MutexGuard<'static, ()>) {
    let state = test_support::test_state(4)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let guard = test_support::reset_for_test(&state).await;
    (state, guard)
}

async fn send(state: &Arc<AppState>, request: Request<Body>) -> (StatusCode, Value) {
    let response = router(state.clone()).oneshot(request).await.unwrap();
    let status = response.status();
    let body = to_bytes(response.into_body(), 65536).await.unwrap();
    let body = serde_json::from_slice(&body).unwrap_or(Value::Null);
    (status, body)
}

fn cookie_value(cookies: &[String], name: &str) -> Option<String> {
    cookies.iter().find_map(|cookie| {
        cookie
            .strip_prefix(&format!("{name}="))
            .and_then(|rest| rest.split(';').next())
            .map(str::to_owned)
    })
}

async fn register_and_login(state: &Arc<AppState>, username: &str) -> (String, String) {
    let ip = NEXT_IP.fetch_add(1, Ordering::Relaxed);
    let (status, registered, cookies) = {
        let response = router(state.clone())
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v2/auth/register")
                    .header(header::CONTENT_TYPE, "application/json")
                    .header("x-forwarded-for", format!("198.51.100.{ip}"))
                    .body(Body::from(
                        json!({
                            "username": username,
                            "email": format!("{username}@example.com"),
                            "password": "correct-horse-battery"
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        let status = response.status();
        let cookies = response
            .headers()
            .get_all(header::SET_COOKIE)
            .iter()
            .filter_map(|value| value.to_str().ok().map(str::to_owned))
            .collect::<Vec<_>>();
        let body = to_bytes(response.into_body(), 65536).await.unwrap();
        let body = serde_json::from_slice(&body).unwrap_or(Value::Null);
        (status, body, cookies)
    };
    assert_eq!(status, StatusCode::OK, "{registered}");
    let csrf = cookie_value(&cookies, "csrf_token").expect("csrf cookie");
    let token = registered["access_token"]
        .as_str()
        .expect("access token")
        .to_string();
    (token, csrf)
}

async fn authed_json(
    state: &Arc<AppState>,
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
        .header(header::COOKIE, format!("csrf_token={csrf}"));
    if body.is_some() {
        builder = builder.header(header::CONTENT_TYPE, "application/json");
    }
    let request = builder
        .body(body.map_or_else(Body::empty, |value| Body::from(value.to_string())))
        .unwrap();
    send(state, request).await
}

async fn user_id_for(state: &Arc<AppState>, username: &str) -> i32 {
    let conn = db::checkout(state).await.expect("user lookup connection");
    let row = conn
        .query_one("SELECT id FROM users WHERE username = $1", &[&username])
        .await
        .expect("registered user row");
    row.get(0)
}

#[tokio::test]
async fn adoption_commit_keeps_each_source_on_its_own_canonical_list_issue_6424() {
    let (state, _db) = database().await;
    let (token, csrf) = register_and_login(&state, "cp-6424-authority").await;
    let user_id = user_id_for(&state, "cp-6424-authority").await;
    let conn = db::checkout(&state).await.expect("seed db");
    conn.batch_execute(&format!(
        r#"
        INSERT INTO cbl_sources (id, repository, revision_sha, synced_at, created_at, updated_at)
        VALUES (642401, '/mnt/bigdata/CBL-ReadingLists', 'rev-6424', NOW(), NOW(), NOW());
        INSERT INTO cbl_source_lists (id, source_id, source_path, name, declared_issue_count, content_hash, revision_sha, active, created_at, updated_at) VALUES
          (642401, 642401, 'DC/A/ListA.cbl', 'List A', 1, 'h-a', 'rev-6424', TRUE, NOW(), NOW()),
          (642402, 642401, 'DC/B/ListB.cbl', 'List B', 1, 'h-b', 'rev-6424', TRUE, NOW(), NOW());
        INSERT INTO external_identities (id, provider, entity_type, external_id, metadata_json, created_at, updated_at) VALUES
          (642401, 'comicvine', 'issue', '4000-6424-a', '{{}}'::json, NOW(), NOW()),
          (642402, 'comicvine', 'series', '4050-6424-a', '{{}}'::json, NOW(), NOW()),
          (642403, 'comicvine', 'issue', '4000-6424-b', '{{}}'::json, NOW(), NOW()),
          (642404, 'comicvine', 'series', '4050-6424-b', '{{}}'::json, NOW(), NOW());
        INSERT INTO cbl_source_entries (id, list_id, "position", series_name, issue_number, volume_year, publication_year, external_issue_identity_id, external_series_identity_id, created_at) VALUES
          (642401, 642401, 0, 'Series A', '1', 2020, 2020, 642401, 642402, NOW()),
          (642402, 642402, 0, 'Series B', '1', 2021, 2021, 642403, 642404, NOW());
        INSERT INTO threads (id, user_id, title, issues_remaining, queue_position, status, total_issues, reading_progress, created_at) VALUES
          (642410, {user_id}, 'Series A', 1, 1, 'active', 1, 'not_started', NOW()),
          (642420, {user_id}, 'Series B', 1, 2, 'active', 1, 'not_started', NOW());
        INSERT INTO issues (id, thread_id, issue_number, status, created_at, position) VALUES
          (642411, 642410, '1', 'unread', NOW(), 1),
          (642421, 642420, '1', 'unread', NOW(), 1);
        INSERT INTO thread_external_series_mappings (thread_id, external_identity_id, status, evidence_source, created_at, updated_at) VALUES
          (642410, 642402, 'confirmed', 'test', NOW(), NOW()),
          (642420, 642404, 'confirmed', 'test', NOW(), NOW());
        INSERT INTO issue_external_identity_mappings (issue_id, external_identity_id, status, evidence_source, evidence_json, created_at, updated_at) VALUES
          (642411, 642401, 'confirmed', 'test', '{{}}'::json, NOW(), NOW()),
          (642421, 642403, 'confirmed', 'test', '{{}}'::json, NOW(), NOW());
        INSERT INTO continuity_plans
          (id, user_id, name, ordering_mode, lanes_json, nodes_json, created_at, updated_at)
        VALUES
          (642420, {user_id}, 'Reader plan', 'informational', '[]'::jsonb, '[]'::jsonb, NOW(), NOW());
        "#
    ))
    .await
    .expect("seed");

    let body_a = json!({"entry_decisions": {}, "series_decisions": [], "series_overrides": [{"cbl_position": 0, "decision": "include"}], "content_hash": "h-a", "revision_sha": "rev-6424"});
    let (s, first_a) = authed_json(
        &state,
        "POST",
        "/api/v2/reading-lists/642401/adoption-commits",
        &token,
        &csrf,
        Some(body_a),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED, "{s} {first_a}");
    let list_a_id = first_a["id"].as_i64().unwrap() as i32;
    assert_eq!(first_a["custom_cbl_list_id"], json!(list_a_id), "{first_a}");

    let body_b = json!({"entry_decisions": {}, "series_decisions": [], "series_overrides": [{"cbl_position": 0, "decision": "include"}], "content_hash": "h-b", "revision_sha": "rev-6424"});
    let (s, first_b) = authed_json(
        &state,
        "POST",
        "/api/v2/reading-lists/642402/reading-plans/642420/adoption-commits",
        &token,
        &csrf,
        Some(body_b.clone()),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{s} {first_b}");
    let list_b_id = first_b["id"].as_i64().unwrap() as i32;
    assert!(list_b_id > 0 && list_b_id != list_a_id);
    // The old single-authority Plan is gone: no legacy authority is retired,
    // because every source keeps its own source-linked canonical list.
    assert_eq!(
        first_b["retired_source_list_ids"],
        json!([]),
        "adoption no longer supersedes a plan authority: {first_b}"
    );

    // Each source link points at its own canonical list.
    let links: Vec<(i32, i32)> = conn
        .query(
            "SELECT cbl_source_list_id, custom_cbl_list_id FROM custom_cbl_source_links
             WHERE cbl_source_list_id IN (642401, 642402) ORDER BY cbl_source_list_id",
            &[],
        )
        .await
        .unwrap()
        .iter()
        .map(|r| (r.get(0), r.get(1)))
        .collect();
    assert_eq!(
        links,
        vec![(642401, list_a_id), (642402, list_b_id)],
        "each source keeps its own canonical list: {links:?}"
    );
    // No legacy plan source rows are written by adoption anymore.
    let source_rows: i64 = conn
        .query_one("SELECT COUNT(*)::bigint FROM reading_plan_sources", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(source_rows, 0, "adoption writes no legacy plan sources");

    // Source A's canonical list still projects its own adopted issue.
    let (ra, reader_a) = authed_json(
        &state,
        "GET",
        &format!("/api/v2/reading-lists/{list_a_id}/reader"),
        &token,
        &csrf,
        None,
    )
    .await;
    assert_eq!(ra, StatusCode::OK, "{reader_a}");
    assert_eq!(reader_a["list_id"], json!(list_a_id), "{reader_a}");
    assert_eq!(
        reader_a["entries"].as_array().unwrap().len(),
        1,
        "{reader_a}"
    );

    // Source B's canonical list projects its own issue.
    let (rb, reader_b) = authed_json(
        &state,
        "GET",
        &format!("/api/v2/reading-lists/{list_b_id}/reader"),
        &token,
        &csrf,
        None,
    )
    .await;
    assert_eq!(rb, StatusCode::OK, "{reader_b}");
    assert_eq!(reader_b["list_id"], json!(list_b_id), "{reader_b}");
    assert_eq!(
        reader_b["entries"].as_array().unwrap().len(),
        1,
        "{reader_b}"
    );

    let (rs2, retry) = authed_json(
        &state,
        "POST",
        "/api/v2/reading-lists/642402/reading-plans/642420/adoption-commits",
        &token,
        &csrf,
        Some(body_b.clone()),
    )
    .await;
    assert!(
        rs2 == StatusCode::CREATED || rs2 == StatusCode::OK,
        "{rs2} {retry}"
    );
    assert_eq!(
        retry, first_b,
        "retry must replay the same authoritative result: {retry}"
    );
    let link_count: i64 = conn
        .query_one(
            "SELECT COUNT(*)::bigint FROM custom_cbl_source_links
             WHERE cbl_source_list_id IN (642401, 642402)",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(link_count, 2, "retry must not add rows: {retry}");

    let (token2, csrf2) = register_and_login(&state, "cp-6424-other").await;
    let (fs, _) = authed_json(
        &state,
        "POST",
        "/api/v2/reading-lists/642402/reading-plans/642420/adoption-commits",
        &token2,
        &csrf2,
        Some(body_b.clone()),
    )
    .await;
    assert!(
        fs == StatusCode::NOT_FOUND || fs == StatusCode::UNPROCESSABLE_ENTITY,
        "{fs} must not reach another reader's plan"
    );
}