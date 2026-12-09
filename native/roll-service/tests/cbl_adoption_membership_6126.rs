#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Regression for #6315 (Part of #6126): CBL adoption commit must rebuild
//! normalized reading_plan_issues membership from nodes_json.
//!
//! Before the fix, do_cbl_adoption_commit updated the plan's nodes_json and
//! inserted/linked custom_cbl_entries, but never called
//! reading_plan_sync::rebuild_plan_issues_from_nodes_json. This left the
//! plan with populated nodes_json and list entries but empty reading_plan_issues,
//! causing nodes/list/membership inconsistency.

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

async fn send(state: &Arc<AppState>, request: Request<Body>) -> (StatusCode, Value, Vec<String>) {
    let response = router(state.clone()).oneshot(request).await.unwrap();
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
    let (status, registered, cookies) = send(
        state,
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
    .await;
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
    let (status, value, _) = send(state, request).await;
    (status, value)
}

async fn user_id_for(state: &Arc<AppState>, username: &str) -> i32 {
    let conn = db::checkout(state).await.expect("user lookup connection");
    let row = conn
        .query_one("SELECT id FROM users WHERE username = $1", &[&username])
        .await
        .expect("registered user row");
    row.get(0)
}

/// #3677: CBL adoption commit writes canonical Reading List membership
/// only; it must not create a continuity Plan, write plan nodes_json, or
/// populate reading_plan_issues. List entries carry source provenance and
/// the reader projection is served from custom_cbl_entries.
#[tokio::test]
async fn cbl_adoption_commit_writes_canonical_list_only() {
    let (state, _db) = database().await;
    let (token, csrf) = register_and_login(&state, "cp-6126-membership").await;
    let user_id = user_id_for(&state, "cp-6126-membership").await;

    let conn = db::checkout(&state).await.expect("seed db");

    // Create a CBL source list with two entries (one with ComicVine identity,
    // one without) to exercise both existing and materialized issue paths.
    conn.batch_execute(
        r#"
        INSERT INTO cbl_sources (id, repository, revision_sha, synced_at, created_at, updated_at)
        VALUES (612601, '/mnt/bigdata/CBL-ReadingLists', 'rev-6126', NOW(), NOW(), NOW());

        INSERT INTO cbl_source_lists
          (id, source_id, source_path, name, declared_issue_count, content_hash,
           revision_sha, active, created_at, updated_at)
        VALUES
          (612601, 612601, 'DC/Test/Test.cbl', 'Test CBL List', 2, 'h-6126', 'rev-6126', TRUE, NOW(), NOW());

        INSERT INTO external_identities
          (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
        VALUES
          (612601, 'comicvine', 'issue', '4000-6126-1', '{}'::json, NOW(), NOW()),
          (612602, 'comicvine', 'series', '4050-6126', '{}'::json, NOW(), NOW()),
          (612603, 'comicvine', 'issue', '4000-6126-2', '{}'::json, NOW(), NOW());

        INSERT INTO cbl_source_entries
          (id, list_id, "position", series_name, issue_number, volume_year,
           publication_year, external_issue_identity_id, external_series_identity_id, created_at)
        VALUES
          (612601, 612601, 0, 'Test Series', '1', 2020, 2020, 612601, 612602, NOW()),
          (612602, 612601, 1, 'New Series', '1', 2024, 2024, 612603, NULL, NOW());
        "#,
    )
    .await
    .expect("seed CBL source list");

    // Pre-create an owned thread+issue for the first entry (confirmed identity).
    conn.batch_execute(&format!(
        r#"
        INSERT INTO threads (id, user_id, title, issues_remaining, queue_position, status, total_issues, reading_progress, created_at)
        VALUES (612610, {user_id}, 'Test Series', 1, 1, 'active', 1, 'not_started', NOW());
        INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
        VALUES (612611, 612610, '1', 'unread', NOW(), 1);
        INSERT INTO thread_external_series_mappings (thread_id, external_identity_id, status, evidence_source, created_at, updated_at)
        VALUES (612610, 612602, 'confirmed', 'test', NOW(), NOW());
        INSERT INTO issue_external_identity_mappings (issue_id, external_identity_id, status, evidence_source, evidence_json, created_at, updated_at)
        VALUES (612611, 612601, 'confirmed', 'test', '{{}}'::json, NOW(), NOW());
        "#
    ))
    .await
    .expect("seed owned issue for confirmed identity");
    drop(conn);

    // Commit the adoption with both entries included.
    let (status, body) = authed_json(
        &state,
        "POST",
        "/api/v2/reading-lists/612601/adoption-commits",
        &token,
        &csrf,
        Some(json!({
            "entry_decisions": {},
            "series_decisions": [],
            "series_overrides": [],
            "content_hash": "h-6126",
            "revision_sha": "rev-6126"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{status} {body}");
    // The echoed identity is the canonical Reading List, not a legacy Plan.
    let list_id = body["id"].as_i64().expect("list id") as i32;
    assert_eq!(body["custom_cbl_list_id"], json!(list_id), "{body}");
    assert_eq!(body["created_positions"], json!([1]), "{body}");
    assert_eq!(body["reused_positions"], json!([0]), "{body}");
    assert!(
        body["unresolved_positions"].as_array().unwrap().is_empty(),
        "{body}"
    );

    // No continuity Plan is created by adoption (#3677).
    let conn = db::checkout(&state).await.expect("verify db");
    let plan_count: i64 = conn
        .query_one(
            "SELECT count(*) FROM continuity_plans WHERE user_id = $1",
            &[&user_id],
        )
        .await
        .expect("plan count query")
        .get(0);
    assert_eq!(
        plan_count, 0,
        "adoption must not create a continuity plan: {plan_count}"
    );

    // Verify custom_cbl_entries has both issues on the canonical list.
    let entries: Vec<(i32, i32)> = conn
        .query(
            "SELECT e.issue_id, e.position FROM custom_cbl_entries e
             WHERE e.list_id = $1
             ORDER BY e.position, e.id",
            &[&list_id],
        )
        .await
        .expect("list entries query")
        .into_iter()
        .map(|row| (row.get(0), row.get(1)))
        .collect();
    assert_eq!(
        entries.len(),
        2,
        "canonical reading list must have 2 entries: {entries:?}"
    );

    // reading_plan_issues must NOT be populated by adoption (#3677).
    let plan_issues_count: i64 = conn
        .query_one(
            "SELECT count(*) FROM reading_plan_issues",
            &[],
        )
        .await
        .expect("reading_plan_issues count query")
        .get(0);
    assert_eq!(
        plan_issues_count, 0,
        "reading_plan_issues must not be written by CBL adoption: {plan_issues_count}"
    );
}

/// #3677: Targeted CBL adoption commit writes canonical Reading List
/// membership only; it must not rewrite the targeted Plan's nodes_json or
/// populate reading_plan_issues.
#[tokio::test]
async fn targeted_cbl_adoption_commit_writes_canonical_list_only() {
    let (state, _db) = database().await;
    let (token, csrf) = register_and_login(&state, "cp-6126-targeted-membership").await;
    let user_id = user_id_for(&state, "cp-6126-targeted-membership").await;

    let conn = db::checkout(&state).await.expect("seed db");

    // Create a pre-existing plan with some nodes but no reading_plan_issues
    // (simulating a legacy state).
    conn.batch_execute(&format!(
        r#"
        INSERT INTO threads (id, user_id, title, issues_remaining, queue_position, status, total_issues, reading_progress, created_at)
        VALUES (612620, {user_id}, 'Existing Series', 1, 1, 'active', 1, 'not_started', NOW());
        INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
        VALUES (612621, 612620, '1', 'unread', NOW(), 1);
        INSERT INTO continuity_plans
          (id, user_id, name, ordering_mode, lanes_json, nodes_json, created_at, updated_at)
        VALUES
          (612620, {user_id}, 'Pre-existing Plan', 'informational',
           '[{{"id":"default","name":"Default","order":0}}]'::jsonb,
           '[{{"id":"existing-issue","node_type":"issue","ref_id":612621,"lane_id":"default","position":0,"label":"Existing Series #1"}}]'::jsonb,
           NOW(), NOW());
        INSERT INTO reading_plan_sources (plan_id, raw_source_path, recorded_at)
        VALUES (612620, 'other-source', NOW());
        "#
    ))
    .await
    .expect("seed pre-existing plan");
    drop(conn);

    // Create a CBL source list to adopt into the existing plan.
    let conn = db::checkout(&state).await.expect("seed db");
    conn.batch_execute(
        r#"
        INSERT INTO cbl_sources (id, repository, revision_sha, synced_at, created_at, updated_at)
        VALUES (612602, '/mnt/bigdata/CBL-ReadingLists', 'rev-6126b', NOW(), NOW(), NOW());

        INSERT INTO cbl_source_lists
          (id, source_id, source_path, name, declared_issue_count, content_hash,
           revision_sha, active, created_at, updated_at)
        VALUES
          (612602, 612602, 'DC/Test2/Test2.cbl', 'Test CBL List 2', 1, 'h-6126b', 'rev-6126b', TRUE, NOW(), NOW());

        INSERT INTO external_identities
          (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
        VALUES
          (612604, 'comicvine', 'issue', '4000-6126-3', '{}'::json, NOW(), NOW());

        INSERT INTO cbl_source_entries
          (id, list_id, "position", series_name, issue_number, volume_year,
           publication_year, external_issue_identity_id, created_at)
        VALUES
          (612603, 612602, 0, 'Brand New Series', '1', 2024, 2024, 612604, NOW());
        "#,
    )
    .await
    .expect("seed CBL source list 2");
    drop(conn);

    // Targeted adoption commit into the existing plan.
    let (status, body) = authed_json(
        &state,
        "POST",
        "/api/v2/reading-lists/612602/reading-plans/612620/adoption-commits",
        &token,
        &csrf,
        Some(json!({
            "entry_decisions": {},
            "series_decisions": [],
            "series_overrides": [],
            "content_hash": "h-6126b",
            "revision_sha": "rev-6126b"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{status} {body}");
    // The echoed identity is the canonical Reading List, not the plan id.
    let list_id = body["id"].as_i64().expect("list id") as i32;
    assert_ne!(list_id, 612620, "targeted commit returns list id, not plan id");
    assert_eq!(body["created_positions"], json!([0]), "{body}");

    // The pre-existing plan's nodes_json is unchanged: adoption does not
    // rewrite legacy Plan documents (#3677).
    let conn = db::checkout(&state).await.expect("verify db");
    let nodes_text: String = conn
        .query_one(
            "SELECT nodes_json::text FROM continuity_plans WHERE id = 612620",
            &[],
        )
        .await
        .expect("plan row")
        .get(0);
    let nodes: Value = serde_json::from_str(&nodes_text).expect("valid nodes_json");
    let issue_nodes: Vec<&Value> = nodes
        .as_array()
        .unwrap()
        .iter()
        .filter(|n| n["node_type"] == "issue")
        .collect();
    assert_eq!(
        issue_nodes.len(),
        1,
        "plan nodes_json keeps only the pre-existing issue node: {nodes}"
    );

    // custom_cbl_entries carries the adopted issue on the canonical list.
    let entries: Vec<(i32, i32)> = conn
        .query(
            "SELECT e.issue_id, e.position FROM custom_cbl_entries e
             WHERE e.list_id = $1
             ORDER BY e.position, e.id",
            &[&list_id],
        )
        .await
        .expect("list entries query")
        .into_iter()
        .map(|row| (row.get(0), row.get(1)))
        .collect();
    assert_eq!(
        entries.len(),
        1,
        "canonical reading list must have 1 entry: {entries:?}"
    );

    // reading_plan_issues must NOT be populated by targeted adoption (#3677).
    let plan_issues_count: i64 = conn
        .query_one(
            "SELECT count(*) FROM reading_plan_issues WHERE plan_id = 612620",
            &[],
        )
        .await
        .expect("reading_plan_issues count query")
        .get(0);
    assert_eq!(
        plan_issues_count, 0,
        "targeted adoption must not write reading_plan_issues: {plan_issues_count}"
    );
}
