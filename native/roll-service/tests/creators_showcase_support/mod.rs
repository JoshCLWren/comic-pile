#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Shared harness for the DB-backed creator showcase HTTP tests (#6513).
//!
//! Every showcase test needs the same authenticated session, request
//! builders and seeded thread/issue rows, so those helpers live here once.
//! Requires `RUST_ROLL_TEST_DATABASE_URL`.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{config::Config, router, test_support, AppState};
use serde_json::{json, Value};
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};
use tower::ServiceExt;

static NEXT_TEST_CLIENT: AtomicUsize = AtomicUsize::new(1);

pub type Conn = deadpool_postgres::Object;

pub fn unique_suffix() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos()
}

pub async fn setup_user(
    prefix: &str,
) -> (
    Arc<AppState>,
    String,
    String,
    i32,
    tokio::sync::MutexGuard<'static, ()>,
) {
    let url = test_support::database_url().await;
    let state = Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some("synthetic-roll-routes-secret".into()),
            "RUST_ROLL_POOL_SIZE" => Some("2".into()),
            _ => None,
        })
        .unwrap(),
    ));
    let guard = test_support::reset_for_test(&state).await;
    let username = format!("{prefix}-{}-{}", std::process::id(), unique_suffix());
    let (token, csrf, user_id) = register_user(&state, &username).await;
    (state, token, csrf, user_id, guard)
}

pub async fn register_user(state: &Arc<AppState>, username: &str) -> (String, String, i32) {
    let response = router(state.clone())
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v2/auth/register")
                .header(
                    "x-forwarded-for",
                    format!(
                        "2001:db8::{:x}",
                        NEXT_TEST_CLIENT.fetch_add(1, Ordering::Relaxed)
                    ),
                )
                .header(header::CONTENT_TYPE, "application/json")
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
    let csrf = response
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|cookie| cookie.to_str().ok())
        .find_map(|cookie| cookie.strip_prefix("csrf_token="))
        .and_then(|cookie| cookie.split(';').next())
        .expect("csrf cookie")
        .to_owned();
    let bytes = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let token = body["access_token"].as_str().unwrap().to_owned();
    let user_id: i32 = state
        .pool
        .get()
        .await
        .unwrap()
        .query_one("SELECT id FROM users WHERE username = $1", &[&username])
        .await
        .unwrap()
        .get(0);
    (token, csrf, user_id)
}

