#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Regression for #6126: legacy plan with nodes_json but missing reading_plan_issues.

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

async fn create_plan(
    state: &Arc<AppState>,
    token: &str,
    csrf: &str,
    body: Value,
) -> (StatusCode, Value) {
    authed_json(
        state,
        "POST",
        "/api/v2/continuity-plans/",
        token,
        csrf,
        Some(body),
    )
    .await
}

/// Issue #6126: a legacy plan whose nodes_json has issues but whose normalized
/// reading_plan_issues rows are missing must still project those issues in the
/// reader instead of showing an empty plan. This covers pre-5523 adoptions and
/// other interrupted rebuilds that left nodes_json as the only retained copy.
#[tokio::test]
async fn legacy_reader_projects_nodes_when_reading_plan_issues_missing_6126() {
    let (state, _db) = database().await;
    let (token, csrf) = register_and_login(&state, "cp-6126-nodes-fallback").await;
    let user_id = user_id_for(&state, "cp-6126-nodes-fallback").await;

    let conn = db::checkout(&state).await.expect("seed db");
    conn.batch_execute(&format!(
        "INSERT INTO threads (id, user_id, title, issues_remaining, queue_position, status)
         VALUES (612601, {user_id}, 'Alpha Flight', 2, 1, 'active');
         INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
         VALUES (612611, 612601, '1', 'unread', NOW(), 1),
                (612612, 612601, '2', 'unread', NOW(), 2);"
    ))
    .await
    .expect("seed thread and issues");

    let (status, created) = create_plan(
        &state,
        &token,
        &csrf,
        json!({
            "name": "QA CBL fresh adoption",
            "ordering_mode": "informational",
            "lanes": [{"id": "default", "name": "Default", "order": 0}],
            "nodes": [
                {"id": "issue-612611", "node_type": "issue", "ref_id": 612611, "lane_id": "default", "position": 0, "label": "Alpha Flight #1"},
                {"id": "issue-612612", "node_type": "issue", "ref_id": 612612, "lane_id": "default", "position": 1, "label": "Alpha Flight #2"}
            ]
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let plan_id = created["id"].as_i64().expect("plan id");

    // Simulate pre-5523 broken state: nodes_json retained, but normalized rows lost.
    let deleted = conn
        .execute(
            "DELETE FROM reading_plan_issues WHERE plan_id = $1",
            &[&(plan_id as i32)],
        )
        .await
        .expect("delete reading_plan_issues");
    assert_eq!(deleted, 2, "test setup must remove normalized rows");
    drop(conn);

    let (status, reader) = authed_json(
        &state,
        "GET",
        &format!("/api/v2/continuity-plans/{plan_id}/reader"),
        &token,
        &csrf,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{reader}");
    assert_eq!(reader["reading_list_id"], json!(null), "{reader}");
    assert_eq!(reader["progress"]["total_issues"], 2, "{reader}");
    assert_eq!(reader["progress"]["read_issues"], 0, "{reader}");
    assert_eq!(
        reader["lanes"][0]["issues"][0]["issue_id"], 612611,
        "{reader}"
    );
    assert_eq!(
        reader["lanes"][0]["issues"][1]["issue_id"], 612612,
        "{reader}"
    );
    assert_eq!(
        reader["lanes"][0]["issues"][0]["issue_number"], "1",
        "{reader}"
    );
}

/// Issue #6126: a pre-#5523 CBL adoption could persist issue nodes in the
/// legacy Plan and link an authoritative Reading List that stayed empty. The
/// reader must reconstruct the lost list entries and normalized membership
/// once, and must never rewrite a list that already has entries.
#[tokio::test]
async fn linked_empty_reader_list_is_repaired_from_nodes_6126() {
    let (state, _db) = database().await;
    let (token, csrf) = register_and_login(&state, "cp-6126-linked-repair").await;
    let user_id = user_id_for(&state, "cp-6126-linked-repair").await;

    let conn = db::checkout(&state).await.expect("seed db");
    conn.batch_execute(&format!(
        "INSERT INTO threads (id, user_id, title, issues_remaining, queue_position, status)
         VALUES (612621, {user_id}, 'Alpha Flight', 2, 1, 'active');
         INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
         VALUES (612631, 612621, '1', 'unread', NOW(), 1),
                (612632, 612621, '2', 'unread', NOW(), 2);"
    ))
    .await
    .expect("seed thread and issues");

    let (status, created) = create_plan(
        &state,
        &token,
        &csrf,
        json!({
            "name": "QA CBL fresh adoption",
            "ordering_mode": "informational",
            "lanes": [{"id": "default", "name": "Default", "order": 0}],
            "nodes": [
                {"id": "issue-612631", "node_type": "issue", "ref_id": 612631, "lane_id": "default", "position": 0, "label": "Alpha Flight #1"},
                {"id": "issue-612632", "node_type": "issue", "ref_id": 612632, "lane_id": "default", "position": 1, "label": "Alpha Flight #2"}
            ]
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let plan_id = created["id"].as_i64().expect("plan id") as i32;

    // Simulate the broken pre-#5523 adoption: the compatibility Plan snapshot
    // survives, the authoritative list is linked but empty, and the normalized
    // membership was never written.
    let list_id: i32 = conn
        .query_one(
            "INSERT INTO custom_cbl_lists (user_id, name, mode, created_at, updated_at)
             VALUES ($1, 'Alpha Flight CBL', 'loose', NOW(), NOW())
             RETURNING id",
            &[&user_id],
        )
        .await
        .expect("create linked list")
        .get(0);
    conn.execute(
        "INSERT INTO reading_plan_sources
           (plan_id, raw_source_path, custom_cbl_list_id, adopted_at, recorded_at)
         VALUES ($1, $2, $3, NOW(), NOW())",
        &[&plan_id, &format!("custom-cbl:{list_id}"), &list_id],
    )
    .await
    .expect("link plan to list");
    let deleted = conn
        .execute(
            "DELETE FROM reading_plan_issues WHERE plan_id = $1",
            &[&plan_id],
        )
        .await
        .expect("delete reading_plan_issues");
    assert_eq!(deleted, 2, "test setup must remove normalized rows");
    drop(conn);

    let uri = format!("/api/v2/continuity-plans/{plan_id}/reader");
    let (status, reader) = authed_json(&state, "GET", &uri, &token, &csrf, None).await;
    assert_eq!(status, StatusCode::OK, "{reader}");
    assert_eq!(reader["reading_list_id"], json!(list_id), "{reader}");
    assert_eq!(reader["progress"]["total_issues"], 2, "{reader}");
    assert_eq!(
        reader["lanes"][0]["issues"][0]["issue_id"], 612631,
        "{reader}"
    );
    assert_eq!(
        reader["lanes"][0]["issues"][1]["issue_id"], 612632,
        "{reader}"
    );

    let conn = db::checkout(&state).await.expect("verify db");
    let entries: Vec<(i32, i32)> = conn
        .query(
            "SELECT issue_id, position FROM custom_cbl_entries
             WHERE list_id = $1 ORDER BY position",
            &[&list_id],
        )
        .await
        .expect("repaired list entries")
        .iter()
        .map(|row| (row.get(0), row.get(1)))
        .collect();
    assert_eq!(entries, vec![(612631, 0), (612632, 1)]);
    let membership: i64 = conn
        .query_one(
            "SELECT COUNT(*) FROM reading_plan_issues WHERE plan_id = $1",
            &[&plan_id],
        )
        .await
        .expect("rebuilt membership")
        .get(0);
    assert_eq!(membership, 2, "membership must be rebuilt with the list");
    drop(conn);

    // A second read is stable and does not duplicate or reorder entries.
    let (status, reopened) = authed_json(&state, "GET", &uri, &token, &csrf, None).await;
    assert_eq!(status, StatusCode::OK, "{reopened}");
    assert_eq!(reopened["progress"]["total_issues"], 2, "{reopened}");

    // A list that already has entries stays the sole authority: the repair
    // must never replace, reorder or delete an existing list entry.
    let conn = db::checkout(&state).await.expect("authority db");
    conn.execute(
        "DELETE FROM custom_cbl_entries WHERE list_id = $1",
        &[&list_id],
    )
    .await
    .expect("reset entries");
    conn.execute(
        "INSERT INTO custom_cbl_entries
           (list_id, issue_id, position, created_at, is_checkpoint,
            checkpoint_target_issue_ids, gate, skipped)
         VALUES ($1, 612632, 0, NOW(), false, '[]'::json, 'none', false)",
        &[&list_id],
    )
    .await
    .expect("seed authoritative entry");
    drop(conn);

    let (status, preserved) = authed_json(&state, "GET", &uri, &token, &csrf, None).await;
    assert_eq!(status, StatusCode::OK, "{preserved}");
    assert_eq!(preserved["progress"]["total_issues"], 1, "{preserved}");
    assert_eq!(
        preserved["lanes"][0]["issues"][0]["issue_id"], 612632,
        "{preserved}"
    );
    let conn = db::checkout(&state).await.expect("final db");
    let positions: Vec<(i32, i32)> = conn
        .query(
            "SELECT issue_id, position FROM custom_cbl_entries
             WHERE list_id = $1 ORDER BY position",
            &[&list_id],
        )
        .await
        .expect("preserved list entries")
        .iter()
        .map(|row| (row.get(0), row.get(1)))
        .collect();
    assert_eq!(
        positions,
        vec![(612632, 0)],
        "non-empty list must not be rebuilt"
    );
}

/// Issue #6126: an empty linked list is the owner's authority when adoption
/// already committed a projection or explicitly adopted nothing. The repair
/// must not resurrect entries in either case.
#[tokio::test]
async fn linked_empty_reader_list_respects_committed_authority_6126() {
    let (state, _db) = database().await;
    let (token, csrf) = register_and_login(&state, "cp-6126-linked-authority").await;
    let user_id = user_id_for(&state, "cp-6126-linked-authority").await;

    let conn = db::checkout(&state).await.expect("seed db");
    conn.batch_execute(&format!(
        "INSERT INTO threads (id, user_id, title, issues_remaining, queue_position, status)
         VALUES (612641, {user_id}, 'Alpha Flight', 1, 1, 'active');
         INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
         VALUES (612651, 612641, '1', 'unread', NOW(), 1);
         INSERT INTO cbl_sources (id, repository, revision_sha, synced_at, created_at, updated_at)
         VALUES (6126, 'qa/comic-pile', 'rev-6126', NOW(), NOW(), NOW());
         INSERT INTO cbl_source_lists
           (id, source_id, source_path, name, content_hash, revision_sha, active, created_at, updated_at)
         VALUES (6126, 6126, 'qa/alpha-flight.cbl', 'Alpha Flight', 'hash-6126', 'rev-6126', true, NOW(), NOW());"
    ))
    .await
    .expect("seed thread, issue and CBL source");

    let (status, created) = create_plan(
        &state,
        &token,
        &csrf,
        json!({
            "name": "QA CBL deliberately empty",
            "ordering_mode": "informational",
            "lanes": [{"id": "default", "name": "Default", "order": 0}],
            "nodes": [
                {"id": "issue-612651", "node_type": "issue", "ref_id": 612651, "lane_id": "default", "position": 0, "label": "Alpha Flight #1"}
            ]
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let plan_id = created["id"].as_i64().expect("plan id") as i32;

    let list_id: i32 = conn
        .query_one(
            "INSERT INTO custom_cbl_lists (user_id, name, mode, created_at, updated_at)
             VALUES ($1, 'Alpha Flight CBL', 'loose', NOW(), NOW())
             RETURNING id",
            &[&user_id],
        )
        .await
        .expect("create linked list")
        .get(0);
    conn.execute(
        "INSERT INTO reading_plan_sources
           (plan_id, raw_source_path, custom_cbl_list_id, adopted_at, recorded_at)
         VALUES ($1, $2, $3, NOW(), NOW())",
        &[&plan_id, &format!("custom-cbl:{list_id}"), &list_id],
    )
    .await
    .expect("link plan to list");
    conn.execute(
        "INSERT INTO custom_cbl_source_links
           (user_id, cbl_source_list_id, custom_cbl_list_id, source_revision_sha,
            source_content_hash, list_version, selections_json, created_at, updated_at)
         VALUES ($1, 6126, $2, 'rev-6126', 'hash-6126', 0,
                 '{\"adopted_issue_ids\": []}'::jsonb, NOW(), NOW())",
        &[&user_id, &list_id],
    )
    .await
    .expect("seed explicit empty decision");
    drop(conn);

    let uri = format!("/api/v2/continuity-plans/{plan_id}/reader");
    let (status, reader) = authed_json(&state, "GET", &uri, &token, &csrf, None).await;
    assert_eq!(status, StatusCode::OK, "{reader}");
    assert_eq!(reader["progress"]["total_issues"], 0, "{reader}");

    let conn = db::checkout(&state).await.expect("version db");
    conn.execute(
        "UPDATE custom_cbl_source_links
         SET selections_json = NULL, list_version = 1
         WHERE user_id = $1 AND custom_cbl_list_id = $2",
        &[&user_id, &list_id],
    )
    .await
    .expect("seed committed projection version");
    drop(conn);

    let (status, reader) = authed_json(&state, "GET", &uri, &token, &csrf, None).await;
    assert_eq!(status, StatusCode::OK, "{reader}");
    assert_eq!(reader["progress"]["total_issues"], 0, "{reader}");
    let conn = db::checkout(&state).await.expect("final db");
    let entries: i64 = conn
        .query_one(
            "SELECT COUNT(*) FROM custom_cbl_entries WHERE list_id = $1",
            &[&list_id],
        )
        .await
        .expect("untouched list")
        .get(0);
    assert_eq!(entries, 0, "committed authority must not be rewritten");
}
