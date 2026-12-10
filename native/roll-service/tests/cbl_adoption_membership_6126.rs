#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Regression for #6509 (Part of #3677): CBL adoption commit must write only
//! canonical Reading List membership with provenance and leave legacy Plan
//! nodes and reading_plan_issues untouched.
//!
//! Per #3677 and the owner directive of 2026-11-27, CBL adoption must no
//! longer write or execute legacy Plans: adoption and released-issue sync
//! write only canonical Reading List membership with source provenance. The
//! legacy `reading_plan_issues` table is no longer maintained.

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

/// #6509: CBL adoption commit writes only canonical Reading List membership
/// with provenance and leaves legacy Plan nodes and reading_plan_issues untouched.
/// The canonical Reading List (custom_cbl_entries) is the sole authority.
#[tokio::test]
async fn cbl_adoption_commit_writes_only_canonical_list_membership_6509() {
    let (state, _db) = database().await;
    let (token, csrf) = register_and_login(&state, "cp-6509-membership").await;
    let user_id = user_id_for(&state, "cp-6509-membership").await;

    let conn = db::checkout(&state).await.expect("seed db");

    // Create a CBL source list with two entries (one with ComicVine identity,
    // one without) to exercise both existing and materialized issue paths.
    conn.batch_execute(
        r#"
        INSERT INTO cbl_sources (id, repository, revision_sha, synced_at, created_at, updated_at)
        VALUES (650901, '/mnt/bigdata/CBL-ReadingLists', 'rev-6509', NOW(), NOW(), NOW());

        INSERT INTO cbl_source_lists
          (id, source_id, source_path, name, declared_issue_count, content_hash,
           revision_sha, active, created_at, updated_at)
        VALUES
          (650901, 650901, 'DC/Test/Test.cbl', 'Test CBL List', 2, 'h-6509', 'rev-6509', TRUE, NOW(), NOW());

        INSERT INTO external_identities
          (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
        VALUES
          (650901, 'comicvine', 'issue', '4000-6509-1', '{}'::json, NOW(), NOW()),
          (650902, 'comicvine', 'series', '4050-6509', '{}'::json, NOW(), NOW()),
          (650903, 'comicvine', 'issue', '4000-6509-2', '{}'::json, NOW(), NOW());

        INSERT INTO cbl_source_entries
          (id, list_id, "position", series_name, issue_number, volume_year,
           publication_year, external_issue_identity_id, external_series_identity_id, created_at)
        VALUES
          (650901, 650901, 0, 'Test Series', '1', 2020, 2020, 650901, 650902, NOW()),
          (650902, 650901, 1, 'New Series', '1', 2024, 2024, 650903, NULL, NOW());
        "#,
    )
    .await
    .expect("seed CBL source list");

    // Pre-create an owned thread+issue for the first entry (confirmed identity).
    conn.batch_execute(&format!(
        r#"
        INSERT INTO threads (id, user_id, title, issues_remaining, queue_position, status, total_issues, reading_progress, created_at)
        VALUES (650910, {user_id}, 'Test Series', 1, 1, 'active', 1, 'not_started', NOW());
        INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
        VALUES (650911, 650910, '1', 'unread', NOW(), 1);
        INSERT INTO thread_external_series_mappings (thread_id, external_identity_id, status, evidence_source, created_at, updated_at)
        VALUES (650910, 650902, 'confirmed', 'test', NOW(), NOW());
        INSERT INTO issue_external_identity_mappings (issue_id, external_identity_id, status, evidence_source, evidence_json, created_at, updated_at)
        VALUES (650911, 650901, 'confirmed', 'test', '{{}}'::json, NOW(), NOW());
        "#
    ))
    .await
    .expect("seed owned issue for confirmed identity");
    drop(conn);

    // Commit the adoption with both entries included.
    let (status, body) = authed_json(
        &state,
        "POST",
        "/api/v2/reading-lists/650901/adoption-commits",
        &token,
        &csrf,
        Some(json!({
            "entry_decisions": {},
            "series_decisions": [],
            "series_overrides": [],
            "content_hash": "h-6509",
            "revision_sha": "rev-6509"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{status} {body}");
    let plan_id = body["id"].as_i64().expect("plan id") as i32;
    assert_eq!(body["created_positions"], json!([1]), "{body}");
    assert_eq!(body["reused_positions"], json!([0]), "{body}");
    assert!(
        body["unresolved_positions"].as_array().unwrap().is_empty(),
        "{body}"
    );

    // #6509: the legacy Plan document must stay untouched — the plan was created
    // with an empty nodes_json and adoption must not append issue nodes to it.
    let conn = db::checkout(&state).await.expect("verify db");
    let nodes_text: String = conn
        .query_one(
            "SELECT nodes_json::text FROM continuity_plans WHERE id = $1",
            &[&plan_id],
        )
        .await
        .expect("plan row")
        .get(0);
    let nodes: Value = serde_json::from_str(&nodes_text).expect("valid nodes_json");
    assert_eq!(
        nodes.as_array().map(Vec::len).unwrap_or(0),
        0,
        "continuity_plans.nodes_json must stay untouched by adoption: {nodes}"
    );

    // Source provenance: the plan is linked to the canonical list via the #4022
    // source link, keyed by the CBL source list identity (not a display name).
    let provenance: i64 = conn
        .query_one(
            "SELECT COUNT(*) FROM reading_plan_sources s
             JOIN custom_cbl_lists l ON l.id = s.custom_cbl_list_id
             WHERE s.plan_id = $1 AND s.cbl_source_list_id = 650901
               AND s.raw_source_path = 'custom-cbl:' || l.id::text",
            &[&plan_id],
        )
        .await
        .expect("source provenance query")
        .get(0);
    assert_eq!(
        provenance, 1,
        "adoption must record the source-linked provenance on the plan"
    );

    // Verify custom_cbl_entries has both issues (canonical list is the authority).
    let entries: Vec<(i32, i32)> = conn
        .query(
            "SELECT e.issue_id, e.position FROM custom_cbl_entries e
             JOIN custom_cbl_lists l ON l.id = e.list_id
             JOIN reading_plan_sources s ON s.custom_cbl_list_id = l.id
             WHERE s.plan_id = $1
             ORDER BY e.position, e.id",
            &[&plan_id],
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

    // reading_plan_issues must NOT be populated (legacy table no longer maintained).
    let plan_issues_count: i64 = conn
        .query_one(
            "SELECT COUNT(*) FROM reading_plan_issues WHERE plan_id = $1",
            &[&plan_id],
        )
        .await
        .expect("reading_plan_issues count query")
        .get(0);
    assert_eq!(
        plan_issues_count, 0,
        "reading_plan_issues must be empty (legacy table no longer maintained)"
    );

    // Also verify the reader projection shows both issues (end-to-end via canonical list).
    let (reader_status, reader_body) = authed_json(
        &state,
        "GET",
        &format!("/api/v2/continuity-plans/{plan_id}/reader"),
        &token,
        &csrf,
        None,
    )
    .await;
    assert_eq!(reader_status, StatusCode::OK, "{reader_body}");
    assert_eq!(reader_body["progress"]["total_issues"], 2, "{reader_body}");
    let lanes = reader_body["lanes"].as_array().unwrap();
    let issue_count: usize = lanes
        .iter()
        .map(|lane| lane["issues"].as_array().map(|a| a.len()).unwrap_or(0))
        .sum();
    assert_eq!(
        issue_count, 2,
        "reader must project both adopted issues: {reader_body}"
    );
}

/// #6509: Targeted CBL adoption commit into an existing plan writes only
/// canonical Reading List membership and leaves reading_plan_issues untouched.
#[tokio::test]
async fn targeted_cbl_adoption_commit_writes_only_canonical_list_6509() {
    let (state, _db) = database().await;
    let (token, csrf) = register_and_login(&state, "cp-6509-targeted-membership").await;
    let user_id = user_id_for(&state, "cp-6509-targeted-membership").await;

    let conn = db::checkout(&state).await.expect("seed db");

    // Create a pre-existing plan with some nodes but no reading_plan_issues
    // (simulating a legacy state).
    conn.batch_execute(&format!(
        r#"
        INSERT INTO threads (id, user_id, title, issues_remaining, queue_position, status, total_issues, reading_progress, created_at)
        VALUES (650920, {user_id}, 'Existing Series', 1, 1, 'active', 1, 'not_started', NOW());
        INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
        VALUES (650921, 650920, '1', 'unread', NOW(), 1);
        INSERT INTO continuity_plans
          (id, user_id, name, ordering_mode, lanes_json, nodes_json, created_at, updated_at)
        VALUES
          (650920, {user_id}, 'Pre-existing Plan', 'informational',
           '[{{"id":"default","name":"Default","order":0}}]'::jsonb,
           '[{{"id":"existing-issue","node_type":"issue","ref_id":650921,"lane_id":"default","position":0,"label":"Existing Series #1"}}]'::jsonb,
           NOW(), NOW());
        INSERT INTO reading_plan_sources (plan_id, raw_source_path, recorded_at)
        VALUES (650920, 'other-source', NOW());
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
        VALUES (650902, '/mnt/bigdata/CBL-ReadingLists', 'rev-6509b', NOW(), NOW(), NOW());

        INSERT INTO cbl_source_lists
          (id, source_id, source_path, name, declared_issue_count, content_hash,
           revision_sha, active, created_at, updated_at)
        VALUES
          (650902, 650902, 'DC/Test2/Test2.cbl', 'Test CBL List 2', 1, 'h-6509b', 'rev-6509b', TRUE, NOW(), NOW());

        INSERT INTO external_identities
          (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
        VALUES
          (650904, 'comicvine', 'issue', '4000-6509-3', '{}'::json, NOW(), NOW());

        INSERT INTO cbl_source_entries
          (id, list_id, "position", series_name, issue_number, volume_year,
           publication_year, external_issue_identity_id, created_at)
        VALUES
          (650903, 650902, 0, 'Brand New Series', '1', 2024, 2024, 650904, NOW());
        "#,
    )
    .await
    .expect("seed CBL source list 2");
    drop(conn);

    // Targeted adoption commit into the existing plan.
    let (status, body) = authed_json(
        &state,
        "POST",
        "/api/v2/reading-lists/650902/reading-plans/650920/adoption-commits",
        &token,
        &csrf,
        Some(json!({
            "entry_decisions": {},
            "series_decisions": [],
            "series_overrides": [],
            "content_hash": "h-6509b",
            "revision_sha": "rev-6509b"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{status} {body}");
    assert_eq!(body["id"], 650920, "targeted commit must update same plan");
    assert_eq!(body["created_positions"], json!([0]), "{body}");

    // Verify reading_plan_issues is still empty (legacy table no longer maintained).
    let conn = db::checkout(&state).await.expect("verify db");
    let plan_issues_count: i64 = conn
        .query_one(
            "SELECT COUNT(*) FROM reading_plan_issues WHERE plan_id = $1",
            &[&650920],
        )
        .await
        .expect("reading_plan_issues count query")
        .get(0);
    assert_eq!(
        plan_issues_count, 0,
        "reading_plan_issues must be empty (legacy table no longer maintained)"
    );

    // #6509: the pre-existing Plan document must stay untouched — targeted
    // adoption writes only canonical Reading List membership.
    let nodes_text: String = conn
        .query_one(
            "SELECT nodes_json::text FROM continuity_plans WHERE id = $1",
            &[&650920],
        )
        .await
        .expect("plan row")
        .get(0);
    let nodes: Value = serde_json::from_str(&nodes_text).expect("valid nodes_json");
    assert_eq!(
        nodes.as_array().map(Vec::len).unwrap_or(0),
        1,
        "continuity_plans.nodes_json must keep only the pre-existing node: {nodes}"
    );
    assert_eq!(
        nodes[0]["id"], "existing-issue",
        "pre-existing node must survive: {nodes}"
    );

    // Verify canonical Reading List has the new adopted issue.
    // The pre-existing plan didn't have a canonical list, so the targeted adoption
    // creates one and links it. Query custom_cbl_entries via the new source link.
    let canonical_list_id: i32 = conn
        .query_one(
            "SELECT custom_cbl_list_id FROM reading_plan_sources
             WHERE plan_id = $1 AND cbl_source_list_id = 650902
             ORDER BY id DESC LIMIT 1",
            &[&650920],
        )
        .await
        .expect("canonical list id lookup")
        .get(0);
    assert!(
        canonical_list_id > 0,
        "canonical reading list must be created"
    );

    let list_entries: Vec<i32> = conn
        .query(
            "SELECT issue_id FROM custom_cbl_entries WHERE list_id = $1 ORDER BY position, id",
            &[&canonical_list_id],
        )
        .await
        .expect("list entries query")
        .into_iter()
        .map(|row| row.get(0))
        .collect();
    // The new adopted issue should be in the canonical list.
    assert!(
        !list_entries.is_empty(),
        "canonical reading list must have entries"
    );
    // The newly adopted issue for "Brand New Series #1" should be present.
    // It should have created a new thread with title like "CBL: Brand New Series".
    let new_issue_id: i32 = conn
        .query_one(
            "SELECT i.id FROM issues i JOIN threads t ON t.id = i.thread_id WHERE t.title ILIKE '%Brand New Series%' AND i.issue_number = '1'",
            &[],
        )
        .await
        .expect("new issue lookup")
        .get(0);
    assert!(
        list_entries.contains(&new_issue_id),
        "new adopted issue must be in canonical list: entries={list_entries:?}, new_issue={new_issue_id}"
    );
}
