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

struct Ctx {
    state: Arc<AppState>,
    _guard: tokio::sync::MutexGuard<'static, ()>,
}

impl Ctx {
    async fn new() -> Self {
        let url = test_support::database_url().await;
        let state = Arc::new(test_support::test_app_state(
            Config::from_lookup(|key| match key {
                "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
                "RUST_ROLL_JWT_SECRET" => Some("synthetic-roll-tag-filters-secret".into()),
                "RUST_ROLL_POOL_SIZE" => Some("4".into()),
                // Fixture-only budget (cf. #7068): register runs a debug-build
                // bcrypt hash inside the request budget, which can exceed the
                // production timeouts under CI parallel load.
                "RUST_ROLL_POOL_TIMEOUT_MS" => Some("10000".into()),
                "RUST_ROLL_REQUEST_TIMEOUT_MS" => Some("30000".into()),
                _ => None,
            })
            .unwrap(),
        ));
        let guard = test_support::reset_for_test(&state).await;
        Self {
            state,
            _guard: guard,
        }
    }

    async fn register(&self, username: &str) -> (String, String) {
        let response = router(self.state.clone())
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
        let body: Value = serde_json::from_slice(&bytes).unwrap();
        let token = body["access_token"].as_str().unwrap().to_owned();
        (token, csrf)
    }

