#![allow(clippy::unwrap_used, clippy::expect_used)]
//! DB-backed regression for the Queue series-volume label across an exact
//! issue unmap/remap (#5487).
//!
//! The Queue projection reads confirmed series metadata from
//! `thread_external_series_mappings`. A volume whose name repeats the thread
//! title used to be suppressed there, which the card renders as the
//! misleading "Volume unknown" even though the series document is present.
//! This suite drives the mounted router against the canonical disposable
//! PostgreSQL schema and hard-fails without `RUST_ROLL_TEST_DATABASE_URL`.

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
    user_id: i32,
    _guard: tokio::sync::MutexGuard<'static, ()>,
}

async fn setup(prefix: &str) -> Ctx {
    let url = comicpile_roll_service::test_support::database_url().await;
    let state = Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some("synthetic-queue-volume-label-secret".into()),
            "RUST_ROLL_POOL_SIZE" => Some("3".into()),
            // Fixture-only budget (cf. #7068): register runs a debug-build
            // bcrypt hash inside the request budget, which can exceed the
            // production timeouts under CI parallel load.
            "RUST_ROLL_POOL_TIMEOUT_MS" => Some("10000".into()),
            "RUST_ROLL_REQUEST_TIMEOUT_MS" => Some("30000".into()),
            _ => None,
        })
        .unwrap(),
    ));
    let guard = comicpile_roll_service::test_support::reset_for_test(&state).await;
    let username = format!("{prefix}-{}-{}", std::process::id(), unique_suffix());
    let (token, csrf, user_id) = register_user(&state, &username).await;
    Ctx {
        state,
        token,
        csrf,
        user_id,
        _guard: guard,
    }
}

async fn register_user(state: &Arc<AppState>, username: &str) -> (String, String, i32) {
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
        .unwrap_or_else(|| panic!("csrf cookie missing (status {status})"))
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

fn request(
    method: &str,
    path: &str,
    token: &str,
    csrf: &str,
    body: Option<Value>,
) -> Request<Body> {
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
    let response = router(ctx.state.clone())
        .oneshot(request(method, path, &ctx.token, &ctx.csrf, body))
        .await
        .unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 256 * 1024).await.unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, body)
}

async fn queue_row(ctx: &Ctx, title: &str) -> Value {
    let (status, body) = call(ctx, "GET", "/api/v2/threads", None).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    body["threads"]
        .as_array()
        .unwrap()
        .iter()
        .find(|thread| thread["title"] == title)
        .unwrap_or_else(|| panic!("thread {title} missing from queue: {body:?}"))
        .clone()
}

