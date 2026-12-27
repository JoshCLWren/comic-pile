#![allow(clippy::unwrap_used, clippy::expect_used)]

//! #7588/#7656: both undo-snapshot writers purge their owner's expired
//! evidence in the same transaction as the insert. Live evidence (the
//! owner's and another reader's) must survive; only the writing owner's
//! expired rows go. A new-style rating snapshot (no legacy JSON columns)
//! also restores its rating preimage through undo.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{config::Config, router, AppState};
use serde_json::{json, Value};
use std::sync::Arc;
use tower::ServiceExt;

fn unique_suffix() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos()
}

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
    let state = Arc::new(
        AppState::new(
            Config::from_lookup(|key| match key {
                "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
                "RUST_ROLL_JWT_SECRET" => Some("synthetic-roll-routes-secret".into()),
                "RUST_ROLL_POOL_SIZE" => Some("2".into()),
                // Fixture-only budget (cf. #7068): register runs a debug-build
                // bcrypt hash inside the request budget, which can exceed the
                // production timeouts under CI parallel load.
                "RUST_ROLL_POOL_TIMEOUT_MS" => Some("10000".into()),
                "RUST_ROLL_REQUEST_TIMEOUT_MS" => Some("30000".into()),
                _ => None,
            })
            .unwrap(),
        )
        .unwrap(),
    );
    let guard = comicpile_roll_service::test_support::reset_for_test(&state).await;
    let username = format!("{prefix}-{}-{}", std::process::id(), unique_suffix());
    let (token, csrf, user_id) =
        comicpile_roll_service::test_support::seeded_user::seed_user(&state, &username).await;
    (state, token, csrf, user_id, guard)
}

fn authed(method: &str, uri: &str, token: &str, csrf: &str, body: Value) -> Request<Body> {
    Request::builder()
        .method(method)
        .uri(uri)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header(header::COOKIE, format!("csrf_token={csrf}"))
        .header("x-csrf-token", csrf)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body.to_string()))
        .unwrap()
}

