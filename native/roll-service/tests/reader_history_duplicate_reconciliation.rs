#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Duplicate reconciliation and its undo retain exact historical identity
//! (#6743) on top of the existing merge behavior (#4653).
//!
//! Exercises the mounted router against the canonical disposable PostgreSQL
//! schema. Hard-fails without `RUST_ROLL_TEST_DATABASE_URL`.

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
            "RUST_ROLL_JWT_SECRET" => Some("synthetic-duplicate-history-secret".into()),
            "RUST_ROLL_POOL_SIZE" => Some("2".into()),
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

async fn send(state: &Arc<AppState>, request: Request<Body>) -> (StatusCode, Value) {
    let response = router(state.clone()).oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 128 * 1024).await.unwrap();
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

fn authed(method: &str, path: &str, token: &str, csrf: &str, body: Option<Value>) -> Request<Body> {
    let builder = Request::builder()
        .method(method)
        .uri(path)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header("x-csrf-token", csrf)
        .header(header::COOKIE, format!("csrf_token={csrf}"));
    match body {
        Some(payload) => builder
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(payload.to_string()))
            .unwrap(),
        None => builder.body(Body::empty()).unwrap(),
    }
}

/// Story issue #3 and overall issue #100 linked by one confirmed provider
/// identity, with a real rating event on the duplicate.
async fn seed_pair(ctx: &Ctx) -> (i32, i32, i32) {
    let conn = ctx.state.pool.get().await.unwrap();
    let story_thread: i32 = conn
        .query_one(
            "INSERT INTO threads (user_id, title, issues_remaining, queue_position, status, created_at) \
             VALUES ($1, 'Story', 1, 1, 'active', NOW()) RETURNING id",
            &[&ctx.user_id],
        )
        .await
        .unwrap()
        .get(0);
    let overall_thread: i32 = conn
        .query_one(
            "INSERT INTO threads (user_id, title, issues_remaining, queue_position, status, created_at) \
             VALUES ($1, 'Overall', 1, 2, 'active', NOW()) RETURNING id",
            &[&ctx.user_id],
        )
        .await
        .unwrap()
        .get(0);
    let canonical: i32 = conn
        .query_one(
            "INSERT INTO issues (thread_id, issue_number, position, status, created_at) \
             VALUES ($1, '3', 0, 'read', '2026-01-01T00:00:00Z') RETURNING id",
            &[&story_thread],
        )
        .await
        .unwrap()
        .get(0);
    let duplicate: i32 = conn
        .query_one(
            "INSERT INTO issues (thread_id, issue_number, position, status, created_at) \
             VALUES ($1, '100', 0, 'unread', '2026-02-01T00:00:00Z') RETURNING id",
            &[&overall_thread],
        )
        .await
        .unwrap()
        .get(0);
    let identity_id: i32 = conn
        .query_one(
            "INSERT INTO external_identities (provider, entity_type, external_id, metadata_json, created_at, updated_at) \
             VALUES ('comicvine', 'issue', '777001', \
                     '{\"volume_id\":4050,\"issue_number\":\"100\",\"story_arc_number\":\"3\"}'::json, \
                     NOW(), NOW()) RETURNING id",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    conn.execute(
        "INSERT INTO issue_external_identity_mappings \
         (issue_id, external_identity_id, status, evidence_source, evidence_json, created_at, updated_at) \
         VALUES ($1, $2, 'confirmed', 'test', '{}'::json, NOW(), NOW())",
        &[&duplicate, &identity_id],
    )
    .await
    .unwrap();
    let rating_event: i32 = conn
        .query_one(
            "INSERT INTO events (type, timestamp, user_id, issue_id, rating) \
             VALUES ('rate', '2026-02-02T00:00:00Z', $1, $2, 4.0) RETURNING id",
            &[&ctx.user_id, &duplicate],
        )
        .await
        .unwrap()
        .get(0);
    (canonical, duplicate, rating_event)
}

#[tokio::test(flavor = "multi_thread")]
async fn apply_and_undo_keep_the_original_issue_association() {
    let ctx = setup("hist-dup").await;
    let (canonical, duplicate, rating_event) = seed_pair(&ctx).await;

    let (status, preview) = send(
        &ctx.state,
        authed(
            "POST",
            "/api/v2/issue-duplicate-reconciliation/preview",
            &ctx.token,
            &ctx.csrf,
            Some(json!({
                "canonical_issue_id": canonical,
                "duplicate_issue_ids": [duplicate],
            })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{preview:?}");
    let token = preview["preview_token"].as_str().unwrap().to_owned();

    let (status, applied) = send(
        &ctx.state,
        authed(
            "POST",
            "/api/v2/issue-duplicate-reconciliation/apply",
            &ctx.token,
            &ctx.csrf,
            Some(json!({
                "canonical_issue_id": canonical,
                "duplicate_issue_ids": [duplicate],
                "preview_token": token,
            })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{applied:?}");

    let conn = ctx.state.pool.get().await.unwrap();
    let moved_to: i32 = conn
        .query_one("SELECT issue_id FROM events WHERE id = $1", &[&rating_event])
        .await
        .unwrap()
        .get(0);
    assert_eq!(moved_to, canonical, "the live reference stays valid");
    let archived_origin: i32 = conn
        .query_one(
            "SELECT issue_id FROM reader_history_events \
             WHERE event_id = $1::int AND reason = 'event_issue_reassociated' \
             ORDER BY history_id LIMIT 1",
            &[&rating_event],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        archived_origin, duplicate,
        "the exact pre-merge association is retained"
    );

    let reconciliation_id: i32 = applied["undo_snapshot_id"].as_i64().unwrap() as i32;
    let (status, undone) = send(
        &ctx.state,
        authed(
            "POST",
            "/api/v2/issue-duplicate-reconciliation/undo",
            &ctx.token,
            &ctx.csrf,
            Some(json!({"reconciliation_id": reconciliation_id})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{undone:?}");
    let restored_to: i32 = conn
        .query_one("SELECT issue_id FROM events WHERE id = $1", &[&rating_event])
        .await
        .unwrap()
        .get(0);
    assert_eq!(restored_to, duplicate, "undo restores the original reference");
    let history_rows: i64 = conn
        .query_one(
            "SELECT count(*) FROM reader_history_events WHERE event_id = $1::int",
            &[&rating_event],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        history_rows, 2,
        "both the merge and its undo are auditable, with neither origin erased"
    );
}
