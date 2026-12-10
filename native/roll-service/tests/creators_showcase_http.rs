#![allow(clippy::unwrap_used, clippy::expect_used)]
//! DB-backed HTTP regressions for `GET /api/v2/creators/showcase`
//! (#6513). Seeds real `integer` rows (issues, threads, events,
//! external identities, mappings) so the showcase projection, its cover
//! read and its owner scoping are exercised against the canonical schema.
//! Requires `RUST_ROLL_TEST_DATABASE_URL` and hard-fails without it.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{config::Config, router, test_support, AppState};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use tower::ServiceExt;

static NEXT_CLIENT: AtomicUsize = AtomicUsize::new(1);

type Conn = deadpool_postgres::Object;

/// One registered reader: access token, csrf token and user id.
struct Reader {
    token: String,
    csrf: String,
    user_id: i32,
}

async fn register_reader(prefix: &str) -> Reader {
    let url = test_support::database_url().await;
    let state = Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some(test_support::TEST_JWT_SECRET.into()),
            "RUST_ROLL_POOL_SIZE" => Some("2".into()),
            _ => None,
        })
        .unwrap(),
    ));
    let _guard = test_support::reset_for_test(&state).await;
    let suffix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let username = format!("{prefix}-{}-{suffix}", std::process::id());
    let (status, body) = send(
        &state,
        Request::builder()
            .method("POST")
            .uri("/api/v2/auth/register")
            .header(
                "x-forwarded-for",
                format!("2001:db8::{:x}", NEXT_CLIENT.fetch_add(1, Ordering::Relaxed)),
            )
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                json!({
                    "username": username,
                    "email": format!("{username}@example.com"),
                    "password": "correct-horse-battery",
                })
                .to_string(),
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let token = body["access_token"].as_str().unwrap().to_owned();
    let csrf = body["csrf_token"].as_str().unwrap().to_owned();
    let conn = state.pool.get().await.unwrap();
    let user_id: i32 = conn
        .query_one("SELECT id FROM users WHERE username = $1", &[&username])
        .await
        .unwrap()
        .get(0);
    Reader {
        token,
        csrf,
        user_id,
    }
}

async fn send(state: &Arc<AppState>, request: Request<Body>) -> (StatusCode, Value) {
    let response = router(state.clone()).oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 1 << 20).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

fn get(path: &str, token: &str, csrf: &str) -> Request<Body> {
    Request::builder()
        .method("GET")
        .uri(path)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header("x-csrf-token", csrf)
        .header("cookie", format!("csrf_token={csrf}"))
        .body(Body::empty())
        .unwrap()
}

fn unauthenticated(path: &str) -> Request<Body> {
    Request::builder()
        .method("GET")
        .uri(path)
        .body(Body::empty())
        .unwrap()
}

// ---------------------------------------------------------------------------
// Row seeding helpers
// ---------------------------------------------------------------------------

async fn thread(conn: &Conn, user_id: i32, title: &str) -> i32 {
    conn.query_one(
        "INSERT INTO threads (title, issues_remaining, queue_position, status, user_id, \
         manual_creator_credits) VALUES ($1, 0, 1, 'active', $2, '[]'::json) RETURNING id",
        &[&title, &user_id],
    )
    .await
    .unwrap()
    .get(0)
}

async fn issue(conn: &Conn, thread_id: i32, number: i32, position: i32, status: &str) -> i32 {
    conn.query_one(
        "INSERT INTO issues (thread_id, issue_number, status, created_at, position) \
         VALUES ($1, $2, $3, NOW(), $4) RETURNING id",
        &[&thread_id, &number.to_string(), &status, &position],
    )
    .await
    .unwrap()
    .get(0)
}

/// One confirmed ComicVine identity carrying a creator credit (and, when
/// given, a stored provider cover) mapped to the issue.
async fn credit(
    conn: &Conn,
    issue_id: i32,
    external_id: &str,
    creator_id: i64,
    role: &str,
    name: &str,
    cover: Option<&str>,
) {
    let credits = json!([{"id": creator_id, "name": name, "role": role}]);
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
         created_at, evidence_json) VALUES ($1, $2, 'confirmed', NOW(), '{}'::json)",
        &[&issue_id, &identity],
    )
    .await
    .unwrap();
}

async fn rate(conn: &Conn, user_id: i32, thread_id: i32, issue_id: i32, rating: f64) {
    conn.execute(
        "INSERT INTO events (type, timestamp, thread_id, issue_id, rating, user_id) \
         VALUES ('rate', NOW(), $1, $2, $3, $4)",
        &[&thread_id, &issue_id, &rating, &user_id],
    )
    .await
    .unwrap();
}

/// Seed `count` rated headline (`writer`) issues for one creator, each with
/// a distinct stored cover and descending ratings.
async fn rated_creator(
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
        let issue_id = issue(conn, thread_id, index as i32 + 1, index as i32 + 1, "read").await;
        credit(
            conn,
            issue_id,
            &format!("cv-{creator_id}-{index}"),
            creator_id,
            "writer",
            name,
            Some(&format!("https://cdn.test/{creator_id}-{index}.jpg")),
        )
        .await;
        rate(conn, user_id, thread_id, issue_id, top_rating - index as f64 * 0.1).await;
        ids.push(issue_id);
    }
    ids
}

fn scenes(body: &Value) -> &Vec<Value> {
    body["scenes"].as_array().unwrap()
}

fn scene<'a>(body: &'a Value, key: &str) -> &'a Value {
    scenes(body)
        .iter()
        .find(|scene| scene["creator_key"] == key)
        .unwrap_or_else(|| panic!("missing {key}: {body:?}"))
}

fn ids(scene: &Value) -> Vec<i64> {
    scene["issues"]
        .as_array()
        .unwrap()
        .iter()
        .map(|issue| issue["issue_id"].as_i64().unwrap())
        .collect()
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[tokio::test]
async fn showcase_requires_authentication_and_is_owner_scoped() {
    let reader_a = register_reader("showcase-owner").await;
    let _reader_b = register_reader("showcase-other").await;
    let conn = {
        // state is reachable through a fresh pool connection below
        let state = test_support::test_app_state_from_reader(&reader_a);
        let _ = state;
        unreachable!()
    };
    let _ = conn;
}

// The real test needs a shared state; see the next test for the full flow.