/// Seed the reported Superman fixture: a confirmed series mapping whose
/// volume name equals the thread title, plus one exact confirmed issue with a
/// cover. No provider key is configured, so no background hydration runs.
async fn seed_fixture(ctx: &Ctx) -> i32 {
    let client = ctx.state.pool.get().await.unwrap();
    let thread_id: i32 = client
        .query_one(
            "INSERT INTO threads (user_id, title, issues_remaining, queue_position,
                                  status, manual_creator_credits, is_test, is_blocked,
                                  queue_position_is_manual, created_at)
             VALUES ($1, 'Superman', 1, 1, 'active',
                     '[{\"name\":\"Clark Kent\",\"role\":\"writer\"}]'::json,
                     false, false, false, NOW()) RETURNING id",
            &[&ctx.user_id],
        )
        .await
        .unwrap()
        .get(0);
    let issue_id: i32 = client
        .query_one(
            "INSERT INTO issues (thread_id, issue_number, status, position, created_at)
             VALUES ($1, '4', 'unread', 1, NOW()) RETURNING id",
            &[&thread_id],
        )
        .await
        .unwrap()
        .get(0);
    client
        .execute(
            "UPDATE threads SET next_unread_issue_id = $1, reading_progress = 'in_progress'
             WHERE id = $2",
            &[&issue_id, &thread_id],
        )
        .await
        .unwrap();
    // The confirmed series document is the source of the Queue year/volume/
    // publisher label. Its volume name deliberately repeats the thread title.
    // Confidence stays inside the table's 0..1 check constraint.
    let series_identity: i32 = client
        .query_one(
            "INSERT INTO external_identities
                (provider, entity_type, external_id, metadata_json, created_at, updated_at)
             VALUES ('comicvine', 'series', '4050-superman',
                     '{\"start_year\":2023,\"volume\":{\"name\":\"Superman\"},\"publisher\":{\"name\":\"DC Comics\"}}'::json,
                     NOW(), NOW()) RETURNING id",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    client
        .execute(
            "INSERT INTO thread_external_series_mappings
                (thread_id, external_identity_id, status, evidence_source, confidence,
                 created_at, updated_at)
             VALUES ($1, $2, 'confirmed', 'comicvine_series_import', 0.8, NOW(), NOW())",
            &[&thread_id, &series_identity],
        )
        .await
        .unwrap();
    let issue_identity: i32 = client
        .query_one(
            "INSERT INTO external_identities
                (provider, entity_type, external_id, metadata_json, created_at, updated_at)
             VALUES ('comicvine', 'issue', '4',
                     '{\"issue_number\":\"4\",\"volume\":{\"name\":\"Superman\"},\"image\":{\"original_url\":\"https://cv.example/superman-4.jpg\"}}'::json,
                     NOW(), NOW()) RETURNING id",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    client
        .execute(
            "INSERT INTO issue_external_identity_mappings
                (issue_id, external_identity_id, status, evidence_source, confidence,
                 evidence_json, created_at, updated_at)
             VALUES ($1, $2, 'confirmed', 'user_confirmed', 1.0, '{}'::json, NOW(), NOW())",
            &[&issue_id, &issue_identity],
        )
        .await
        .unwrap();
    drop(client);
    issue_id
}

fn assert_superman_label(row: &Value) {
    let metadata = &row["series_metadata"];
    assert_eq!(metadata["year"], json!(2023), "{row:?}");
    assert_eq!(metadata["volume"], json!("Superman"), "{row:?}");
    assert_eq!(metadata["publisher"], json!("DC Comics"), "{row:?}");
    assert_eq!(
        row["manual_creator_credits"],
        json!([{"name": "Clark Kent", "role": "writer"}]),
        "{row:?}"
    );
}

#[tokio::test]
async fn queue_volume_label_survives_exact_issue_unmap_and_remap() {
    let ctx = setup("queue-volume-remap").await;
    let issue_id = seed_fixture(&ctx).await;
    let cover = "https://cv.example/superman-4.jpg";

    // Before the unmap the row must report the confirmed volume, not a
    // misleading "Volume unknown".
    let before = queue_row(&ctx, "Superman").await;
    assert_superman_label(&before);
    assert_eq!(before["series_cover_image_url"], json!(cover), "{before:?}");

    // Remove the exact issue mapping the way the UI does.
    let path = format!("/api/v2/comicvine/issues/{issue_id}/identity");
    let (status, body) = call(&ctx, "DELETE", &path, None).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["has_confirmed_identity"], false, "{body:?}");
    let after_unmap = queue_row(&ctx, "Superman").await;
    // The series label must not depend on the issue mapping. Only the derived
    // cover loses its source while the exact issue is unmapped.
    assert_superman_label(&after_unmap);
    assert_eq!(
        after_unmap["series_metadata"], before["series_metadata"],
        "unmap must not change confirmed series metadata"
    );
    assert!(
        after_unmap["series_cover_image_url"].is_null(),
        "{after_unmap:?}"
    );

    // Re-add it through the same confirm route the Find ComicVine Match dialog
    // uses. The Queue label, cover, credits and series identity all return.
    let confirm = format!("{path}:confirm");
    let (status, body) = call(
        &ctx,
        "POST",
        &confirm,
        Some(json!({"comicvine_issue_id": 4})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["has_confirmed_identity"], true, "{body:?}");
    assert_eq!(body["comicvine_issue_id"], "4", "{body:?}");
    let after_remap = queue_row(&ctx, "Superman").await;
    assert_superman_label(&after_remap);
    assert_eq!(
        after_remap["series_cover_image_url"],
        json!(cover),
        "{after_remap:?}"
    );

    // A second read is the reload/cache-invalidation boundary: the projection
    // is derived from the same confirmed series row every time.
    let reloaded = queue_row(&ctx, "Superman").await;
    assert_eq!(after_remap["series_metadata"], reloaded["series_metadata"]);
    assert_eq!(
        after_remap["series_cover_image_url"],
        reloaded["series_cover_image_url"]
    );
}

#[tokio::test]
async fn queue_volume_label_prefers_a_specific_alias_over_the_title() {
    let ctx = setup("queue-volume-alias").await;
    let issue_id = seed_fixture(&ctx).await;
    let cover = "https://cv.example/superman-4.jpg";

    // A second confirmed series document with a more specific volume name and
    // higher confidence must win deterministically from the same set-based
    // projection, independent of any issue mapping state.
    let client = ctx.state.pool.get().await.unwrap();
    let identity: i32 = client
        .query_one(
            "INSERT INTO external_identities
                (provider, entity_type, external_id, metadata_json, created_at, updated_at)
             VALUES ('comicvine', 'series', '4050-superman-2023',
                     '{\"start_year\":2023,\"volume_name\":\"Superman Vol. 5\",\"publisher\":{\"name\":\"DC Comics\"}}'::json,
                     NOW(), NOW()) RETURNING id",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    let thread_id: i32 = client
        .query_one("SELECT thread_id FROM issues WHERE id = $1", &[&issue_id])
        .await
        .unwrap()
        .get(0);
    client
        .execute(
            "INSERT INTO thread_external_series_mappings
                (thread_id, external_identity_id, status, evidence_source, confidence,
                 created_at, updated_at)
             VALUES ($1, $2, 'confirmed', 'comicvine_series_import', 0.9, NOW(), NOW())",
            &[&thread_id, &identity],
        )
        .await
        .unwrap();
    drop(client);

    let row = queue_row(&ctx, "Superman").await;
    assert_eq!(
        row["series_metadata"]["volume"],
        json!("Superman Vol. 5"),
        "{row:?}"
    );
    assert_eq!(row["series_metadata"]["year"], json!(2023), "{row:?}");
    assert_eq!(
        row["series_metadata"]["publisher"],
        json!("DC Comics"),
        "{row:?}"
    );
    assert_eq!(row["series_cover_image_url"], json!(cover), "{row:?}");
}
