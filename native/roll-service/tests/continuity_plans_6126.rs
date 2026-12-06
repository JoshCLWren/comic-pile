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

async fn seed_linked_plan(
    state: &Arc<AppState>,
    user_id: i32,
    plan_id: i32,
    list_id: i32,
    issue_ids: &[i32],
    selections: Option<Value>,
) {
    let thread_id = plan_id + 1;
    let conn = db::checkout(state).await.expect("seed db");
    conn.execute(
        "INSERT INTO threads (id,user_id,title,issues_remaining,queue_position,status)
         VALUES ($1,$2,'Alpha Flight',0,1,'active')",
        &[&thread_id, &user_id],
    )
    .await
    .expect("seed thread");
    for (index, issue_id) in issue_ids.iter().enumerate() {
        let number = (index + 1).to_string();
        let position = index as i32 + 1;
        conn.execute(
            "INSERT INTO issues (id,thread_id,issue_number,status,created_at,position)
             VALUES ($1,$2,$3,'unread',NOW(),$4)",
            &[issue_id, &thread_id, &number, &position],
        )
        .await
        .expect("seed issue");
    }
    let nodes = Value::Array(
        issue_ids
            .iter()
            .enumerate()
            .map(|(position, issue_id)| {
                json!({
                    "id": format!("issue-{issue_id}"),
                    "node_type": "issue",
                    "ref_id": issue_id,
                    "lane_id": "default",
                    "position": position as i32,
                    "label": format!("Alpha Flight #{}", position + 1),
                })
            })
            .collect(),
    );
    let lanes = json!([{"id": "default", "name": "Default", "order": 0}]);
    conn.execute(
        "INSERT INTO continuity_plans
           (id,user_id,name,ordering_mode,nodes_json,lanes_json,created_at,updated_at)
         VALUES ($1,$2,'QA CBL repair','informational',$3::json,$4::json,NOW(),NOW())",
        &[&plan_id, &user_id, &nodes, &lanes],
    )
    .await
    .expect("seed plan");
    conn.execute(
        "INSERT INTO custom_cbl_lists (id,user_id,name,mode,created_at,updated_at)
         VALUES ($1,$2,'QA CBL repair list','loose',NOW(),NOW())",
        &[&list_id, &user_id],
    )
    .await
    .expect("seed list");
    let source_path = format!("custom-cbl:{list_id}");
    conn.execute(
        "INSERT INTO reading_plan_sources (plan_id,raw_source_path,custom_cbl_list_id,recorded_at)
         VALUES ($1,$2,$3,NOW())",
        &[&plan_id, &source_path, &list_id],
    )
    .await
    .expect("seed plan source");

    if let Some(selections) = selections {
        let cbl_source_id = plan_id + 10;
        let cbl_list_id = plan_id + 20;
        conn.execute(
            "INSERT INTO cbl_sources
               (id,repository,revision_sha,synced_at,created_at,updated_at)
             VALUES ($1,'JoshCLWren/CBL-ReadingLists','rev',NOW(),NOW(),NOW())",
            &[&cbl_source_id],
        )
        .await
        .expect("seed cbl source");
        conn.execute(
            "INSERT INTO cbl_source_lists
               (id,source_id,source_path,name,content_hash,revision_sha,active,created_at,updated_at)
             VALUES ($1,$2,'Alpha Flight.cbl','Alpha Flight','hash','rev',TRUE,NOW(),NOW())",
            &[&cbl_list_id, &cbl_source_id],
        )
        .await
        .expect("seed cbl source list");
        conn.execute(
            "INSERT INTO custom_cbl_source_links
               (user_id,cbl_source_list_id,custom_cbl_list_id,source_revision_sha,
                source_content_hash,list_version,selections_json,overlap_decisions_json,
                created_at,updated_at)
             VALUES ($1,$2,$3,'rev','hash',1,$4::jsonb,'[]'::jsonb,NOW(),NOW())",
            &[&user_id, &cbl_list_id, &list_id, &selections],
        )
        .await
        .expect("seed source link");
    }
}

fn reader_issue_ids(reader: &Value) -> Vec<i64> {
    reader["lanes"][0]["issues"]
        .as_array()
        .unwrap_or_else(|| panic!("reader has no issues: {reader}"))
        .iter()
        .map(|issue| issue["issue_id"].as_i64().unwrap())
        .collect()
}