    async fn get_filters(&self, token: &str) -> (StatusCode, Value) {
        let response = router(self.state.clone())
            .oneshot(
                Request::builder()
                    .method("GET")
                    .uri("/api/v2/roll/tagFilters")
                    .header(header::AUTHORIZATION, format!("Bearer {token}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        json_body(response).await
    }

    async fn put_filters(&self, token: &str, csrf: &str, payload: Value) -> (StatusCode, Value) {
        let response = router(self.state.clone())
            .oneshot(
                Request::builder()
                    .method("PUT")
                    .uri("/api/v2/roll/tagFilters")
                    .header(header::AUTHORIZATION, format!("Bearer {token}"))
                    .header("x-csrf-token", csrf)
                    .header(header::COOKIE, format!("csrf_token={csrf}"))
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(payload.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        json_body(response).await
    }

    async fn user_id(&self, username: &str) -> i32 {
        let client = self.state.pool.get().await.unwrap();
        let row = client
            .query_one("SELECT id FROM users WHERE username = $1", &[&username])
            .await
            .unwrap();
        row.get(0)
    }

    async fn insert_global_tag(&self, name: &str) -> i32 {
        let client = self.state.pool.get().await.unwrap();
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

    async fn insert_private_tag(&self, owner_id: i32, name: &str) -> i32 {
        let client = self.state.pool.get().await.unwrap();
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
}

async fn json_body(response: axum::response::Response) -> (StatusCode, Value) {
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap_or(json!({}));
    (status, body)
}

#[tokio::test]
async fn round_trips_include_any_all_and_exclude_sets() {
    let ctx = Ctx::new().await;
    let username = format!("rtf-{}", std::process::id());
    let (token, csrf) = ctx.register(&username).await;
    let uid = ctx.user_id(&username).await;
    let g1 = ctx.insert_global_tag("Action").await;
    let g2 = ctx.insert_global_tag("Drama").await;
    let p1 = ctx.insert_private_tag(uid, "Mine").await;

    let (status, body) = ctx.get_filters(&token).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["active"], false);
    assert_eq!(body["include_mode"], "any");
    assert_eq!(body["include_tags"].as_array().unwrap().len(), 0);
    assert_eq!(body["exclude_tags"].as_array().unwrap().len(), 0);

    let (status, body) = ctx
        .put_filters(
            &token,
            &csrf,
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

    let (status, body) = ctx.get_filters(&token).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["active"], true);
    assert_eq!(body["include_mode"], "all");

    let (status, body) = ctx
        .put_filters(
            &token,
            &csrf,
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
async fn concurrent_writes_serialize_to_one_complete_setting() {
    let ctx = Ctx::new().await;
    let username = format!("rtf-conc-{}", std::process::id());
    let (token, csrf) = ctx.register(&username).await;
    let g1 = ctx.insert_global_tag("Action").await;
    let g2 = ctx.insert_global_tag("Drama").await;

    let first = ctx.put_filters(
        &token,
        &csrf,
        json!({ "include_mode": "all", "include_tag_ids": [g1], "exclude_tag_ids": [g2] }),
    );
    let second = ctx.put_filters(
        &token,
        &csrf,
        json!({ "include_mode": "any", "include_tag_ids": [g2], "exclude_tag_ids": [g1] }),
    );
    let ((first_status, first_body), (second_status, second_body)) = tokio::join!(first, second);
    assert_eq!(first_status, StatusCode::OK);
    assert_eq!(second_status, StatusCode::OK);

    // The row-level upsert serializes both writers; the stored setting must be
    // exactly one of the two complete requests, never a mixed pair.
    let (status, body) = ctx.get_filters(&token).await;
    assert_eq!(status, StatusCode::OK);
    let matches_first = body == first_body;
    let matches_second = body == second_body;
    assert!(
        matches_first || matches_second,
        "stored setting must equal one complete write: {body}"
    );
}

#[tokio::test]
async fn another_readers_tag_id_is_rejected_with_422() {
    let ctx = Ctx::new().await;
    let a = format!("rtf-a-{}", std::process::id());
    let b = format!("rtf-b-{}", std::process::id());
    let (token_a, csrf_a) = ctx.register(&a).await;
    let _ = ctx.register(&b).await;
    let b_id = ctx.user_id(&b).await;
    let other_private = ctx.insert_private_tag(b_id, "Secret").await;

    let (status, _body) = ctx
        .put_filters(
            &token_a,
            &csrf_a,
            json!({
                "include_mode": "any",
                "include_tag_ids": [other_private],
                "exclude_tag_ids": []
            }),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    let (status, _body) = ctx
        .put_filters(
            &token_a,
            &csrf_a,
            json!({
                "include_mode": "any",
                "include_tag_ids": [],
                "exclude_tag_ids": [other_private]
            }),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn another_reader_cannot_read_or_write_settings() {
    let ctx = Ctx::new().await;
    let a = format!("rtf-iso-a-{}", std::process::id());
    let bname = format!("rtf-iso-b-{}", std::process::id());
    let (token_a, csrf_a) = ctx.register(&a).await;
    let (token_b, csrf_b) = ctx.register(&bname).await;
    let a_id = ctx.user_id(&a).await;
    let g = ctx.insert_global_tag("Shared").await;
    let p = ctx.insert_private_tag(a_id, "PrivateA").await;

    let (status, _) = ctx
        .put_filters(
            &token_a,
            &csrf_a,
            json!({
                "include_mode": "all",
                "include_tag_ids": [g, p],
                "exclude_tag_ids": []
            }),
        )
        .await;
    assert_eq!(status, StatusCode::OK);

    // reader B has neutral settings, not reader A's
    let (status, body) = ctx.get_filters(&token_b).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["active"], false);
    assert_eq!(body["include_tags"].as_array().unwrap().len(), 0);
    assert_eq!(body["exclude_tags"].as_array().unwrap().len(), 0);

    // reader B writing does not affect reader A
    let (status, _) = ctx
        .put_filters(
            &token_b,
            &csrf_b,
            json!({ "include_mode": "any", "include_tag_ids": [g], "exclude_tag_ids": [] }),
        )
        .await;
    assert_eq!(status, StatusCode::OK);

    let (status, body) = ctx.get_filters(&token_a).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["include_mode"], "all");
    assert_eq!(body["include_tags"].as_array().unwrap().len(), 2);
}

#[tokio::test]
async fn migration_is_idempotent_on_rerun() {
    // Proves the migration applies cleanly on the schema fixture and is idempotent on rerun.
    let ctx = Ctx::new().await; // reset DB to schema fixture
    let admin_url = std::env::var("RUST_ROLL_TEST_DATABASE_URL")
        .expect("RUST_ROLL_TEST_DATABASE_URL must be set");
    let client = ctx.state.pool.get().await.unwrap();
    let db_name: String = client
        .query_one("SELECT current_database()", &[])
        .await
        .unwrap()
        .get(0);
    drop(client);
    let base = admin_url.rsplit_once('/').expect("db url has path");
    let url = format!("{}/{db_name}", base.0);
    let sql = include_str!("../../migrate/migrations/V22__roll_tag_filters.sql");
    // Drop the fixture table inside a transaction, apply the migration twice to
    // prove it creates the schema from scratch and is idempotent, then roll back
    // so the fixture remains canonical for the rest of this process.
    let script = format!("BEGIN;\nDROP TABLE IF EXISTS roll_tag_filters;\n{sql}\n{sql}\nROLLBACK;");
    let out = std::process::Command::new("psql")
        .arg(&url)
        .arg("-v")
        .arg("ON_ERROR_STOP=1")
        .arg("-c")
        .arg(script)
        .output()
        .expect("psql must be available");
    assert!(
        out.status.success(),
        "migration apply failed: {}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}