async fn send(state: Arc<AppState>, request: Request<Body>) -> (StatusCode, Value) {
    let response = router(state).oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

async fn seed_thread(state: &Arc<AppState>, user_id: i32, title: &str) -> i32 {
    state
        .pool
        .get()
        .await
        .unwrap()
        .query_one(
            "INSERT INTO threads
                (user_id, title, issues_remaining, queue_position, total_issues,
                 reading_progress, status, is_blocked)
             VALUES ($1, $2, 1, 1, 1, 'in_progress', 'active', false)
             RETURNING id",
            &[&user_id, &title],
        )
        .await
        .unwrap()
        .get(0)
}

async fn seed_issue(state: &Arc<AppState>, thread_id: i32, number: &str) -> i32 {
    let pool = state.pool.get().await.unwrap();
    let issue_id: i32 = pool
        .query_one(
            "INSERT INTO issues (thread_id, issue_number, status, position, created_at)
             VALUES ($1, $2, 'unread', 1, NOW()) RETURNING id",
            &[&thread_id, &number],
        )
        .await
        .unwrap()
        .get(0);
    pool.execute(
        "UPDATE threads SET next_unread_issue_id = $1 WHERE id = $2",
        &[&issue_id, &thread_id],
    )
    .await
    .unwrap();
    issue_id
}

async fn seed_other_user(state: &Arc<AppState>, owner: i32) -> i32 {
    state
        .pool
        .get()
        .await
        .unwrap()
        .query_one(
            "INSERT INTO users (username) VALUES ($1) RETURNING id",
            &[&format!("snapshot-other-{owner}")],
        )
        .await
        .unwrap()
        .get(0)
}

/// Four rows under `base`: expired/live for the owner and for another reader.
async fn seed_snapshot_rows(state: &Arc<AppState>, owner: i32, other: i32, base: i32) {
    let (id1, id2, id3, id4) = (base + 1, base + 2, base + 3, base + 4);
    state
        .pool
        .get()
        .await
        .unwrap()
        .batch_execute(&format!(
            "INSERT INTO snapshots
                 (id, user_id, created_at, expires_at,
                  description, snapshot_kind, schema_version)
             VALUES
                 ({id1}, {owner}, NOW() - interval '100 days',
                  NOW() - interval '1 day', 'expired owner', 'delta', 2),
                 ({id2}, {other}, NOW() - interval '100 days',
                  NOW() - interval '1 day', 'expired other', 'delta', 2),
                 ({id3}, {owner}, NOW(),
                  NOW() + interval '90 days', 'live owner', 'delta', 2),
                 ({id4}, {other}, NOW(),
                  NOW() + interval '90 days', 'live other', 'delta', 2);
             SELECT public.snapshot_state_copy({id1}, '{{}}'::json, '{{}}'::json);
             SELECT public.snapshot_state_copy({id2}, '{{}}'::json, '{{}}'::json);
             SELECT public.snapshot_state_copy({id3}, '{{}}'::json, '{{}}'::json);
             SELECT public.snapshot_state_copy({id4}, '{{}}'::json, '{{}}'::json);",
        ))
        .await
        .unwrap();
}

async fn assert_snapshot_rows(state: &Arc<AppState>, owner: i32, other: i32, base: i32) {
    let pool = state.pool.get().await.unwrap();
    let expired_owner: i64 = pool
        .query_one(
            "SELECT COUNT(*) FROM snapshots WHERE user_id = $1 AND expires_at < NOW()",
            &[&owner],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(expired_owner, 0, "the owner's expired evidence is purged");
    let live_owner: i64 = pool
        .query_one(
            "SELECT COUNT(*) FROM snapshots WHERE user_id = $1 AND expires_at > NOW()",
            &[&owner],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        live_owner, 2,
        "the pre-existing live row and the new delta survive"
    );
    let other_rows: i64 = pool
        .query_one(
            "SELECT COUNT(*) FROM snapshots WHERE user_id = $1 AND id = ANY($2::int[])",
            &[&other, &vec![base + 2, base + 4]],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        other_rows, 2,
        "another reader's expired and live rows are untouched"
    );
}

#[tokio::test]
async fn rating_write_purges_owner_expired_snapshots() {
    let (state, token, csrf, user_id, _guard) = setup_user("snapshot-purge-rating").await;
    let thread_id = seed_thread(&state, user_id, "Rating purge series").await;
    let issue_id = seed_issue(&state, thread_id, "1").await;
    let other = seed_other_user(&state, user_id).await;
    seed_snapshot_rows(&state, user_id, other, 880000).await;

    let (status, body) = send(
        state.clone(),
        authed(
            "PATCH",
            &format!("/api/v2/issues/{issue_id}"),
            &token,
            &csrf,
            json!({
                "status": "read",
                "rating": 4.5,
                "idempotency_key": "snapshot-purge-rating-1",
            }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "rating: {body}");

    assert_snapshot_rows(&state, user_id, other, 880000).await;
}

#[tokio::test]
async fn edit_series_write_purges_owner_expired_snapshots() {
    let (state, token, csrf, user_id, _guard) = setup_user("snapshot-purge-edit").await;
    let thread_id = seed_thread(&state, user_id, "Edit purge series").await;
    seed_issue(&state, thread_id, "1").await;
    let other = seed_other_user(&state, user_id).await;
    seed_snapshot_rows(&state, user_id, other, 758800).await;

    let (status, body) = send(
        state.clone(),
        authed(
            "POST",
            &format!("/api/v2/threads/{thread_id}/issues"),
            &token,
            &csrf,
            json!({"issue_range": "2"}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create issues: {body}");

    assert_snapshot_rows(&state, user_id, other, 758800).await;
}

/// #7656: a rating snapshot is written new-style (no legacy JSON columns, an
/// explicit `snapshot_state_copy`), and undo restores the rating preimage.
#[tokio::test]
async fn undo_restores_a_rating_from_a_new_style_snapshot() {
    let (state, token, csrf, user_id, _guard) = setup_user("snapshot-undo-rating").await;
    let thread_id = seed_thread(&state, user_id, "Rating undo series").await;
    let issue_id = seed_issue(&state, thread_id, "1").await;
    state
        .pool
        .get()
        .await
        .unwrap()
        .execute(
            "UPDATE threads SET last_rating = 2.5 WHERE id = $1",
            &[&thread_id],
        )
        .await
        .unwrap();

    let (status, body) = send(
        state.clone(),
        authed(
            "PATCH",
            &format!("/api/v2/issues/{issue_id}"),
            &token,
            &csrf,
            json!({
                "status": "read",
                "rating": 4.0,
                "idempotency_key": "snapshot-undo-rating-1",
            }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "rating: {body}");

    let pool = state.pool.get().await.unwrap();
    let snapshot_id: i32 = pool
        .query_one(
            "SELECT id FROM snapshots WHERE user_id = $1 AND snapshot_kind = 'delta'
             ORDER BY id DESC LIMIT 1",
            &[&user_id],
        )
        .await
        .unwrap()
        .get(0);
    let copied: i64 = pool
        .query_one(
            "SELECT count(*) FROM snapshot_sessions WHERE snapshot_id = $1",
            &[&snapshot_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(copied, 1, "the new-style writer copied the snapshot once");
    let rating: Option<f64> = pool
        .query_one(
            "SELECT last_rating FROM threads WHERE id = $1",
            &[&thread_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(rating, Some(4.0), "the rating is applied");
    drop(pool);

    let (status, body) = send(
        state.clone(),
        authed(
            "POST",
            &format!("/api/v2/undo/snapshots/{snapshot_id}/restore"),
            &token,
            &csrf,
            Value::Null,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "undo: {body}");

    let rating: Option<f64> = state
        .pool
        .get()
        .await
        .unwrap()
        .query_one(
            "SELECT last_rating FROM threads WHERE id = $1",
            &[&thread_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(rating, Some(2.5), "undo restores the rating preimage");
}
