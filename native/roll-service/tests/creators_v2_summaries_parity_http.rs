#![allow(clippy::unwrap_used, clippy::expect_used)]
//! PostgreSQL-backed parity coverage for the bounded creator summaries
//! aggregation (#8356): known/unknown keys, aliases, duplicate credit roles,
//! duplicate confirmed identity evidence, duplicate-copy rating precedence,
//! missing ratings, manual credits, multi-user ownership, and the 50-key
//! maximum batch. The detail endpoint still runs the old library fold, so its
//! `summary` is the live oracle for every requested key.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{config::Config, router, test_support, AppState};
use serde_json::{json, Value};
use std::sync::Arc;
use tower::ServiceExt;

fn unique_suffix() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos()
}

#[path = "creators_v2_http/support.rs"]
mod support;

use support::{register_extra_user, setup_user};

type Conn = deadpool_postgres::Object;

async fn send(state: &Arc<AppState>, request: Request<Body>) -> (StatusCode, Value) {
    let response = router(state.clone()).oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 512 * 1024).await.unwrap();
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
        .header(header::COOKIE, format!("csrf_token={csrf}"))
        .body(Body::empty())
        .unwrap()
}

async fn thread(conn: &Conn, user_id: i32, title: &str, manual: Value) -> i32 {
    let id: i32 = conn
        .query_one(
            "INSERT INTO threads (title, issues_remaining, queue_position, status, user_id) \
             VALUES ($1, 0, 1, 'active', $2) RETURNING id",
            &[&title, &user_id],
        )
        .await
        .unwrap()
        .get(0);
    let mut position: i32 = 0;
    for item in manual.as_array().into_iter().flatten() {
        let Some(name) = item.get("name").and_then(Value::as_str) else {
            continue;
        };
        let roles: Vec<Option<String>> = match item.get("roles").and_then(Value::as_array) {
            Some(roles) if !roles.is_empty() => roles
                .iter()
                .map(|role| role.as_str().map(str::to_owned))
                .collect(),
            _ => vec![None],
        };
        for role in roles {
            conn.execute(
                "INSERT INTO thread_manual_credits \
                 (thread_id, name, role, person_comicvine_id, \"position\") \
                 VALUES ($1, $2, $3, NULL, $4)",
                &[&id, &name.to_owned(), &role, &position],
            )
            .await
            .unwrap();
            position += 1;
        }
    }
    id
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

/// Insert a confirmed ComicVine issue identity and map one issue to it.
async fn credit_identity(conn: &Conn, issue_id: i32, external_id: &str, credits: Value) {
    let identity: i32 = conn
        .query_one(
            "INSERT INTO external_identities (provider, entity_type, external_id, \
             metadata_json, created_at, updated_at) \
             VALUES ('comicvine', 'issue', $1, $2, NOW(), NOW()) RETURNING id",
            &[&external_id, &json!({ "creator_credits": credits })],
        )
        .await
        .unwrap()
        .get(0);
    conn.execute(
        "INSERT INTO issue_external_identity_mappings \
         (issue_id, external_identity_id, status, created_at, updated_at) \
         VALUES ($1, $2, 'confirmed', NOW(), NOW())",
        &[&issue_id, &identity],
    )
    .await
    .unwrap();
}

async fn map_identity(conn: &Conn, issue_id: i32, external_id: &str) {
    conn.execute(
        "INSERT INTO issue_external_identity_mappings \
         (issue_id, external_identity_id, status, created_at, updated_at) \
         SELECT $1, id, 'confirmed', NOW(), NOW() \
         FROM external_identities WHERE provider = 'comicvine' \
           AND entity_type = 'issue' AND external_id = $2",
        &[&issue_id, &external_id],
    )
    .await
    .unwrap();
}

async fn rate_day(conn: &Conn, user_id: i32, thread_id: i32, issue_id: i32, rating: f64, day: i32) {
    conn.execute(
        "INSERT INTO events (type, timestamp, thread_id, issue_id, rating, user_id) \
         VALUES ('rate', TIMESTAMPTZ '2026-01-01 00:00:00+00' \
                 + make_interval(days => $5), $1, $2, $3, $4)",
        &[&thread_id, &issue_id, &rating, &user_id, &day],
    )
    .await
    .unwrap();
}

fn writer(id: i64, name: &str) -> Value {
    json!({"id": id, "name": name, "role": "writer"})
}

/// Rich owner-A library. Creator 100 has a multi-role/duplicate-mapping issue,
/// a cover-only rated issue, an alias on a later issue, two confirmed copies
/// of one comic whose canonical rating must beat a newer duplicate rating,
/// and a manual thread. Creator 200 shares the first issue.
async fn seed_owner_a(conn: &Conn, user_id: i32) -> i32 {
    let alpha = thread(conn, user_id, "Alpha", json!([])).await;
    let a1 = issue(conn, alpha, "1", 1, "read").await;
    credit_identity(
        conn,
        a1,
        "4000-810001",
        json!([
            {"id": 100, "name": "Writer One", "role": "writer, penciller, Cover Artist"},
            {"id": 200, "name": "Artist Two", "role": "artist"}
        ]),
    )
    .await;
    // A second confirmed mapping with a duplicate writer role must not fan out
    // or double-count the same physical comic.
    credit_identity(conn, a1, "4000-810002", json!([writer(100, "Writer One")])).await;
    rate_day(conn, user_id, alpha, a1, 4.5, 1).await;

    let a2 = issue(conn, alpha, "2", 2, "read").await;
    credit_identity(conn, a2, "4000-810003", json!([writer(100, "Writer One")])).await;
    let a3 = issue(conn, alpha, "3", 3, "unread").await;
    credit_identity(
        conn,
        a3,
        "4000-810004",
        json!([writer(100, "Writer Alias")]),
    )
    .await;
    let a4 = issue(conn, alpha, "4", 4, "read").await;
    credit_identity(
        conn,
        a4,
        "4000-810005",
        json!([
            {"id": 100, "name": "Writer One", "role": "cover artist"},
            {"id": 200, "name": "Artist Two", "role": "cover"}
        ]),
    )
    .await;
    rate_day(conn, user_id, alpha, a4, 2.0, 2).await;

    // Two owned copies of one confirmed ComicVine issue. The canonical copy
    // (lower issue id) has the older event; the duplicate's newer 5.0 must
    // still lose to the canonical copy's own 4.0.
    let shared = json!([writer(100, "Writer One")]);
    let dup1_thread = thread(conn, user_id, "Duplicate One", json!([])).await;
    let dup1 = issue(conn, dup1_thread, "10", 1, "read").await;
    credit_identity(conn, dup1, "4000-810010", shared.clone()).await;
    rate_day(conn, user_id, dup1_thread, dup1, 4.0, 10).await;
    let dup2_thread = thread(conn, user_id, "Duplicate Two", json!([])).await;
    let dup2 = issue(conn, dup2_thread, "10", 1, "unread").await;
    credit_identity(conn, dup2, "4000-810010", shared).await;
    rate_day(conn, user_id, dup2_thread, dup2, 5.0, 20).await;

    let manual_thread = thread(
        conn,
        user_id,
        "Manual Series",
        json!([{"name": "Manual Maker", "roles": ["writer", "Cover Artist"]}]),
    )
    .await;
    let m1 = issue(conn, manual_thread, "1", 1, "read").await;
    issue(conn, manual_thread, "2", 2, "read").await;
    rate_day(conn, user_id, manual_thread, m1, 3.5, 3).await;

    // Give the manual key a stable lookup through the list endpoint.
    manual_thread
}

#[tokio::test]
async fn summaries_match_the_detail_fold_across_credit_and_rating_shapes() {
    let (state, token, csrf, user_id, _guard) = setup_user("crv2-sum-parity").await;
    let (_token_b, _csrf_b, user_b) = register_extra_user(&state, "crv2-sum-parity-b").await;
    let conn = state.pool.get().await.unwrap();
    let manual_thread = seed_owner_a(&conn, user_id).await;
    assert!(manual_thread > 0);

    let (status, list) = send(&state, get("/api/v2/creators", &token, &csrf)).await;
    assert_eq!(status, StatusCode::OK, "{list:?}");
    let manual_key = list["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["display_name"] == "Manual Maker")
        .expect("manual creator listed")["canonical_creator_key"]
        .as_str()
        .unwrap()
        .to_string();

    let keys = format!("creator:100,creator:200,{manual_key},creator:999999");
    let (status, summaries) = send(
        &state,
        get(
            &format!("/api/v2/creators/summaries?keys={keys}"),
            &token,
            &csrf,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{summaries:?}");
    assert!(
        summaries["summaries"].get("creator:999999").is_none(),
        "unknown key must be omitted: {summaries:?}"
    );

    let one = &summaries["summaries"]["creator:100"];
    assert_eq!(one["display_name"], "Writer One");
    assert_eq!(
        one["normalized_roles"],
        json!(["cover", "penciler", "writer"])
    );
    assert_eq!(one["ratings_count"], 2, "{one:?}");
    assert_eq!(one["average_rating"], 4.25, "{one:?}");
    assert_eq!(one["read_unrated_count"], 1, "{one:?}");
    assert_eq!(one["upcoming_count"], 1, "{one:?}");

    let two = &summaries["summaries"]["creator:200"];
    assert_eq!(two["display_name"], "Artist Two");
    assert_eq!(two["normalized_roles"], json!(["artist", "cover"]));
    assert_eq!(two["ratings_count"], 1, "{two:?}");
    assert_eq!(two["average_rating"], 4.5, "{two:?}");

    let manual = &summaries["summaries"][&manual_key];
    assert_eq!(manual["display_name"], "Manual Maker");
    assert_eq!(manual["normalized_roles"], json!(["cover", "writer"]));
    assert_eq!(manual["ratings_count"], 1, "{manual:?}");
    assert_eq!(manual["average_rating"], 3.5, "{manual:?}");
    assert_eq!(manual["read_unrated_count"], 1, "{manual:?}");

    for key in ["creator:100", "creator:200", manual_key.as_str()] {
        let (status, detail) = send(
            &state,
            get(&format!("/api/v2/creators/{key}"), &token, &csrf),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{key}: {detail:?}");
        assert_eq!(
            summaries["summaries"][key], detail["summary"],
            "summary parity for {key}"
        );
        assert_eq!(summaries["coverage"], detail["coverage"], "{key}");
    }

    // A second reader rated the same creator privately. Their own summary and
    // detail agree; the first reader's response is untouched.
    let shared = conn
        .query_one(
            "INSERT INTO threads (title, issues_remaining, queue_position, status, user_id) \
             VALUES ('Reader B Series', 0, 1, 'active', $1) RETURNING id",
            &[&user_b],
        )
        .await
        .unwrap()
        .get::<_, i32>(0);
    let b_issue = issue(&conn, shared, "1", 1, "read").await;
    map_identity(&conn, b_issue, "4000-810010").await;
    rate_day(&conn, user_b, shared, b_issue, 1.0, 1).await;
    drop(conn);

    let (status, b_summaries) = send(
        &state,
        get(
            &format!("/api/v2/creators/summaries?keys=creator:100,creator:200,{manual_key}"),
            &_token_b,
            &_csrf_b,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{b_summaries:?}");
    let b_one = &b_summaries["summaries"]["creator:100"];
    assert_eq!(b_one["ratings_count"], 1, "{b_one:?}");
    assert_eq!(b_one["average_rating"], 1.0, "{b_one:?}");
    assert!(
        b_summaries["summaries"].get("creator:200").is_none(),
        "reader B owns no creator 200 credit: {b_summaries:?}"
    );
    assert!(
        b_summaries["summaries"].get(&manual_key).is_none(),
        "reader B owns no manual credit: {b_summaries:?}"
    );
    let (status, b_detail) = send(
        &state,
        get("/api/v2/creators/creator:100", &_token_b, &_csrf_b),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{b_detail:?}");
    assert_eq!(b_summaries["summaries"]["creator:100"], b_detail["summary"]);

    let (status, a_after) = send(
        &state,
        get(
            &format!("/api/v2/creators/summaries?keys={keys}"),
            &token,
            &csrf,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{a_after:?}");
    assert_eq!(a_after["summaries"], summaries["summaries"]);
}

#[tokio::test]
async fn summaries_accept_fifty_keys_and_reject_fifty_one() {
    let (state, token, csrf, user_id, _guard) = setup_user("crv2-sum-batch").await;
    let conn = state.pool.get().await.unwrap();
    let batch_thread = thread(&conn, user_id, "Batch Series", json!([])).await;
    let batch_issue = issue(&conn, batch_thread, "1", 1, "read").await;
    let credits: Vec<Value> = (0..50)
        .map(|offset| {
            json!({
                "id": 1000 + offset,
                "name": format!("Batch Maker {offset}"),
                "role": "writer"
            })
        })
        .collect();
    credit_identity(&conn, batch_issue, "4000-830001", Value::Array(credits)).await;
    rate_day(&conn, user_id, batch_thread, batch_issue, 4.0, 1).await;
    drop(conn);

    let keys: Vec<String> = (0..50)
        .map(|offset| format!("creator:{}", 1000 + offset))
        .collect();
    let joined = keys.join(",");
    let (status, summaries) = send(
        &state,
        get(
            &format!("/api/v2/creators/summaries?keys={joined}"),
            &token,
            &csrf,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{summaries:?}");
    assert_eq!(
        summaries["summaries"].as_object().unwrap().len(),
        50,
        "{summaries:?}"
    );
    for key in &keys {
        let (status, detail) = send(
            &state,
            get(&format!("/api/v2/creators/{key}"), &token, &csrf),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{key}: {detail:?}");
        assert_eq!(
            summaries["summaries"][key.as_str()],
            detail["summary"],
            "batch parity for {key}"
        );
    }
    let (status, detail) = send(&state, get("/api/v2/creators/creator:1000", &token, &csrf)).await;
    assert_eq!(status, StatusCode::OK, "{detail:?}");
    assert_eq!(summaries["coverage"], detail["coverage"]);

    let too_many = format!("{joined},creator:1050");
    let (status, _) = send(
        &state,
        get(
            &format!("/api/v2/creators/summaries?keys={too_many}"),
            &token,
            &csrf,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}
