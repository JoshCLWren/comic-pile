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

/// #6315: CBL adoption commit must populate reading_plan_issues membership
/// for the adopted plan after updating nodes_json and custom_cbl_entries.
/// The membership rebuild runs inside the same transaction as the nodes_json
/// update and list entry writes, so a failed commit cannot persist
/// nodes/entries without matching membership.
#[tokio::test]
async fn cbl_adoption_commit_rebuilds_reading_plan_issues_membership_6126() {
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
    let plan_id = body["id"].as_i64().expect("plan id") as i32;
    assert_eq!(body["created_positions"], json!([1]), "{body}");
    assert_eq!(body["reused_positions"], json!([0]), "{body}");
    assert!(
        body["unresolved_positions"].as_array().unwrap().is_empty(),
        "{body}"
    );

    // Verify the plan's nodes_json has both issue nodes.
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
    let issue_nodes: Vec<&Value> = nodes
        .as_array()
        .unwrap()
        .iter()
        .filter(|n| n["node_type"] == "issue")
        .collect();
    assert_eq!(
        issue_nodes.len(),
        2,
        "plan nodes_json must have 2 issue nodes: {nodes}"
    );

    // Verify custom_cbl_entries has both issues.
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

    // CRITICAL ASSERTION: reading_plan_issues must be populated with the same
    // two issues. This is the membership rebuild that #6315 adds.
    let plan_issues: Vec<(i32, i32, String)> = conn
        .query(
            "SELECT plan_id, issue_id, occurrence_id FROM reading_plan_issues WHERE plan_id = $1 ORDER BY display_position, occurrence_id",
            &[&plan_id],
        )
        .await
        .expect("reading_plan_issues query")
        .into_iter()
        .map(|row| (row.get(0), row.get(1), row.get(2)))
        .collect();
    assert_eq!(
        plan_issues.len(),
        2,
        "reading_plan_issues must be populated with 2 rows after adoption commit: {plan_issues:?}"
    );
    // Verify the issue_ids match the adopted issues (order may differ but set must match).
    let plan_issue_ids: std::collections::HashSet<i32> =
        plan_issues.iter().map(|(_, id, _)| *id).collect();
    let entry_issue_ids: std::collections::HashSet<i32> =
        entries.iter().map(|(id, _)| *id).collect();
    assert_eq!(
        plan_issue_ids, entry_issue_ids,
        "reading_plan_issues issue_ids must match custom_cbl_entries issue_ids: plan={plan_issue_ids:?} entries={entry_issue_ids:?}"
    );

    // Also verify the reader projection shows both issues (end-to-end).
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

/// #6315: Targeted CBL adoption commit into an existing plan must also
/// rebuild reading_plan_issues membership.
#[tokio::test]
async fn targeted_cbl_adoption_commit_rebuilds_reading_plan_issues_membership_6126() {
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
    assert_eq!(body["id"], 612620, "targeted commit must update same plan");
    assert_eq!(body["created_positions"], json!([0]), "{body}");

    // Verify reading_plan_issues now has both the original and the new issue.
    let conn = db::checkout(&state).await.expect("verify db");
    let plan_issues: Vec<(i32, i32, String)> = conn
        .query(
            "SELECT plan_id, issue_id, occurrence_id FROM reading_plan_issues WHERE plan_id = $1 ORDER BY display_position, occurrence_id",
            &[&612620],
        )
        .await
        .expect("reading_plan_issues query")
        .into_iter()
        .map(|row| (row.get(0), row.get(1), row.get(2)))
        .collect();
    assert_eq!(
        plan_issues.len(),
        2,
        "targeted adoption must rebuild reading_plan_issues with both issues: {plan_issues:?}"
    );
    let plan_issue_ids: std::collections::HashSet<i32> =
        plan_issues.iter().map(|(_, id, _)| *id).collect();
    assert!(
        plan_issue_ids.contains(&612621),
        "original issue must remain in membership"
    );
    assert!(
        plan_issue_ids.contains(&plan_issues[1].1),
        "new adopted issue must be in membership"
    );
}

/// #6424: adopting source B into a Plan already linked to source A must retire
/// A's authoritative `reading_plan_sources` row as history (both FKs cleared,
/// raw source path retained) inside the locked transaction, leaving exactly one
/// authority so the reader resolves B instead of returning an ambiguous 409.
/// An exact retry must replay the stored receipt without changing any rows.
#[tokio::test]
async fn cbl_adoption_supersedes_previous_authoritative_reading_list_6424() {
    let (state, _db) = database().await;
    let (token, csrf) = register_and_login(&state, "cp-6424-supersede").await;
    let user_id = user_id_for(&state, "cp-6424-supersede").await;
    let conn = db::checkout(&state).await.expect("seed db");

    conn.batch_execute(&format!(
        r#"
        INSERT INTO cbl_sources (id, repository, revision_sha, synced_at, created_at, updated_at)
        VALUES (642401, '/mnt/bigdata/CBL-ReadingLists', 'rev-a', NOW(), NOW(), NOW());

        INSERT INTO cbl_source_lists
          (id, source_id, source_path, name, declared_issue_count, content_hash,
           revision_sha, active, created_at, updated_at)
        VALUES
          (642401, 642401, 'DC/Test/ListA.cbl', 'List A', 1, 'hash-a', 'rev-a', TRUE, NOW(), NOW()),
          (642402, 642401, 'DC/Test/ListB.cbl', 'List B', 1, 'hash-b', 'rev-b', TRUE, NOW(), NOW());

        INSERT INTO external_identities
          (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
        VALUES
          (642401, 'comicvine', 'issue', '4000-6424-a', '{{}}'::json, NOW(), NOW()),
          (642402, 'comicvine', 'series', '4050-6424-a', '{{}}'::json, NOW(), NOW()),
          (642403, 'comicvine', 'issue', '4000-6424-b', '{{}}'::json, NOW(), NOW()),
          (642404, 'comicvine', 'series', '4050-6424-b', '{{}}'::json, NOW(), NOW());

        INSERT INTO cbl_source_entries
          (id, list_id, "position", series_name, issue_number, volume_year,
           publication_year, external_issue_identity_id, external_series_identity_id, created_at)
        VALUES
          (642401, 642401, 0, 'Alpha Series', '1', 2020, 2020, 642401, 642402, NOW()),
          (642402, 642402, 0, 'Beta Series', '1', 2021, 2021, 642403, 642404, NOW());

        INSERT INTO threads
          (id, user_id, title, issues_remaining, queue_position, status, total_issues,
           reading_progress, created_at)
        VALUES
          (642410, {user_id}, 'Alpha Series', 1, 1, 'active', 1, 'not_started', NOW()),
          (642420, {user_id}, 'Beta Series', 1, 2, 'active', 1, 'not_started', NOW());
        INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
        VALUES
          (642411, 642410, '1', 'unread', NOW(), 1),
          (642421, 642420, '1', 'unread', NOW(), 1);
        INSERT INTO thread_external_series_mappings
          (thread_id, external_identity_id, status, evidence_source, created_at, updated_at)
        VALUES
          (642410, 642402, 'confirmed', 'test', NOW(), NOW()),
          (642420, 642404, 'confirmed', 'test', NOW(), NOW());
        INSERT INTO issue_external_identity_mappings
          (issue_id, external_identity_id, status, evidence_source, evidence_json,
           created_at, updated_at)
        VALUES
          (642411, 642401, 'confirmed', 'test', '{{}}'::json, NOW(), NOW()),
          (642421, 642403, 'confirmed', 'test', '{{}}'::json, NOW(), NOW());
        "#
    ))
    .await
    .expect("seed two CBL lists");
    drop(conn);

    // Adopt list A first; this creates the Plan and its first authority.
    let (status_a, body_a) = authed_json(
        &state,
        "POST",
        "/api/v2/reading-lists/642401/adoption-commits",
        &token,
        &csrf,
        Some(json!({
            "content_hash": "hash-a",
            "revision_sha": "rev-a",
            "entry_decisions": {},
            "series_decisions": [],
            "series_overrides": []
        })),
    )
    .await;
    assert_eq!(status_a, StatusCode::CREATED, "{body_a}");
    let plan_id = body_a["id"].as_i64().expect("plan id") as i32;
    let list_a_canonical = body_a["custom_cbl_list_id"]
        .as_i64()
        .expect("list A canonical") as i32;
    assert!(list_a_canonical > 0);

    // Adopt list B into the same Plan: this supersedes A.
    let (status_b, body_b) = authed_json(
        &state,
        "POST",
        &format!("/api/v2/reading-lists/642402/reading-plans/{plan_id}/adoption-commits"),
        &token,
        &csrf,
        Some(json!({
            "content_hash": "hash-b",
            "revision_sha": "rev-b",
            "entry_decisions": {},
            "series_decisions": [],
            "series_overrides": []
        })),
    )
    .await;
    assert_eq!(status_b, StatusCode::OK, "{body_b}");
    let list_b_canonical = body_b["custom_cbl_list_id"]
        .as_i64()
        .expect("list B canonical") as i32;
    assert!(list_b_canonical > 0);
    assert_ne!(list_a_canonical, list_b_canonical);
    assert_eq!(
        body_b["retired_custom_cbl_list_ids"],
        json!([list_a_canonical]),
        "commit response must report the superseded list ID"
    );

    // Exactly one authoritative row remains (B). A's row is retained as
    // history with its raw path and no live list FK.
    let conn = db::checkout(&state).await.expect("verify db");
    let rows = conn
        .query(
            "SELECT raw_source_path, custom_cbl_list_id, cbl_source_list_id
             FROM reading_plan_sources WHERE plan_id = $1 ORDER BY raw_source_path",
            &[&plan_id],
        )
        .await
        .expect("query reading_plan_sources");
    let mut authoritative = Vec::new();
    let mut saw_a_history = false;
    for row in &rows {
        let raw: String = row.get(0);
        let cid: Option<i32> = row.get(1);
        let source_list_id: Option<i32> = row.get(2);
        if let Some(id) = cid {
            authoritative.push((raw.clone(), id));
        }
        if raw == format!("custom-cbl:{list_a_canonical}") {
            saw_a_history = true;
            assert_eq!(cid, None, "A's list FK must be cleared");
            assert_eq!(source_list_id, None, "A's source FK must be cleared");
        }
    }
    assert!(saw_a_history, "A's row and raw path must remain as history");
    assert_eq!(
        authoritative,
        vec![(format!("custom-cbl:{list_b_canonical}"), list_b_canonical)],
        "plan must resolve exactly one authority"
    );

    // Reader returns 200 from B's order instead of the ambiguous 409.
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
    assert_eq!(
        reader_body["reading_list_id"].as_i64(),
        Some(list_b_canonical as i64)
    );
    let issue_ids: Vec<i64> = reader_body["lanes"][0]["issues"]
        .as_array()
        .expect("lanes[0].issues")
        .iter()
        .filter_map(|issue| issue["issue_id"].as_i64())
        .collect();
    assert_eq!(
        issue_ids,
        vec![642421],
        "reader must use B's order after the superseding adoption"
    );

    // An exact retry replays the stored receipt and changes no rows.
    let (status_retry, body_retry) = authed_json(
        &state,
        "POST",
        &format!("/api/v2/reading-lists/642402/reading-plans/{plan_id}/adoption-commits"),
        &token,
        &csrf,
        Some(json!({
            "content_hash": "hash-b",
            "revision_sha": "rev-b",
            "entry_decisions": {},
            "series_decisions": [],
            "series_overrides": []
        })),
    )
    .await;
    assert_eq!(status_retry, StatusCode::OK, "{body_retry}");
    assert_eq!(
        body_retry["custom_cbl_list_id"].as_i64(),
        Some(list_b_canonical as i64)
    );
    assert_eq!(
        body_retry["list_version"].as_i64(),
        body_b["list_version"].as_i64()
    );
    assert_eq!(
        body_retry["retired_custom_cbl_list_ids"],
        body_b["retired_custom_cbl_list_ids"],
        "retry must return the stored receipt"
    );

    let rows_after = conn
        .query(
            "SELECT raw_source_path, custom_cbl_list_id, cbl_source_list_id
             FROM reading_plan_sources
             WHERE plan_id = $1 ORDER BY raw_source_path, custom_cbl_list_id NULLS FIRST",
            &[&plan_id],
        )
        .await
        .expect("query reading_plan_sources after retry");
    let snapshot = |rows: &[tokio_postgres::Row]| -> Vec<(String, Option<i32>, Option<i32>)> {
        rows.iter()
            .map(|row| (row.get(0), row.get(1), row.get(2)))
            .collect()
    };
    assert_eq!(
        snapshot(&rows_after),
        snapshot(&rows),
        "retry must not create or retire more rows"
    );
}
