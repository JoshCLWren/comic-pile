#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Regression for #6424: adopting a CBL source into a Plan that already has an
//! authoritative Reading List must retire the prior authority as history (both
//! list FKs cleared, raw source path retained) inside the locked transaction.
//! The Plan then resolves exactly one authority and its reader uses the newly
//! adopted list instead of returning the ambiguous 409. An exact retry must
//! replay the stored receipt idempotently.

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

/// #6424: adopting source B into a plan already linked to source A must retire
/// A's authoritative reading_plan_sources row as history (raw path retained,
/// FKs cleared) so the plan has exactly one authority and the reader resolves B.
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
        body_retry["retired_custom_cbl_list_ids"], body_b["retired_custom_cbl_list_ids"],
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

/// #6424 writer concurrency: two sibling superseding commits for the same
/// source and Plan serialize on the existing reader/Plan locks. One commits
/// the retirement, the other replays the stored receipt, and neither leaves a
/// second authoritative row or a partially retired history row.
#[tokio::test]
async fn concurrent_superseding_adoptions_keep_one_authority_6424() {
    let (state, _db) = database().await;
    let (token, csrf) = register_and_login(&state, "cp-6424-concurrent").await;
    let user_id = user_id_for(&state, "cp-6424-concurrent").await;
    let conn = db::checkout(&state).await.expect("seed db");

    conn.batch_execute(&format!(
        r#"
        INSERT INTO cbl_sources (id, repository, revision_sha, synced_at, created_at, updated_at)
        VALUES (642501, '/mnt/bigdata/CBL-ReadingLists', 'rev-ca', NOW(), NOW(), NOW());

        INSERT INTO cbl_source_lists
          (id, source_id, source_path, name, declared_issue_count, content_hash,
           revision_sha, active, created_at, updated_at)
        VALUES
          (642501, 642501, 'DC/Test/ListA2.cbl', 'List A2', 1, 'hash-ca', 'rev-ca', TRUE, NOW(), NOW()),
          (642502, 642501, 'DC/Test/ListB2.cbl', 'List B2', 1, 'hash-cb', 'rev-cb', TRUE, NOW(), NOW());

        INSERT INTO external_identities
          (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
        VALUES
          (642501, 'comicvine', 'issue', '4000-6425-a', '{{}}'::json, NOW(), NOW()),
          (642502, 'comicvine', 'series', '4050-6425-a', '{{}}'::json, NOW(), NOW()),
          (642503, 'comicvine', 'issue', '4000-6425-b', '{{}}'::json, NOW(), NOW()),
          (642504, 'comicvine', 'series', '4050-6425-b', '{{}}'::json, NOW(), NOW());

        INSERT INTO cbl_source_entries
          (id, list_id, "position", series_name, issue_number, volume_year,
           publication_year, external_issue_identity_id, external_series_identity_id, created_at)
        VALUES
          (642501, 642501, 0, 'Alpha2 Series', '1', 2020, 2020, 642501, 642502, NOW()),
          (642502, 642502, 0, 'Beta2 Series', '1', 2021, 2021, 642503, 642504, NOW());

        INSERT INTO threads
          (id, user_id, title, issues_remaining, queue_position, status, total_issues,
           reading_progress, created_at)
        VALUES
          (642510, {user_id}, 'Alpha2 Series', 1, 1, 'active', 1, 'not_started', NOW()),
          (642520, {user_id}, 'Beta2 Series', 1, 2, 'active', 1, 'not_started', NOW());
        INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
        VALUES
          (642511, 642510, '1', 'unread', NOW(), 1),
          (642521, 642520, '1', 'unread', NOW(), 1);
        INSERT INTO thread_external_series_mappings
          (thread_id, external_identity_id, status, evidence_source, created_at, updated_at)
        VALUES
          (642510, 642502, 'confirmed', 'test', NOW(), NOW()),
          (642520, 642504, 'confirmed', 'test', NOW(), NOW());
        INSERT INTO issue_external_identity_mappings
          (issue_id, external_identity_id, status, evidence_source, evidence_json,
           created_at, updated_at)
        VALUES
          (642511, 642501, 'confirmed', 'test', '{{}}'::json, NOW(), NOW()),
          (642521, 642503, 'confirmed', 'test', '{{}}'::json, NOW(), NOW());
        "#
    ))
    .await
    .expect("seed two CBL lists");
    drop(conn);

    let (status_a, body_a) = authed_json(
        &state,
        "POST",
        "/api/v2/reading-lists/642501/adoption-commits",
        &token,
        &csrf,
        Some(json!({
            "content_hash": "hash-ca",
            "revision_sha": "rev-ca",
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

    let uri = format!("/api/v2/reading-lists/642502/reading-plans/{plan_id}/adoption-commits");
    let body = json!({
        "content_hash": "hash-cb",
        "revision_sha": "rev-cb",
        "entry_decisions": {},
        "series_decisions": [],
        "series_overrides": []
    });
    let first = authed_json(&state, "POST", &uri, &token, &csrf, Some(body.clone()));
    let second = authed_json(&state, "POST", &uri, &token, &csrf, Some(body));
    let ((first_status, first_body), (second_status, second_body)) = tokio::join!(first, second);
    assert_eq!(first_status, StatusCode::OK, "{first_body}");
    assert_eq!(second_status, StatusCode::OK, "{second_body}");
    assert_eq!(
        first_body["custom_cbl_list_id"], second_body["custom_cbl_list_id"],
        "sibling writers must converge on the same authority"
    );
    assert_eq!(
        first_body["retired_custom_cbl_list_ids"],
        json!([list_a_canonical]),
        "sibling writers must report exactly one retirement"
    );
    assert_eq!(
        second_body["retired_custom_cbl_list_ids"], first_body["retired_custom_cbl_list_ids"],
        "receipt replay must report the same retired IDs"
    );

    let conn = db::checkout(&state).await.expect("verify db");
    let authoritative: Vec<i32> = conn
        .query(
            "SELECT custom_cbl_list_id FROM reading_plan_sources
             WHERE plan_id = $1 AND custom_cbl_list_id IS NOT NULL",
            &[&plan_id],
        )
        .await
        .expect("query authorities")
        .into_iter()
        .map(|row| row.get(0))
        .collect();
    assert_eq!(
        authoritative,
        vec![first_body["custom_cbl_list_id"].as_i64().unwrap() as i32],
        "concurrent commits must leave exactly one authoritative row"
    );
}
