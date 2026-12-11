#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #6510: reader-owned persistent Roll tag filter settings.
//! Stores settings only; does not change eligibility.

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

struct Reader {
    state: Arc<AppState>,
    token: String,
    _guard: tokio::sync::MutexGuard<'static, ()>,
}

async fn reader(username: &str) -> Reader {
    let url = test_support::database_url().await;
    let state = Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some("synthetic-roll-tag-filters-secret".into()),
            "RUST_ROLL_POOL_SIZE" => Some("4".into()),
            _ => None,
        })
        .unwrap(),
    ));
    let guard = test_support::reset_for_test(&state).await;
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
    let bytes = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap();
    let token = body["access_token"].as_str().unwrap().to_owned();
    Reader {
        state,
        token,
        _guard: guard,
    }
}

async fn json_body(response: axum::response::Response) -> (StatusCode, Value) {
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap_or(json!({}));
    (status, body)
}

async fn get_filters(reader: &Reader) -> (StatusCode, Value) {
    let response = router(reader.state.clone())
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/api/v2/roll/tagFilters")
                .header(header::AUTHORIZATION, format!("Bearer {}", reader.token))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    json_body(response).await
}

async fn put_filters(reader: &Reader, payload: Value) -> (StatusCode, Value) {
    let response = router(reader.state.clone())
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri("/api/v2/roll/tagFilters")
                .header(header::AUTHORIZATION, format!("Bearer {}", reader.token))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(payload.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    json_body(response).await
}

async fn user_id(reader: &Reader, username: &str) -> i32 {
    let client = reader.state.pool.get().await.unwrap();
    let row = client
        .query_one("SELECT id FROM users WHERE username = $1", &[&username])
        .await
        .unwrap();
    row.get(0)
}

async fn insert_global_tag(reader: &Reader, name: &str) -> i32 {
    let client = reader.state.pool.get().await.unwrap();
    let normalized = name.to_lowercase();
    let row = client
        .query_one(
            "INSERT INTO tags (name, normalized_name, scope, owner_user_id, color, created_at, updated_at)
             VALUES ($1, $2, 'global', NULL, 'red', NOW(), NOW())
             RETURNING id",
            &[&name, &normalized],
        )
        .await
        .unwrap();
    row.get(0)
}

async fn insert_private_tag(reader: &Reader, owner_id: i32, name: &str) -> i32 {
    let client = reader.state.pool.get().await.unwrap();
    let normalized = name.to_lowercase();
    let row = client
        .query_one(
            "INSERT INTO tags (name, normalized_name, scope, owner_user_id, color, created_at, updated_at)
             VALUES ($1, $2, 'private', $3, 'blue', NOW(), NOW())
             RETURNING id",
            &[&name, &normalized, &owner_id],
        )
        .await
        .unwrap();
    row.get(0)
}

#[tokio::test]
async fn round_trips_include_any_all_and_exclude_sets() {
    let r = reader(&format!("rtf-{}", std::process::id())).await;
    let uid = user_id(&r, &format!("rtf-{}", std::process::id())).await;
    let g1 = insert_global_tag(&r, "Action").await;
    let g2 = insert_global_tag(&r, "Drama").await;
    let p1 = insert_private_tag(&r, uid, "Mine").await;

    let (status, body) = get_filters(&r).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["active"], false);
    assert_eq!(body["include_mode"], "any");
    assert_eq!(body["include_tags"].as_array().unwrap().len(), 0);
    assert_eq!(body["exclude_tags"].as_array().unwrap().len(), 0);

    let (status, body) = put_filters(
        &r,
        json!({
            "include_mode": "all",
            "include_tag_ids": [g1, p1],
            "exclude_tag_ids": [g2]
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["active"], true);
    assert_eq!(body["include_mode"], "all");
    let include_ids: Vec<i64> = body["include_tags"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["id"].as_i64().unwrap())
        .collect();
    assert!(include_ids.contains(&(g1 as i64)));
    assert!(include_ids.contains(&(p1 as i64)));
    let exclude_ids: Vec<i64> = body["exclude_tags"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["id"].as_i64().unwrap())
        .collect();
    assert_eq!(exclude_ids, vec![g2 as i64]);

    let (status, body) = get_filters(&r).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["active"], true);
    assert_eq!(body["include_mode"], "all");

    // switch to ANY and change sets
    let (status, body) = put_filters(
        &r,
        json!({
            "include_mode": "any",
            "include_tag_ids": [g2],
            "exclude_tag_ids": [g1, p1]
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["include_mode"], "any");
    assert_eq!(body["include_tags"][0]["id"], g2);
    let exclude_ids: Vec<i64> = body["exclude_tags"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["id"].as_i64().unwrap())
        .collect();
    assert!(exclude_ids.contains(&(g1 as i64)));
    assert!(exclude_ids.contains(&(p1 as i64)));
}

#[tokio::test]
async fn another_readers_tag_id_is_rejected_with_422() {
    let r1 = reader(&format!("rtf-a-{}", std::process::id())).await;
    let r1_id = user_id(&r1, &format!("rtf-a-{}", std::process::id())).await;
    let _ = r1_id;
    // create a second reader and a private tag owned by them
    let r2 = reader(&format!("rtf-b-{}", std::process::id())).await;
    let r2_id = user_id(&r2, &format!("rtf-b-{}", std::process::id())).await;
    let other_private = insert_private_tag(&r2, r2_id, "Secret").await;

    let (status, _body) = put_filters(
        &r1,
        json!({
            "include_mode": "any",
            "include_tag_ids": [other_private],
            "exclude_tag_ids": []
        }),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn another_reader_cannot_read_or_write_settings() {
    let r1 = reader(&format!("rtf-iso-a-{}", std::process::id())).await;
    let r1_id = user_id(&r1, &format!("rtf-iso-a-{}", std::process::id())).await;
    let g = insert_global_tag(&r1, "Shared").await;
    let p = insert_private_tag(&r1, r1_id, "PrivateA").await;

    let (status, _) = put_filters(
        &r1,
        json!({
            "include_mode": "all",
            "include_tag_ids": [g, p],
            "exclude_tag_ids": []
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    // reader 2 has neutral settings, not reader 1's
    let r2 = reader(&format!("rtf-iso-b-{}", std::process::id())).await;
    let (status, body) = get_filters(&r2).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["active"], false);
    assert_eq!(body["include_tags"].as_array().unwrap().len(), 0);
    assert_eq!(body["exclude_tags"].as_array().unwrap().len(), 0);

    // reader 2 writing does not affect reader 1
    let (status, _) = put_filters(
        &r2,
        json!({ "include_mode": "any", "include_tag_ids": [g], "exclude_tag_ids": [] }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, body) = get_filters(&r1).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["include_mode"], "all");
    assert_eq!(body["include_tags"].as_array().unwrap().len(), 2);
}

#[tokio::test]
async fn migration_is_idempotent_on_rerun() {
    let r = reader(&format!("rtf-mig-{}", std::process::id())).await;
    let client = r.state.pool.get().await.unwrap();
    let sql = include_str!("../migrate/migrations/V22__roll_tag_filters.sql");
    client.batch_execute(sql).await.expect("first apply");
    client.batch_execute(sql).await.expect("second apply");
}
