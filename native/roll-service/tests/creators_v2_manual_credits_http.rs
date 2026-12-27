#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Creator reads must come from the typed `thread_manual_credits` table, not
//! the dual-written `threads.manual_creator_credits` JSON column (#7586).

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{config::Config, router, test_support, AppState};
use serde_json::{json, Value};
use std::sync::Arc;
use tower::ServiceExt;

async fn setup_user(
    prefix: &str,
) -> (
    Arc<AppState>,
    String,
    String,
    i32,
    tokio::sync::MutexGuard<'static, ()>,
) {
    let url = comicpile_roll_service::test_support::database_url().await;
    let state = Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some("synthetic-roll-routes-secret".into()),
            "RUST_ROLL_POOL_SIZE" => Some("2".into()),
            "RUST_ROLL_POOL_TIMEOUT_MS" => Some("10000".into()),
            "RUST_ROLL_REQUEST_TIMEOUT_MS" => Some("30000".into()),
            _ => None,
        })
        .unwrap(),
    ));
    let guard = comicpile_roll_service::test_support::reset_for_test(&state).await;
    let username = format!("{prefix}-{}-{}", std::process::id(), unique_suffix());
    let (token, csrf, user_id) =
        comicpile_roll_service::test_support::seeded_user::seed_user(&state, &username).await;
    (state, token, csrf, user_id, guard)
}

fn unique_suffix() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos()
}

async fn send(state: &Arc<AppState>, request: Request<Body>) -> (StatusCode, Value) {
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

fn get(path: &str, token: &str, csrf: &str) -> Request<Body> {
    authed("GET", path, token, csrf, None)
}

type Conn = deadpool_postgres::Object;

async fn thread(conn: &Conn, user_id: i32, title: &str, manual: Value) -> i32 {
    conn.query_one(
        "INSERT INTO threads (title, issues_remaining, queue_position, status, user_id, \
         manual_creator_credits) VALUES ($1, 0, 1, 'active', $2, $3) RETURNING id",
        &[&title, &user_id, &manual],
    )
    .await
    .unwrap()
    .get(0)
}

async fn issue(conn: &Conn, thread_id: i32, number: &str, position: i32, status: &str) -> i32 {
    conn.query_one(
        "INSERT INTO issues (thread_id, issue_number, status, created_at, position) \
         VALUES ($1, $2, $3, NOW(), $4) RETURNING id",
        &[&thread_id, &number, &status, &position],
    )
    .await
    .unwrap()
    .get(0)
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

#[tokio::test]
async fn creator_reads_come_from_thread_manual_credits_not_the_json_column() {
    let (state, token, csrf, user_id, _guard) = setup_user("crv2-manual").await;
    let conn = state.pool.get().await.unwrap();
    let thread_b = thread(
        &conn,
        user_id,
        "Series B",
        json!([{"name": "Manual Maker", "roles": ["writer"]}]),
    )
    .await;
    let b1 = issue(&conn, thread_b, "1", 1, "read").await;
    rate(&conn, user_id, thread_b, b1, 3.0).await;

    // Clearing the typed rows while the JSON column still carries the credits
    // removes the manual creator from the creator list.
    conn.execute(
        "DELETE FROM thread_manual_credits WHERE thread_id = $1",
        &[&thread_b],
    )
    .await
    .unwrap();
    drop(conn);
    let (status, list) = send(&state, get("/api/v2/creators", &token, &csrf)).await;
    assert_eq!(status, StatusCode::OK, "{list:?}");
    assert_eq!(
        list["total"], 0,
        "manual credits must come from thread_manual_credits: {list:?}"
    );

    // A typed row alone (the JSON column is empty) is visible to creators.
    let conn = state.pool.get().await.unwrap();
    conn.execute(
        "UPDATE threads SET manual_creator_credits = '[]'::json WHERE id = $1",
        &[&thread_b],
    )
    .await
    .unwrap();
    conn.execute(
        "INSERT INTO thread_manual_credits (thread_id, name, role, \"position\") \
         VALUES ($1, 'Typed Only', 'writer', 0)",
        &[&thread_b],
    )
    .await
    .unwrap();
    drop(conn);
    let (status, list) = send(&state, get("/api/v2/creators", &token, &csrf)).await;
    assert_eq!(status, StatusCode::OK, "{list:?}");
    assert_eq!(list["total"], 1, "typed manual credit is listed: {list:?}");
    let key = list["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["display_name"] == "Typed Only")
        .expect("Typed Only creator listed")["canonical_creator_key"]
        .as_str()
        .unwrap()
        .to_string();

    // The scoped read (candidate threads + SQL coverage) agrees.
    let (status, summaries) = send(
        &state,
        get(
            &format!("/api/v2/creators/summaries?keys={key}"),
            &token,
            &csrf,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{summaries:?}");
    assert_eq!(summaries["summaries"][&key]["average_rating"], 3.0);
}
