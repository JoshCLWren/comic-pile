#![allow(clippy::unwrap_used, clippy::expect_used)]
//! HTTP round-trip proof for manual creator credits through the typed
//! `thread_manual_credits` table (#7586).
//!
//! Writers write only the typed table, and every reader reads it. The legacy
//! JSON column keeps its `[]` default until its drop step (#7776). These tests drive the mounted router against the canonical
//! disposable PostgreSQL schema and hard-fail without
//! `RUST_ROLL_TEST_DATABASE_URL`.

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

struct Ctx {
    state: Arc<AppState>,
    token: String,
    csrf: String,
    _guard: tokio::sync::MutexGuard<'static, ()>,
}

async fn setup(prefix: &str) -> Ctx {
    let url = comicpile_roll_service::test_support::database_url().await;
    let state = Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some("synthetic-manual-credits-secret".into()),
            "RUST_ROLL_POOL_SIZE" => Some("2".into()),
            "RUST_ROLL_POOL_TIMEOUT_MS" => Some("10000".into()),
            "RUST_ROLL_REQUEST_TIMEOUT_MS" => Some("30000".into()),
            _ => None,
        })
        .unwrap(),
    ));
    let guard = comicpile_roll_service::test_support::reset_for_test(&state).await;
    let username = format!("{prefix}-{}-{}", std::process::id(), unique_suffix());
    let (token, csrf, _user_id) =
        comicpile_roll_service::test_support::seeded_user::seed_user(&state, &username).await;
    Ctx {
        state,
        token,
        csrf,
        _guard: guard,
    }
}

fn authed(method: &str, path: &str, token: &str, csrf: &str, body: Option<Value>) -> Request<Body> {
    let builder = Request::builder()
        .method(method)
        .uri(path)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header("x-csrf-token", csrf)
        .header(header::COOKIE, format!("csrf_token={csrf}"));
    match body {
        Some(body) => builder
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .unwrap(),
        None => builder.body(Body::empty()).unwrap(),
    }
}

async fn call(ctx: &Ctx, method: &str, path: &str, body: Option<Value>) -> (StatusCode, Value) {
    let request = authed(method, path, &ctx.token, &ctx.csrf, body);
    let response = router(ctx.state.clone()).oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 256 * 1024).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

async fn typed_rows(
    conn: &deadpool_postgres::Object,
    thread_id: i32,
) -> Vec<(String, Option<String>, i32)> {
    conn.query(
        "SELECT name, role, \"position\" FROM thread_manual_credits \
         WHERE thread_id = $1 ORDER BY \"position\"",
        &[&thread_id],
    )
    .await
    .unwrap()
    .iter()
    .map(|row| (row.get(0), row.get(1), row.get(2)))
    .collect()
}

/// The legacy `threads.manual_creator_credits` column. No writer sets it
/// (#7776), so it keeps its `[]` default.
async fn legacy_json(conn: &deadpool_postgres::Object, thread_id: i32) -> Value {
    conn.query_one(
        "SELECT manual_creator_credits FROM threads WHERE id = $1",
        &[&thread_id],
    )
    .await
    .unwrap()
    .get(0)
}

#[tokio::test]
async fn manual_credits_round_trip_through_the_typed_table() {
    let ctx = setup("mcmanual").await;
    let expected_created = json!([
        {"name": "Alan Moore", "roles": ["Writer", "Artist"]},
        {"name": "Dave Gibbons", "roles": []}
    ]);
    let (status, body) = call(
        &ctx,
        "POST",
        "/api/v2/threads",
        Some(json!({
            "title": "Typed Credits",
            "issues_remaining": 3,
            "manual_creator_credits": [
                {"name": "  Alan   Moore ", "roles": ["Writer", "Artist", "Writer"]},
                {"name": "Dave Gibbons"}
            ]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body:?}");
    let id = body["id"].as_i64().unwrap() as i32;
    assert_eq!(body["manual_creator_credits"], expected_created);

    {
        let conn = ctx.state.pool.get().await.unwrap();
        assert_eq!(
            legacy_json(&conn, id).await,
            json!([]),
            "create must not write the legacy JSON column"
        );
        assert_eq!(
            typed_rows(&conn, id).await,
            vec![
                ("Alan Moore".to_string(), Some("Writer".to_string()), 0),
                ("Alan Moore".to_string(), Some("Artist".to_string()), 1),
                ("Dave Gibbons".to_string(), None, 2),
            ]
        );
    }

    // Editing manual credits replaces the typed rows only.
    let path = format!("/api/v2/threads/{id}");
    let expected_patched = json!([
        {"name": "New Writer", "roles": ["Colorist", "Letterer"]}
    ]);
    let (status, patched) = call(
        &ctx,
        "PATCH",
        &path,
        Some(json!({
            "manual_creator_credits": [
                {"name": "New Writer", "roles": ["Colorist", "Letterer"]}
            ]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{patched:?}");
    assert_eq!(patched["manual_creator_credits"], expected_patched);
    {
        let conn = ctx.state.pool.get().await.unwrap();
        assert_eq!(
            legacy_json(&conn, id).await,
            json!([]),
            "patch must not write the legacy JSON column"
        );
        assert_eq!(
            typed_rows(&conn, id).await,
            vec![
                ("New Writer".to_string(), Some("Colorist".to_string()), 0),
                ("New Writer".to_string(), Some("Letterer".to_string()), 1),
            ]
        );
    }

    // Readers read the typed table: clearing the rows makes responses empty.
    {
        let conn = ctx.state.pool.get().await.unwrap();
        conn.execute(
            "DELETE FROM thread_manual_credits WHERE thread_id = $1",
            &[&id],
        )
        .await
        .unwrap();
    }
    let (status, detail) = call(&ctx, "GET", &path, None).await;
    assert_eq!(status, StatusCode::OK, "{detail:?}");
    assert_eq!(
        detail["manual_creator_credits"],
        json!([]),
        "thread detail must read thread_manual_credits"
    );
    let (status, list) = call(&ctx, "GET", "/api/v2/threads", None).await;
    assert_eq!(status, StatusCode::OK, "{list:?}");
    let item = list["threads"]
        .as_array()
        .unwrap()
        .iter()
        .find(|thread| thread["id"] == id)
        .expect("created thread is listed");
    assert_eq!(
        item["manual_creator_credits"],
        json!([]),
        "thread list must read thread_manual_credits"
    );
}