pub async fn send(state: &Arc<AppState>, request: Request<Body>) -> (StatusCode, Value) {
    let response = router(state.clone()).oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

fn authed(method: &str, path: &str, token: &str, csrf: &str, body: Option<Value>) -> Request<Body> {
    let builder = Request::builder()
        .method(method)
        .uri(path)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header("x-csrf-token", csrf)
        .header(header::COOKIE, format!("csrf_token={csrf}"));
    if let Some(body) = body {
        builder
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .unwrap()
    } else {
        builder.body(Body::empty()).unwrap()
    }
}

pub fn get(path: &str, token: &str, csrf: &str) -> Request<Body> {
    authed("GET", path, token, csrf, None)
}

pub fn unauthed(path: &str) -> Request<Body> {
    Request::builder()
        .method("GET")
        .uri(path)
        .body(Body::empty())
        .unwrap()
}

pub async fn thread(conn: &Conn, user_id: i32, title: &str) -> i32 {
    conn.query_one(
        "INSERT INTO threads (title, issues_remaining, queue_position, status, user_id, \
         manual_creator_credits) VALUES ($1, 0, 1, 'active', $2, '[]'::json) RETURNING id",
        &[&title, &user_id],
    )
    .await
    .unwrap()
    .get(0)
}

pub async fn issue(conn: &Conn, thread_id: i32, number: &str, position: i32, status: &str) -> i32 {
    conn.query_one(
        "INSERT INTO issues (thread_id, issue_number, status, created_at, position) \
         VALUES ($1, $2, $3, NOW(), $4) RETURNING id",
        &[&thread_id, &number, &status, &position],
    )
    .await
    .unwrap()
    .get(0)
}

pub async fn credit_identity(
    conn: &Conn,
    issue_id: i32,
    external_id: &str,
    credits: Value,
    cover: Option<&str>,
) {
    let metadata = match cover {
        Some(cover) => json!({"creator_credits": credits, "image": {"medium_url": cover}}),
        None => json!({"creator_credits": credits}),
    };
    let identity: i32 = conn
        .query_one(
            "INSERT INTO external_identities (provider, entity_type, external_id, metadata_json, \
             created_at, updated_at) VALUES ('comicvine', 'issue', $1, $2, NOW(), NOW()) RETURNING id",
            &[&external_id, &metadata],
        )
        .await
        .unwrap()
        .get(0);
    conn.execute(
        "INSERT INTO issue_external_identity_mappings (issue_id, external_identity_id, status, \
         created_at, updated_at, evidence_json) VALUES ($1, $2, 'confirmed', NOW(), NOW(), '{}'::json)",
        &[&issue_id, &identity],
    )
    .await
    .unwrap();
}

pub async fn rate(conn: &Conn, user_id: i32, thread_id: i32, issue_id: i32, rating: f64) {
    conn.execute(
        "INSERT INTO events (type, timestamp, thread_id, issue_id, rating, user_id) \
         VALUES ('rate', NOW(), $1, $2, $3, $4)",
        &[&thread_id, &issue_id, &rating, &user_id],
    )
    .await
    .unwrap();
}

pub fn writer(id: i64, name: &str) -> Value {
    json!({"id": id, "name": name, "role": "writer"})
}

pub fn cover(id: i64, name: &str) -> Value {
    json!({"id": id, "name": name, "role": "cover"})
}

/// Seed `creator_id` with `count` rated writer issues, ratings descending
/// from `top_rating`, each with a distinct stored cover.
pub async fn seed_rated_creator(
    conn: &Conn,
    user_id: i32,
    creator_id: i64,
    name: &str,
    count: usize,
    top_rating: f64,
) -> Vec<i32> {
    let thread_id = thread(conn, user_id, &format!("Series {creator_id}")).await;
    let mut ids = Vec::new();
    for index in 0..count {
        let number = (index + 1).to_string();
        let issue_id = issue(conn, thread_id, &number, index as i32 + 1, "read").await;
        credit_identity(
            conn,
            issue_id,
            &format!("cv-{creator_id}-{index}"),
            json!([writer(creator_id, name)]),
            Some(&format!("https://cdn.test/{creator_id}-{index}.jpg")),
        )
        .await;
        rate(
            conn,
            user_id,
            thread_id,
            issue_id,
            top_rating - index as f64 * 0.1,
        )
        .await;
        ids.push(issue_id);
    }
    ids
}

/// Seed several creators with `count` rated issues each; the covers of
/// creators 300/301 (index 0) and creator 302 (indices 0/1) are shared.
pub async fn seed_showcase_batch(conn: &Conn, user_id: i32, creator_ids: &[i64], count: usize) {
    for creator_id in creator_ids {
        let thread_id = thread(conn, user_id, &format!("Series {creator_id}")).await;
        for index in 0..count {
            let issue_id = issue(
                conn,
                thread_id,
                &(index + 1).to_string(),
                index as i32 + 1,
                "read",
            )
            .await;
            let cover = match (creator_id, index) {
                (300, 0) | (301, 0) => "https://cdn.test/shared.jpg".to_string(),
                (302, 0) | (302, 1) => "https://cdn.test/dup302.jpg".to_string(),
                _ => format!("https://cdn.test/{creator_id}-{index}.jpg"),
            };
            credit_identity(
                conn,
                issue_id,
                &format!("cv-{creator_id}-{index}"),
                json!([writer(*creator_id, &format!("Creator {creator_id}"))]),
                Some(&cover),
            )
            .await;
            rate(conn, user_id, thread_id, issue_id, 5.0 - index as f64 * 0.1).await;
        }
    }
}
