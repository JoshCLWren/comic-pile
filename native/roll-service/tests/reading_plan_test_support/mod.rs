//! Shared HTTP/database helpers for reading Plan and cycle integration tests.
//!
//! Top-level integration tests include this module instead of growing a single
//! source file past the size ratchet.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{config::Config, router, test_support, AppState};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use tower::ServiceExt;

pub const PASSWORD: &str = "correct-horse-battery";

pub fn state(url: &str) -> Arc<AppState> {
    Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.into()),
            "RUST_ROLL_JWT_SECRET" => Some(test_support::TEST_JWT_SECRET.into()),
            "RUST_ROLL_POOL_SIZE" => Some("4".into()),
            _ => None,
        })
        .unwrap(),
    ))
}

pub async fn database() -> Option<(Arc<AppState>, tokio::sync::MutexGuard<'static, ()>)> {
    let url = test_support::database_url().await;
    let state = state(&url);
    let guard = test_support::reset_for_test(&state).await;
    Some((state, guard))
}

pub async fn register(state: &Arc<AppState>, username: &str) -> (String, String, i32) {
    use std::sync::atomic::{AtomicU16, Ordering};
    static NEXT_IP: AtomicU16 = AtomicU16::new(1);
    let ip = NEXT_IP.fetch_add(1, Ordering::Relaxed);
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
                        "password": PASSWORD
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let csrf = response
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .find_map(|cookie| cookie.strip_prefix("csrf_token="))
        .and_then(|rest| rest.split(';').next())
        .expect("register sets a CSRF cookie")
        .to_string();
    let body = to_bytes(response.into_body(), 65536).await.unwrap();
    let value: Value = serde_json::from_slice(&body).unwrap();
    let token = value["access_token"].as_str().unwrap().to_string();
    let id = user_id(state, username).await;
    (token, csrf, id)
}

pub async fn user_id(state: &Arc<AppState>, username: &str) -> i32 {
    let conn = state.pool.get().await.unwrap();
    conn.query_one("SELECT id FROM users WHERE username=$1", &[&username])
        .await
        .unwrap()
        .get(0)
}

pub async fn send(
    state: &Arc<AppState>,
    auth: (&str, &str),
    method: &str,
    path: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let (token, csrf) = auth;
    let mut builder = Request::builder()
        .method(method)
        .uri(path)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header("x-csrf-token", csrf)
        .header(header::COOKIE, format!("csrf_token={csrf}"));
    if body.is_some() {
        builder = builder.header(header::CONTENT_TYPE, "application/json");
    }
    let response = router(state.clone())
        .oneshot(
            builder
                .body(body.map_or_else(Body::empty, |value| Body::from(value.to_string())))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 1 << 20).await.unwrap();
    let value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, value)
}

pub async fn insert_thread(state: &Arc<AppState>, owner: i32, title: &str, queue: i32) -> i32 {
    let conn = state.pool.get().await.unwrap();
    conn.query_one(
        "INSERT INTO threads
           (title, issues_remaining, queue_position, status, user_id, created_at)
         VALUES ($1,0,$2,'active',$3,NOW())
         RETURNING id",
        &[&title, &queue, &owner],
    )
    .await
    .unwrap()
    .get(0)
}

/// Insert a thread with an explicit persisted order and return `label -> id`.
pub async fn seed_thread(
    state: &Arc<AppState>,
    owner: i32,
    title: &str,
    queue: i32,
    labels: &[&str],
) -> (i32, BTreeMap<String, i32>) {
    let thread = insert_thread(state, owner, title, queue).await;
    let conn = state.pool.get().await.unwrap();
    let mut ids = BTreeMap::new();
    for (position, label) in labels.iter().enumerate() {
        let id: i32 = conn
            .query_one(
                "INSERT INTO issues (thread_id, issue_number, status, created_at, position)
                 VALUES ($1,$2,'unread',NOW(),$3) RETURNING id",
                &[&thread, label, &(position as i32 + 1)],
            )
            .await
            .unwrap()
            .get(0);
        ids.insert((*label).to_string(), id);
    }
    (thread, ids)
}

