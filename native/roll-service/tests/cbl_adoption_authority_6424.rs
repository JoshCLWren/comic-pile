#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Regression for #6424: adopting a CBL source into a Plan that already has an
//! authoritative Reading List must retire the previous authority (FK cleared,
//! raw source path retained) so exactly one authority remains.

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
async fn adoption_commit_supersedes_previous_authority_issue_6424() {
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
    let plan_id = first_a["id"].as_i64().unwrap() as i32;
    let list_a_id = first_a["custom_cbl_list_id"].as_i64().unwrap() as i32;

    let body_b = json!({"entry_decisions": {}, "series_decisions": [], "series_overrides": [{"cbl_position": 0, "decision": "include"}], "content_hash": "h-b", "revision_sha": "rev-6424"});
    let (s, first_b) = authed_json(
        &state,
        "POST",
        &format!("/api/v2/reading-lists/642402/reading-plans/{plan_id}/adoption-commits"),
        &token,
        &csrf,
        Some(body_b.clone()),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{s} {first_b}");
    let list_b_id = first_b["custom_cbl_list_id"].as_i64().unwrap() as i32;
    assert!(list_b_id > 0 && list_b_id != list_a_id);
    let retired: Vec<i32> = first_b["retired_source_list_ids"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_i64().unwrap() as i32)
        .collect();
    assert_eq!(
        retired,
        vec![list_a_id],
        "retired IDs must name previous authority: {first_b}"
    );

    let sources: Vec<(Option<i32>, String)> = conn.query("SELECT custom_cbl_list_id, raw_source_path FROM reading_plan_sources WHERE plan_id = $1 ORDER BY id", &[&plan_id]).await.unwrap().iter().map(|r| (r.get(0), r.get(1))).collect();
    let non_null: Vec<&i32> = sources.iter().filter_map(|(id, _)| id.as_ref()).collect();
    assert_eq!(
        non_null,
        vec![&list_b_id],
        "exactly one authority remains: {sources:?}"
    );
    assert!(
        sources
            .iter()
            .any(|(_, p)| p == &format!("custom-cbl:{list_a_id}")),
        "list A raw path remains as history: {sources:?}"
    );

    let (rs, reader) = authed_json(
        &state,
        "GET",
        &format!("/api/v2/continuity-plans/{plan_id}/reader"),
        &token,
        &csrf,
        None,
    )
    .await;
    assert_eq!(rs, StatusCode::OK, "{reader}");
    assert_eq!(
        reader["reading_list_id"], list_b_id,
        "reader must resolve to list B: {reader}"
    );

    let (rs2, retry) = authed_json(
        &state,
        "POST",
        &format!("/api/v2/reading-lists/642402/reading-plans/{plan_id}/adoption-commits"),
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
        retry["retired_source_list_ids"],
        json!([list_a_id]),
        "retry replays same retired IDs: {retry}"
    );
    let source_count: i64 = conn
        .query_one(
            "SELECT COUNT(*)::bigint FROM reading_plan_sources WHERE plan_id = $1",
            &[&plan_id],
        )
        .await
        .unwrap()
        .get(0);
    let non_null_after: i64 = conn.query_one("SELECT COUNT(*)::bigint FROM reading_plan_sources WHERE plan_id = $1 AND custom_cbl_list_id IS NOT NULL", &[&plan_id]).await.unwrap().get(0);
    assert_eq!(
        (source_count, non_null_after),
        (2, 1),
        "retry must not add/retire rows: {retry}"
    );

    let (token2, csrf2) = register_and_login(&state, "cp-6424-other").await;
    let (fs, _) = authed_json(
        &state,
        "POST",
        &format!("/api/v2/reading-lists/642402/reading-plans/{plan_id}/adoption-commits"),
        &token2,
        &csrf2,
        Some(body_b),
    )
    .await;
    assert!(
        fs == StatusCode::NOT_FOUND || fs == StatusCode::UNPROCESSABLE_ENTITY,
        "{fs} must not reach another reader's plan"
    );
}

/// #6625: an untargeted adoption ("Add this reading order") that lands on an
/// existing Plan must not silently re-point that Plan's authority at the newly
/// created Reading List. The original authority survives, the throwaway list
/// stays deletable, and a targeted adoption remains the deliberate way to move
/// the authority.
#[tokio::test]
async fn untargeted_adoption_preserves_existing_authority_issue_6625() {
    let (state, _db) = database().await;
    let (token, csrf) = register_and_login(&state, "cp-6625-authority").await;
    let user_id = user_id_for(&state, "cp-6625-authority").await;
    let conn = db::checkout(&state).await.expect("seed db");
    conn.batch_execute(&format!(
        r#"
        INSERT INTO cbl_sources (id, repository, revision_sha, synced_at, created_at, updated_at)
        VALUES (662501, '/mnt/bigdata/CBL-ReadingLists', 'rev-6625', NOW(), NOW(), NOW());
        INSERT INTO cbl_source_lists (id, source_id, source_path, name, declared_issue_count, content_hash, revision_sha, active, created_at, updated_at) VALUES
          (662501, 662501, 'Marvel/Ultimate/NewUltimate.cbl', 'New Ultimate Universe', 1, 'h-6625', 'rev-6625', TRUE, NOW(), NOW());
        INSERT INTO external_identities (id, provider, entity_type, external_id, metadata_json, created_at, updated_at) VALUES
          (662501, 'comicvine', 'issue', '4000-6625-a', '{{}}'::json, NOW(), NOW()),
          (662502, 'comicvine', 'series', '4050-6625-a', '{{}}'::json, NOW(), NOW());
        INSERT INTO cbl_source_entries (id, list_id, "position", series_name, issue_number, volume_year, publication_year, external_issue_identity_id, external_series_identity_id, created_at) VALUES
          (662501, 662501, 0, 'Ultimate Universe', '1', 2024, 2024, 662501, 662502, NOW());
        INSERT INTO threads (id, user_id, title, issues_remaining, queue_position, status, total_issues, reading_progress, created_at) VALUES
          (662510, {user_id}, 'Ultimate Universe', 1, 1, 'active', 1, 'not_started', NOW());
        INSERT INTO issues (id, thread_id, issue_number, status, created_at, position) VALUES
          (662511, 662510, '1', 'unread', NOW(), 1);
        INSERT INTO thread_external_series_mappings (thread_id, external_identity_id, status, evidence_source, created_at, updated_at) VALUES
          (662510, 662502, 'confirmed', 'test', NOW(), NOW());
        INSERT INTO issue_external_identity_mappings (issue_id, external_identity_id, status, evidence_source, evidence_json, created_at, updated_at) VALUES
          (662511, 662501, 'confirmed', 'test', '{{}}'::json, NOW(), NOW());
        "#
    ))
    .await
    .expect("seed");
    let list_a_id: i32 = conn
        .query_one(
            "INSERT INTO custom_cbl_lists (user_id, name, description, mode, created_at, updated_at)
             VALUES ($1, 'Ultimate Universe (original)', NULL, 'loose', NOW(), NOW()) RETURNING id",
            &[&user_id],
        )
        .await
        .unwrap()
        .get(0);
    conn.batch_execute(&format!(
        r#"
        INSERT INTO continuity_plans (id, user_id, name, ordering_mode, lanes_json, nodes_json, created_at, updated_at)
        VALUES (662530, {user_id}, 'Ultimate Universe', 'informational',
                '[{{"id":"default","name":"Default","order":0}}]'::jsonb,
                '[{{"id":"existing-662511","node_type":"issue","ref_id":662511,"lane_id":"default","position":0,"source_cbl_placements":[{{"source_path":"Marvel/Ultimate/NewUltimate.cbl","position":0}}]}}]'::jsonb,
                NOW(), NOW());
        INSERT INTO reading_plan_sources (plan_id, raw_source_path, custom_cbl_list_id, recorded_at)
        VALUES (662530, 'custom-cbl:{list_a_id}', {list_a_id}, NOW());
        "#
    ))
    .await
    .expect("seed plan");
    drop(conn);

    let body = json!({"entry_decisions": {}, "series_decisions": [], "series_overrides": [{"cbl_position": 0, "decision": "include"}], "content_hash": "h-6625", "revision_sha": "rev-6625"});
    let (status, adopted) = authed_json(
        &state,
        "POST",
        "/api/v2/reading-lists/662501/adoption-commits",
        &token,
        &csrf,
        Some(body.clone()),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{status} {adopted}");
    assert_eq!(
        adopted["id"], 662530,
        "the existing Plan is reused: {adopted}"
    );
    assert_eq!(
        adopted["retired_source_list_ids"],
        json!([]),
        "an untargeted adoption must not retire the existing authority: {adopted}"
    );
    let new_list_id = adopted["custom_cbl_list_id"].as_i64().unwrap() as i32;
    assert_ne!(new_list_id, list_a_id);

    let conn = db::checkout(&state).await.expect("verify db");
    let authorities: Vec<i32> = conn
        .query(
            "SELECT custom_cbl_list_id FROM reading_plan_sources
             WHERE plan_id = 662530 AND custom_cbl_list_id IS NOT NULL",
            &[],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| row.get(0))
        .collect();
    assert_eq!(
        authorities,
        vec![list_a_id],
        "the original authority must survive the untargeted adoption"
    );
    drop(conn);

    // The throwaway list is not authoritative, so deleting it is not blocked.
    let (delete_status, deleted) = authed_json(
        &state,
        "DELETE",
        &format!("/api/v2/reading-lists/{new_list_id}"),
        &token,
        &csrf,
        None,
    )
    .await;
    assert_eq!(
        delete_status,
        StatusCode::NO_CONTENT,
        "delete must not be blocked by an authority it never held: {deleted}"
    );

    // A targeted adoption is the explicit way to move the authority.
    let (targeted_status, targeted) = authed_json(
        &state,
        "POST",
        "/api/v2/reading-lists/662501/reading-plans/662530/adoption-commits",
        &token,
        &csrf,
        Some(body),
    )
    .await;
    assert_eq!(targeted_status, StatusCode::OK, "{targeted}");
    assert_eq!(
        targeted["retired_source_list_ids"],
        json!([list_a_id]),
        "a targeted adoption still supersedes the previous authority: {targeted}"
    );
    let replaced_list_id = targeted["custom_cbl_list_id"].as_i64().unwrap() as i32;

    // After the deliberate relink the old list is deletable again, while the
    // new authority still blocks its own delete until another relink.
    let (old_delete, old_body) = authed_json(
        &state,
        "DELETE",
        &format!("/api/v2/reading-lists/{list_a_id}"),
        &token,
        &csrf,
        None,
    )
    .await;
    assert_eq!(
        old_delete,
        StatusCode::NO_CONTENT,
        "retired authority must be deletable: {old_body}"
    );
    let (new_delete, new_body) = authed_json(
        &state,
        "DELETE",
        &format!("/api/v2/reading-lists/{replaced_list_id}"),
        &token,
        &csrf,
        None,
    )
    .await;
    assert_eq!(
        new_delete,
        StatusCode::CONFLICT,
        "the current authority still blocks deletion: {new_body}"
    );
    assert!(
        new_body.to_string().contains("Relink that plan"),
        "the block names the relink instruction: {new_body}"
    );
}
