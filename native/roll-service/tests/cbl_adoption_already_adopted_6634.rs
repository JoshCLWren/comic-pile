#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Regression for #6634: adopting a CBL source the reader already owns must be
//! an error. The old path silently reused the reader's existing plan and
//! re-pointed its authority at a new list that then could not be deleted.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{db, router, test_support, AppState};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::Arc;
use tower::ServiceExt;

static NEXT_IP: AtomicU16 = AtomicU16::new(30);

async fn database() -> (Arc<AppState>, tokio::sync::MutexGuard<'static, ()>) {
    let state = test_support::test_state_with_register_budget(4)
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

async fn adoption_fingerprints(conn: &tokio_postgres::Client, user_id: i32) -> (i64, i64, i64) {
    let lists: i64 = conn
        .query_one(
            "SELECT COUNT(*)::bigint FROM custom_cbl_lists WHERE user_id = $1",
            &[&user_id],
        )
        .await
        .unwrap()
        .get(0);
    let plans: i64 = conn
        .query_one(
            "SELECT COUNT(*)::bigint FROM continuity_plans WHERE user_id = $1",
            &[&user_id],
        )
        .await
        .unwrap()
        .get(0);
    let links: i64 = conn
        .query_one(
            "SELECT COUNT(*)::bigint FROM custom_cbl_source_links WHERE user_id = $1",
            &[&user_id],
        )
        .await
        .unwrap()
        .get(0);
    (lists, plans, links)
}

async fn seed_6634_source(conn: &tokio_postgres::Client, user_id: i32) {
    conn.batch_execute(&format!(
        r#"
        INSERT INTO cbl_sources (id, repository, revision_sha, synced_at, created_at, updated_at)
        VALUES (663401, '/mnt/bigdata/CBL-ReadingLists', 'rev-6634', NOW(), NOW(), NOW());
        INSERT INTO cbl_source_lists (id, source_id, source_path, name, declared_issue_count, content_hash, revision_sha, active, created_at, updated_at) VALUES
          (663401, 663401, 'Marvel/Ultimate6634.cbl', 'Ultimate Universe', 1, 'h-6634', 'rev-6634', TRUE, NOW(), NOW());
        INSERT INTO external_identities (id, provider, entity_type, external_id, metadata_json, created_at, updated_at) VALUES
          (663401, 'comicvine', 'issue', '4000-6634', '{{}}'::json, NOW(), NOW()),
          (663402, 'comicvine', 'series', '4050-6634', '{{}}'::json, NOW(), NOW());
        INSERT INTO cbl_source_entries (id, list_id, "position", series_name, issue_number, volume_year, publication_year, external_issue_identity_id, external_series_identity_id, created_at) VALUES
          (663401, 663401, 0, 'Ultimate Spider-Man', '1', 2024, 2024, 663401, 663402, NOW());
        INSERT INTO threads (id, user_id, title, issues_remaining, queue_position, status, total_issues, reading_progress, created_at) VALUES
          (663410, {user_id}, 'Ultimate Spider-Man', 1, 1, 'active', 1, 'not_started', NOW());
        INSERT INTO issues (id, thread_id, issue_number, status, created_at, position) VALUES
          (663411, 663410, '1', 'unread', NOW(), 1);
        INSERT INTO thread_external_series_mappings (thread_id, external_identity_id, status, evidence_source, created_at, updated_at) VALUES
          (663410, 663402, 'confirmed', 'test', NOW(), NOW());
        INSERT INTO issue_external_identity_mappings (issue_id, external_identity_id, status, evidence_source, evidence_json, created_at, updated_at) VALUES
          (663411, 663401, 'confirmed', 'test', '{{}}'::json, NOW(), NOW());
        INSERT INTO continuity_plans
          (id, user_id, name, ordering_mode, nodes_json, lanes_json, created_at, updated_at)
        VALUES
          (663420, {user_id}, 'Legacy sentinel', 'informational',
           '[{{"id":"sentinel","node_type":"issue","ref_id":663411}}]'::json,
           '[]'::json, NOW(), NOW());
        INSERT INTO reading_plan_issues
          (plan_id, occurrence_id, issue_id, lane_id, display_position, label)
        VALUES (663420, 'sentinel-occurrence', 663411, 'default', 0, 'Legacy sentinel');
        INSERT INTO reading_plan_sources (plan_id, raw_source_path, recorded_at)
        VALUES (663420, 'custom-cbl:663499', NOW());
        "#
    ))
    .await
    .expect("seed");
}

/// Full content of the three legacy Plan tables, ordered so any insert,
/// update, reassignment or delete shows up as a changed snapshot.
async fn legacy_snapshot(conn: &tokio_postgres::Client) -> (String, String, String) {
    let plans: String = conn
        .query_one(
            "SELECT COALESCE(jsonb_agg(to_jsonb(t) ORDER BY t.id), '[]'::jsonb)::text
             FROM continuity_plans t",
            &[],
        )
        .await
        .expect("continuity_plans snapshot")
        .get(0);
    let issues: String = conn
        .query_one(
            "SELECT COALESCE(jsonb_agg(to_jsonb(t) ORDER BY t.plan_id, t.occurrence_id), '[]'::jsonb)::text
             FROM reading_plan_issues t",
            &[],
        )
        .await
        .expect("reading_plan_issues snapshot")
        .get(0);
    let sources: String = conn
        .query_one(
            "SELECT COALESCE(jsonb_agg(to_jsonb(t) ORDER BY t.id), '[]'::jsonb)::text
             FROM reading_plan_sources t",
            &[],
        )
        .await
        .expect("reading_plan_sources snapshot")
        .get(0);
    (plans, issues, sources)
}

#[tokio::test]
async fn second_adoption_of_the_same_source_conflicts_and_changes_nothing_6634() {
    let (state, _db) = database().await;
    let (token, csrf) = register_and_login(&state, "cp-6634-already-owner").await;
    let user_id = user_id_for(&state, "cp-6634-already-owner").await;
    let conn = db::checkout(&state).await.expect("seed db");
    seed_6634_source(&conn, user_id).await;
    let legacy_seeded = legacy_snapshot(&conn).await;

    let first_body = json!({
        "entry_decisions": {},
        "series_decisions": [],
        "series_overrides": [{"cbl_position": 0, "decision": "include"}],
        "content_hash": "h-6634",
        "revision_sha": "rev-6634",
        "idempotency_key": "first-add",
    });
    let (status, first) = authed_json(
        &state,
        "POST",
        "/api/v2/reading-lists/663401/adoption-commits",
        &token,
        &csrf,
        Some(first_body.clone()),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{status} {first}");
    let list_id = first["custom_cbl_list_id"].as_i64().unwrap() as i32;
    assert_eq!(
        legacy_snapshot(&conn).await,
        legacy_seeded,
        "the first Add must not touch legacy Plan storage"
    );
    let before = adoption_fingerprints(&conn, user_id).await;

    // A distinct idempotency key makes this a second add rather than an exact
    // retry (which would legitimately replay the first receipt).
    let mut second_add = first_body.clone();
    second_add["idempotency_key"] = json!("second-add");
    let (status, error) = authed_json(
        &state,
        "POST",
        "/api/v2/reading-lists/663401/adoption-commits",
        &token,
        &csrf,
        Some(second_add),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{status} {error}");
    assert_eq!(error["detail"]["code"], "already_adopted", "{error}");
    assert_eq!(
        error["detail"]["message"],
        "You already have this source in a Reading List. Open that list to update it.",
        "{error}"
    );

    // No new list, Plan, or source link; the canonical link is unchanged.
    assert_eq!(adoption_fingerprints(&conn, user_id).await, before);
    assert_eq!(
        legacy_snapshot(&conn).await,
        legacy_seeded,
        "a rejected duplicate Add must not touch legacy Plan storage"
    );
    let linked_list_id: i32 = conn
        .query_one(
            "SELECT custom_cbl_list_id FROM custom_cbl_source_links
             WHERE user_id = $1 AND cbl_source_list_id = 663401",
            &[&user_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(linked_list_id, list_id);

    // A versioned update of the list the reader already has still works: the
    // guard only refuses a fresh add that would silently reuse the old list.
    let mut update = first_body;
    update["idempotency_key"] = json!("update");
    update["list_version"] = json!(1);
    let (status, updated) = authed_json(
        &state,
        "POST",
        "/api/v2/reading-lists/663401/adoption-commits",
        &token,
        &csrf,
        Some(update),
    )
    .await;
    assert!(
        status == StatusCode::CREATED || status == StatusCode::OK,
        "{status} {updated}"
    );
    assert_eq!(updated["custom_cbl_list_id"], list_id, "{updated}");
    assert_eq!(updated["list_version"], 2, "{updated}");
    assert_eq!(
        legacy_snapshot(&conn).await,
        legacy_seeded,
        "an explicit canonical update must not touch legacy Plan storage"
    );

    // The guard is owner-scoped: another reader has not adopted this source and
    // can still add it.
    let (other_token, other_csrf) = register_and_login(&state, "cp-6634-other-reader").await;
    let other_body = json!({
        "entry_decisions": {},
        "series_decisions": [],
        "series_overrides": [{"cbl_position": 0, "decision": "include"}],
        "content_hash": "h-6634",
        "revision_sha": "rev-6634",
        "idempotency_key": "other-reader",
    });
    let (status, other) = authed_json(
        &state,
        "POST",
        "/api/v2/reading-lists/663401/adoption-commits",
        &other_token,
        &other_csrf,
        Some(other_body),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{status} {other}");
    assert_ne!(
        other["custom_cbl_list_id"].as_i64().unwrap() as i32,
        list_id
    );
    assert_eq!(
        legacy_snapshot(&conn).await,
        legacy_seeded,
        "another reader's adoption must not touch this reader's legacy Plan storage"
    );
}

/// Two plain Adds for the same reader + source race through the reader lock:
/// exactly one creates the list, the other is the #6634 conflict, and no
/// legacy Plan row appears on either path.
#[tokio::test]
async fn concurrent_plain_adds_of_the_same_source_allow_exactly_one_writer_6634() {
    let (state, _db) = database().await;
    let (token, csrf) = register_and_login(&state, "cp-6634-concurrent").await;
    let user_id = user_id_for(&state, "cp-6634-concurrent").await;
    let conn = db::checkout(&state).await.expect("seed db");
    seed_6634_source(&conn, user_id).await;
    let legacy_before = legacy_snapshot(&conn).await;
    drop(conn);

    let body = |key: &str| {
        json!({
            "entry_decisions": {},
            "series_decisions": [],
            "series_overrides": [{"cbl_position": 0, "decision": "include"}],
            "content_hash": "h-6634",
            "revision_sha": "rev-6634",
            "idempotency_key": key,
        })
    };
    let url = "/api/v2/reading-lists/663401/adoption-commits";
    let first = authed_json(&state, "POST", url, &token, &csrf, Some(body("race-a")));
    let second = authed_json(&state, "POST", url, &token, &csrf, Some(body("race-b")));
    let (first, second) = tokio::join!(first, second);
    let statuses = [first.0, second.0];
    assert_eq!(
        statuses
            .iter()
            .filter(|status| **status == StatusCode::CREATED)
            .count(),
        1,
        "exactly one concurrent Add may create the list: {first:?} {second:?}"
    );
    assert_eq!(
        statuses
            .iter()
            .filter(|status| **status == StatusCode::CONFLICT)
            .count(),
        1,
        "the other concurrent Add must be refused: {first:?} {second:?}"
    );

    let conn = db::checkout(&state).await.expect("verify db");
    assert_eq!(
        adoption_fingerprints(&conn, user_id).await,
        (1, 1, 1),
        "one canonical list and source link; only the seeded sentinel Plan"
    );
    assert_eq!(
        legacy_snapshot(&conn).await,
        legacy_before,
        "concurrent Adds must not touch legacy Plan storage"
    );
}