pub async fn seed_list(
    state: &Arc<AppState>,
    owner: i32,
    name: &str,
    mode: &str,
    issue_ids: &[i32],
) -> i32 {
    let conn = state.pool.get().await.unwrap();
    let list_id: i32 = conn
        .query_one(
            "INSERT INTO custom_cbl_lists (user_id, name, mode, created_at, updated_at)
             VALUES ($1,$2,$3,NOW(),NOW()) RETURNING id",
            &[&owner, &name, &mode],
        )
        .await
        .unwrap()
        .get(0);
    for (position, issue_id) in issue_ids.iter().enumerate() {
        conn.execute(
            "INSERT INTO custom_cbl_entries (list_id, issue_id, position, created_at)
             VALUES ($1,$2,$3,NOW())",
            &[&list_id, issue_id, &(position as i32)],
        )
        .await
        .unwrap();
    }
    list_id
}

pub async fn seed_plan(state: &Arc<AppState>, owner: i32, name: &str, source_list_id: i32) -> i32 {
    let conn = state.pool.get().await.unwrap();
    let plan_id: i32 = conn
        .query_one(
            "INSERT INTO continuity_plans
               (user_id, name, ordering_mode, nodes_json, lanes_json, created_at, updated_at)
             VALUES ($1,$2,'strict_sequential','[]'::json,'[]'::json,NOW(),NOW())
             RETURNING id",
            &[&owner, &name],
        )
        .await
        .unwrap()
        .get(0);
    conn.execute(
        "INSERT INTO reading_plan_sources
           (plan_id, raw_source_path, custom_cbl_list_id, recorded_at)
         VALUES ($1,$2,$3,NOW())",
        &[&plan_id, &format!("fixture://{name}"), &source_list_id],
    )
    .await
    .unwrap();
    plan_id
}

pub async fn mark_read_and_rate(
    state: &Arc<AppState>,
    owner: i32,
    issue_id: i32,
    rating: Option<f64>,
) -> i32 {
    let conn = state.pool.get().await.unwrap();
    conn.execute(
        "UPDATE issues SET status='read', read_at=NOW() WHERE id=$1",
        &[&issue_id],
    )
    .await
    .unwrap();
    let event_id: i32 = conn
        .query_one(
            "INSERT INTO events (type, user_id, issue_id, rating, timestamp)
             VALUES ('rate',$1,$2,$3,NOW()) RETURNING id",
            &[&owner, &issue_id, &rating],
        )
        .await
        .unwrap()
        .get(0);
    event_id
}

pub async fn position_order(state: &Arc<AppState>, thread: i32) -> Vec<(String, i32)> {
    let conn = state.pool.get().await.unwrap();
    conn.query(
        "SELECT issue_number, id FROM issues WHERE thread_id=$1 ORDER BY position, id",
        &[&thread],
    )
    .await
    .unwrap()
    .iter()
    .map(|row| (row.get(0), row.get(1)))
    .collect()
}

pub fn cycle_edges(graph: &Value) -> BTreeSet<(String, String, String, String, String)> {
    graph["cycles"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|cycle| cycle["edges"].as_array().into_iter().flatten())
        .map(|edge| {
            (
                edge["source"]["series_title"].as_str().unwrap().to_string(),
                edge["source"]["issue_number"].as_str().unwrap().to_string(),
                edge["target"]["series_title"].as_str().unwrap().to_string(),
                edge["target"]["issue_number"].as_str().unwrap().to_string(),
                edge["kind"].as_str().unwrap().to_string(),
            )
        })
        .collect()
}

pub fn bprd_list_order(ids: &BTreeMap<String, i32>) -> Vec<i32> {
    // The canonical Julix relation that matters here: #142 precedes #130.
    // Additional list entries would add their own adjacent edges; keep the
    // fixture focused on the historical conflicting edge.
    ["142", "130"].iter().map(|label| ids[*label]).collect()
}