/// #6314: a linked Plan whose authoritative List lost its entries while
/// nodes_json retained the adopted issues must repair the projection before
/// reading, then return the issues through the normal Reading List reader.
#[tokio::test]
async fn linked_plan_reader_repairs_empty_list_from_retained_nodes_6314() {
    let (state, _db) = database().await;
    let (token, csrf) = register_and_login(&state, "cp-6314-repair").await;
    let user_id = user_id_for(&state, "cp-6314-repair").await;
    let plan_id = 631421;
    let list_id = 631431;
    let issue_ids = [631411, 631412];
    seed_linked_plan(
        &state,
        user_id,
        plan_id,
        list_id,
        &issue_ids,
        Some(json!({"adopted_issue_ids": issue_ids})),
    )
    .await;

    let conn = db::checkout(&state).await.expect("progress seed");
    conn.execute(
        "UPDATE issues SET status='read', read_at=NOW() WHERE id=$1",
        &[&issue_ids[0]],
    )
    .await
    .expect("mark first issue read");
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
    assert_eq!(reader["reading_list_id"], list_id, "{reader}");
    assert_eq!(reader["progress"]["total_issues"], 2, "{reader}");
    assert_eq!(reader["progress"]["read_issues"], 1, "{reader}");
    assert_eq!(
        reader_issue_ids(&reader),
        vec![i64::from(issue_ids[0]), i64::from(issue_ids[1])],
        "{reader}"
    );

    let conn = db::checkout(&state).await.expect("verify db");
    let entries: Vec<i32> = conn
        .query(
            "SELECT issue_id FROM custom_cbl_entries WHERE list_id=$1 ORDER BY position",
            &[&list_id],
        )
        .await
        .expect("list entries")
        .iter()
        .map(|row| row.get(0))
        .collect();
    assert_eq!(entries, issue_ids, "the missing List projection is filled");
    let membership: Vec<i32> = conn
        .query(
            "SELECT issue_id FROM reading_plan_issues WHERE plan_id=$1 ORDER BY display_position",
            &[&plan_id],
        )
        .await
        .expect("plan membership")
        .iter()
        .map(|row| row.get(0))
        .collect();
    assert_eq!(
        membership, issue_ids,
        "normalized membership is rebuilt from nodes_json"
    );
    drop(conn);

    // A repaired List is no longer empty, so the next read is a plain List read.
    let (status, second) = authed_json(
        &state,
        "GET",
        &format!("/api/v2/continuity-plans/{plan_id}/reader"),
        &token,
        &csrf,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{second}");
    assert_eq!(second["progress"]["total_issues"], 2, "{second}");
}

/// #6314: an explicit empty adopted_issue_ids decision means the empty List is
/// intentional; retained Plan nodes must not resurrect entries.
#[tokio::test]
async fn explicit_empty_adoption_decision_is_not_repaired_6314() {
    let (state, _db) = database().await;
    let (token, csrf) = register_and_login(&state, "cp-6314-adopt-nothing").await;
    let user_id = user_id_for(&state, "cp-6314-adopt-nothing").await;
    let plan_id = 631521;
    let list_id = 631531;
    let issue_ids = [631511, 631512];
    seed_linked_plan(
        &state,
        user_id,
        plan_id,
        list_id,
        &issue_ids,
        Some(json!({"adopted_issue_ids": []})),
    )
    .await;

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
    assert_eq!(reader["reading_list_id"], list_id, "{reader}");
    assert_eq!(reader["progress"]["total_issues"], 0, "{reader}");
    assert_eq!(reader_issue_ids(&reader), Vec::<i64>::new(), "{reader}");

    let conn = db::checkout(&state).await.expect("verify db");
    let entry_count: i64 = conn
        .query_one(
            "SELECT count(*) FROM custom_cbl_entries WHERE list_id=$1",
            &[&list_id],
        )
        .await
        .expect("list entry count")
        .get(0);
    let membership_count: i64 = conn
        .query_one(
            "SELECT count(*) FROM reading_plan_issues WHERE plan_id=$1",
            &[&plan_id],
        )
        .await
        .expect("plan membership count")
        .get(0);
    assert_eq!(
        (entry_count, membership_count),
        (0, 0),
        "an explicit adopt-nothing decision stays empty"
    );
}

/// #6314: a List that still has entries is the authority as-is; the repair
/// must not append retained Plan nodes or rewrite normalized membership.
#[tokio::test]
async fn non_empty_list_is_not_overwritten_6314() {
    let (state, _db) = database().await;
    let (token, csrf) = register_and_login(&state, "cp-6314-nonempty").await;
    let user_id = user_id_for(&state, "cp-6314-nonempty").await;
    let plan_id = 631621;
    let list_id = 631631;
    let issue_ids = [631611, 631612];
    seed_linked_plan(
        &state,
        user_id,
        plan_id,
        list_id,
        &issue_ids,
        Some(json!({"adopted_issue_ids": issue_ids})),
    )
    .await;

    let conn = db::checkout(&state)
        .await
        .expect("existing projection seed");
    conn.execute(
        "INSERT INTO custom_cbl_entries
           (list_id, issue_id, position, created_at, gate, skipped)
         VALUES ($1,$2,0,NOW(),'hold',true)",
        &[&list_id, &issue_ids[0]],
    )
    .await
    .expect("seed existing list entry");
    conn.execute(
        "INSERT INTO reading_plan_issues
           (plan_id, occurrence_id, issue_id, lane_id, display_position, is_checkpoint)
         VALUES ($1,'sentinel',$2,'default',0,false)",
        &[&plan_id, &issue_ids[0]],
    )
    .await
    .expect("seed existing membership");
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
    assert_eq!(reader["progress"]["total_issues"], 1, "{reader}");
    assert_eq!(
        reader_issue_ids(&reader),
        vec![i64::from(issue_ids[0])],
        "{reader}"
    );

    let conn = db::checkout(&state).await.expect("verify db");
    let entries: Vec<(i32, i32, String, bool)> = conn
        .query(
            "SELECT issue_id, position, gate, skipped FROM custom_cbl_entries
             WHERE list_id=$1 ORDER BY position",
            &[&list_id],
        )
        .await
        .expect("list entries")
        .iter()
        .map(|row| (row.get(0), row.get(1), row.get(2), row.get(3)))
        .collect();
    assert_eq!(
        entries,
        vec![(issue_ids[0], 0, "hold".to_string(), true)],
        "existing List entries keep their order and intent"
    );
    let occurrences: Vec<String> = conn
        .query(
            "SELECT occurrence_id FROM reading_plan_issues WHERE plan_id=$1",
            &[&plan_id],
        )
        .await
        .expect("plan membership")
        .iter()
        .map(|row| row.get(0))
        .collect();
    assert_eq!(
        occurrences,
        vec!["sentinel".to_string()],
        "normalized membership is not rebuilt for a non-empty List"
    );
}

/// #6314: concurrent readers serialize on the adoption reader/Plan locks, so
/// exactly one repair materializes entries and neither observes a partial List.
#[tokio::test]
async fn concurrent_readers_repair_once_6314() {
    let (state, _db) = database().await;
    let (token, csrf) = register_and_login(&state, "cp-6314-concurrent").await;
    let user_id = user_id_for(&state, "cp-6314-concurrent").await;
    let plan_id = 631721;
    let list_id = 631731;
    let issue_ids = [631711, 631712];
    seed_linked_plan(
        &state,
        user_id,
        plan_id,
        list_id,
        &issue_ids,
        Some(json!({"adopted_issue_ids": issue_ids})),
    )
    .await;

    let uri = format!("/api/v2/continuity-plans/{plan_id}/reader");
    let first = authed_json(&state, "GET", &uri, &token, &csrf, None);
    let second = authed_json(&state, "GET", &uri, &token, &csrf, None);
    let ((first_status, first_reader), (second_status, second_reader)) =
        tokio::join!(first, second);
    assert_eq!(first_status, StatusCode::OK, "{first_reader}");
    assert_eq!(second_status, StatusCode::OK, "{second_reader}");
    assert_eq!(
        first_reader["progress"]["total_issues"], 2,
        "{first_reader}"
    );
    assert_eq!(
        second_reader["progress"]["total_issues"], 2,
        "{second_reader}"
    );

    let conn = db::checkout(&state).await.expect("verify db");
    let entries: Vec<(i32, i32)> = conn
        .query(
            "SELECT issue_id, position FROM custom_cbl_entries
             WHERE list_id=$1 ORDER BY position",
            &[&list_id],
        )
        .await
        .expect("list entries")
        .iter()
        .map(|row| (row.get(0), row.get(1)))
        .collect();
    assert_eq!(
        entries,
        vec![(issue_ids[0], 0), (issue_ids[1], 1)],
        "concurrent reads materialize each entry exactly once"
    );
}
