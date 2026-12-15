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
use comicpile_roll_service::{config::Config, db, router, test_support, AppState};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::Arc;
use tower::ServiceExt;

static NEXT_IP: AtomicU16 = AtomicU16::new(10);

fn state(url: &str) -> Arc<AppState> {
    Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.into()),
            "RUST_ROLL_JWT_SECRET" => Some(test_support::TEST_JWT_SECRET.into()),
            "RUST_ROLL_POOL_SIZE" => Some("4".into()),
            // Fixture-only budget (cf. #7068, #7090): register runs a
            // debug-build bcrypt hash inside the request budget, which can
            // exceed the production timeouts under CI parallel load and fail
            // with 503 "Request timed out" before the behavior under test
            // starts. The canonical test_support state cannot carry this
            // conversion (its file is at its size-ratchet cap), so this
            // fixture builds its own budgeted state.
            "RUST_ROLL_POOL_TIMEOUT_MS" => Some("10000".into()),
            "RUST_ROLL_REQUEST_TIMEOUT_MS" => Some("30000".into()),
            _ => None,
        })
        .expect("canonical test config"),
    ))
}

async fn database() -> (Arc<AppState>, tokio::sync::MutexGuard<'static, ()>) {
    let url = test_support::database_url().await;
    let state = state(&url);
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

    // Legacy Plan sentinels: a successful adoption must leave every one of
    // these rows byte-for-byte unchanged (no create, update, reassignment or
    // membership write).
    conn.batch_execute(&format!(
        r#"
        INSERT INTO continuity_plans
          (id, user_id, name, ordering_mode, nodes_json, lanes_json, created_at, updated_at)
        VALUES
          (650920, {user_id}, 'Legacy sentinel', 'informational',
           '[{{"id":"sentinel","node_type":"issue","ref_id":650911}}]'::json,
           '[]'::json, NOW(), NOW());
        INSERT INTO reading_plan_issues
          (plan_id, occurrence_id, issue_id, lane_id, display_position, label)
        VALUES (650920, 'sentinel-occurrence', 650911, 'default', 0, 'Legacy sentinel');
        INSERT INTO reading_plan_sources (plan_id, raw_source_path, recorded_at)
        VALUES (650920, 'custom-cbl:650999', NOW());
        "#
    ))
    .await
    .expect("seed legacy Plan sentinels");
    let before = legacy_snapshot(&conn).await;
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
    let list_id = body["custom_cbl_list_id"]
        .as_i64()
        .expect("canonical list id") as i32;
    assert_eq!(body["created_positions"], json!([1]), "{body}");
    assert_eq!(body["reused_positions"], json!([0]), "{body}");
    assert!(
        body["unresolved_positions"].as_array().unwrap().is_empty(),
        "{body}"
    );
    assert!(body.get("id").is_none(), "no legacy Plan identity: {body}");
    assert!(body.get("nodes").is_none(), "no legacy Plan nodes: {body}");

    // Verify custom_cbl_entries has both issues (canonical list is the authority).
    let conn = db::checkout(&state).await.expect("verify db");
    let entries: Vec<(i32, i32)> = conn
        .query(
            "SELECT issue_id, position FROM custom_cbl_entries
             WHERE list_id = $1
             ORDER BY position, id",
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

    // All three legacy Plan tables are untouched: no new Plan, no node update,
    // no membership row and no source bridge.
    let after = legacy_snapshot(&conn).await;
    assert_eq!(
        after, before,
        "adoption must not create, update or reassign legacy Plan storage"
    );

    // The canonical source link carries provenance and the committed issue set.
    let link = conn
        .query_one(
            "SELECT custom_cbl_list_id, list_version,
                    jsonb_array_length(selections_json->'adopted_issue_ids')
             FROM custom_cbl_source_links
             WHERE user_id = $1 AND cbl_source_list_id = 650901",
            &[&user_id],
        )
        .await
        .expect("canonical source link");
    assert_eq!(link.get::<_, i32>(0), list_id);
    assert_eq!(link.get::<_, i32>(1), 1);
    assert_eq!(link.get::<_, i32>(2), 2);

    // Also verify the canonical List reader projects both issues.
    let (reader_status, reader_body) = authed_json(
        &state,
        "GET",
        &format!("/api/v2/reading-lists/{list_id}/reader"),
        &token,
        &csrf,
        None,
    )
    .await;
    assert_eq!(reader_status, StatusCode::OK, "{reader_body}");
    assert_eq!(
        reader_body["entries"].as_array().map(Vec::len),
        Some(2),
        "reader must project both adopted issues: {reader_body}"
    );
    drop(conn);

    // An explicit canonical update (version-guarded) excludes the second
    // position. It must reconcile only this source's canonical entries and
    // still leave every legacy Plan row untouched.
    let (update_status, updated) = authed_json(
        &state,
        "POST",
        "/api/v2/reading-lists/650901/adoption-commits",
        &token,
        &csrf,
        Some(json!({
            "entry_decisions": {},
            "series_decisions": [],
            "series_overrides": [{"cbl_position": 1, "decision": "exclude"}],
            "content_hash": "h-6509",
            "revision_sha": "rev-6509",
            "list_version": 1,
            "idempotency_key": "explicit-update"
        })),
    )
    .await;
    assert_eq!(update_status, StatusCode::OK, "{update_status} {updated}");
    assert_eq!(updated["custom_cbl_list_id"], list_id, "{updated}");
    assert_eq!(updated["list_version"], 2, "{updated}");
    let conn = db::checkout(&state).await.expect("verify update");
    assert_eq!(
        legacy_snapshot(&conn).await,
        before,
        "an explicit canonical update must not touch legacy Plan storage"
    );
    let remaining: i64 = conn
        .query_one(
            "SELECT COUNT(*)::bigint FROM custom_cbl_entries WHERE list_id = $1",
            &[&list_id],
        )
        .await
        .expect("updated entries")
        .get(0);
    assert_eq!(remaining, 1, "the excluded source entry must be removed");
}
