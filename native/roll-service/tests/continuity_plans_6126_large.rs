#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #6126 acceptance shape: the reported Alpha Flight plan had 221 issues.
//!
//! A CBL adoption performed before #5523 persisted the Plan `nodes_json` and a
//! linked Reading List, but never projected the issues into that list. This
//! test keeps the real production scale so ordinality, set-based inserts and
//! the reader projection are all exercised with 221 entries, not a toy pair.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{db, router, test_support, AppState};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::Arc;
use tower::ServiceExt;

static NEXT_IP: AtomicU16 = AtomicU16::new(210);

const ISSUE_COUNT: i32 = 221;
const FIRST_ISSUE_ID: i32 = 612_800;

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
) -> (StatusCode, Value) {
    let request = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header("x-csrf-token", csrf)
        .header(header::COOKIE, format!("csrf_token={csrf}"))
        .body(Body::empty())
        .unwrap();
    let (status, value, _) = send(state, request).await;
    (status, value)
}

#[tokio::test]
async fn alpha_flight_221_issue_plan_projects_every_issue_6126() {
    let (state, _db) = database().await;
    let (token, csrf) = register_and_login(&state, "cp-6126-alpha-flight").await;

    let conn = db::checkout(&state).await.expect("seed db");
    let user_id: i32 = conn
        .query_one(
            "SELECT id FROM users WHERE username = 'cp-6126-alpha-flight'",
            &[],
        )
        .await
        .expect("registered user row")
        .get(0);

    // One Alpha Flight thread with 221 owned issues, the reported plan size.
    conn.batch_execute(
        "INSERT INTO threads (id, user_id, title, issues_remaining, queue_position, status)
         VALUES (612701, (SELECT id FROM users WHERE username = 'cp-6126-alpha-flight'), 'Alpha Flight', 221, 1, 'active');",
    )
    .await
    .expect("seed thread");
    let mut seed = String::new();
    for offset in 0..ISSUE_COUNT {
        seed.push_str(&format!(
            "INSERT INTO issues (id, thread_id, issue_number, status, created_at, position) \
             VALUES ({}, 612701, '{}', 'unread', NOW(), {});",
            FIRST_ISSUE_ID + offset,
            offset + 1,
            offset + 1
        ));
    }
    conn.batch_execute(&seed).await.expect("seed 221 issues");

    // The compatibility Plan snapshot keeps all 221 issue nodes.
    let nodes: Vec<Value> = (0..ISSUE_COUNT)
        .map(|offset| {
            json!({
                "id": format!("issue-{}", FIRST_ISSUE_ID + offset),
                "node_type": "issue",
                "ref_id": FIRST_ISSUE_ID + offset,
                "lane_id": "default",
                "position": offset,
                "label": format!("Alpha Flight #{}", offset + 1)
            })
        })
        .collect();
    conn.execute(
        "INSERT INTO continuity_plans
           (id, user_id, name, ordering_mode, lanes_json, nodes_json, created_at, updated_at)
         VALUES (612700, $1, 'QA CBL fresh adoption', 'informational', $2, $3, NOW(), NOW())",
        &[
            &user_id,
            &json!([{"id": "default", "name": "Default", "order": 0}]),
            &Value::Array(nodes),
        ],
    )
    .await
    .expect("seed adopted plan snapshot");

    // The linked authoritative list survived, but its projection did not.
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
         VALUES (612700, $1, $2, NOW(), NOW())",
        &[&format!("custom-cbl:{list_id}"), &list_id],
    )
    .await
    .expect("link plan to list");
    drop(conn);

    let uri = "/api/v2/continuity-plans/612700/reader";
    let (status, reader) = authed_json(&state, "GET", uri, &token, &csrf).await;
    assert_eq!(status, StatusCode::OK, "{reader}");
    assert_eq!(reader["reading_list_id"], json!(list_id), "{reader}");
    assert_eq!(
        reader["progress"]["total_issues"], ISSUE_COUNT,
        "the reader must show all 221 adopted issues: {reader}"
    );
    let lane = reader["lanes"][0]["issues"]
        .as_array()
        .expect("reading-order lane");
    assert_eq!(lane.len(), ISSUE_COUNT as usize);
    assert_eq!(lane[0]["issue_id"], FIRST_ISSUE_ID);
    assert_eq!(
        lane[ISSUE_COUNT as usize - 1]["issue_id"],
        FIRST_ISSUE_ID + ISSUE_COUNT - 1
    );

    // The repair persists the complete projection and normalized membership.
    let conn = db::checkout(&state).await.expect("verify db");
    let entries: Vec<i32> = conn
        .query(
            "SELECT issue_id FROM custom_cbl_entries WHERE list_id = $1 ORDER BY position",
            &[&list_id],
        )
        .await
        .expect("repaired entries")
        .iter()
        .map(|row| row.get(0))
        .collect();
    assert_eq!(entries.len(), ISSUE_COUNT as usize);
    assert_eq!(entries[0], FIRST_ISSUE_ID);
    let membership: i64 = conn
        .query_one(
            "SELECT COUNT(*) FROM reading_plan_issues WHERE plan_id = 612700",
            &[],
        )
        .await
        .expect("rebuilt membership")
        .get(0);
    assert_eq!(membership, i64::from(ISSUE_COUNT));
}
