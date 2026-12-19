#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Shared harness for the PostgreSQL-backed ComicVine HTTP test suites.
//!
//! Every test binary that drives the ComicVine routes with a real reader needs
//! the same authenticated session, the same request builders and the same
//! seeded thread/issue rows, so those helpers live here once instead of being
//! duplicated per file. `#[allow(dead_code)]` on the `mod` declaration in each
//! consumer keeps the items a particular binary does not exercise quiet.
//! Requires `RUST_ROLL_TEST_DATABASE_URL` (a disposable local database, used
//! for the authenticated user) and hard-fails without it.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::outbound::OutboundHttp;
use comicpile_roll_service::{config::Config, router, test_support, AppState};
use serde_json::{json, Value};
use std::sync::Arc;
use tower::ServiceExt;

/// `(state, bearer token, csrf token, user id, reset guard)`.
pub type Session = (
    Arc<AppState>,
    String,
    String,
    i32,
    tokio::sync::MutexGuard<'static, ()>,
);

pub fn unique_suffix() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos()
}

pub async fn setup_user(prefix: &str) -> Session {
    setup_user_with(prefix, 2, None).await
}

/// Every test holds the `reset_for_test` guard for its whole body, which
/// also serializes the process-wide `COMICVINE_API_KEY` toggled by `set_key`.
/// `pool_size` above 2 lets lock tests overlap real transactions (a 2-slot
/// pool serialized them, #4631578582).
pub async fn setup_user_with(
    prefix: &str,
    pool_size: usize,
    outbound: Option<Arc<dyn OutboundHttp>>,
) -> Session {
    let url = test_support::database_url().await;
    let mut app = test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some("synthetic-roll-routes-secret".into()),
            "RUST_ROLL_POOL_SIZE" => Some(pool_size.to_string()),
            // Fixture-only budget (cf. #7068): register runs a debug-build
            // bcrypt hash inside the request budget, which can exceed the
            // production timeouts under CI parallel load.
            "RUST_ROLL_POOL_TIMEOUT_MS" => Some("10000".into()),
            "RUST_ROLL_REQUEST_TIMEOUT_MS" => Some("30000".into()),
            _ => None,
        })
        .unwrap(),
    );
    if let Some(outbound) = outbound {
        app.outbound = outbound;
    }
    let state = Arc::new(app);
    let guard = test_support::reset_for_test(&state).await;
    let username = format!("{prefix}-{}-{}", std::process::id(), unique_suffix());
    let (token, csrf, user_id) = register_user(&state, &username).await;
    {
        let connection = state.pool.get().await.expect("editor connection");
        connection
            .execute(
                "UPDATE users SET is_admin = true, can_edit_comicvine = true WHERE id = $1",
                &[&user_id],
            )
            .await
            .expect("grant test editor authority");
    }
    (state, token, csrf, user_id, guard)
}

pub async fn register_user(state: &Arc<AppState>, username: &str) -> (String, String, i32) {
    comicpile_roll_service::test_support::seeded_user::seed_user(state, username).await
}

/// Add another authenticated user to the current test database with explicit
/// admin/edit flags. The caller holds the reset guard from `setup_user`.
pub async fn add_user(
    state: &Arc<AppState>,
    prefix: &str,
    is_admin: bool,
    can_edit: bool,
) -> (String, String, i32) {
    let username = format!("{prefix}-{}-{}", std::process::id(), unique_suffix());
    let (token, csrf, user_id) = register_user(state, &username).await;
    let connection = state.pool.get().await.expect("add user connection");
    connection
        .execute(
            "UPDATE users SET is_admin = $2, can_edit_comicvine = $3 WHERE id = $1",
            &[&user_id, &is_admin, &can_edit],
        )
        .await
        .expect("set add-user authority");
    (token, csrf, user_id)
}

/// Add an authenticated user with an explicit numeric id so authority rank
/// tests do not depend on the shared sequence.
pub async fn add_user_with_id(
    state: &Arc<AppState>,
    id: i32,
    prefix: &str,
    is_admin: bool,
    can_edit: bool,
) -> (String, String, i32) {
    let username = format!("{prefix}-{}-{}", std::process::id(), unique_suffix());
    let (token, csrf, seeded_id) = register_user(state, &username).await;
    let connection = state.pool.get().await.expect("add user connection");
    connection
        .execute(
            "UPDATE users SET id = $2, is_admin = $3, can_edit_comicvine = $4 WHERE id = $1",
            &[&seeded_id, &id, &is_admin, &can_edit],
        )
        .await
        .expect("set explicit user id and authority");
    (token, csrf, id)
}

pub async fn send(state: &Arc<AppState>, request: Request<Body>) -> (StatusCode, Value) {
    let response = router(state.clone()).oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 4 * 1024 * 1024)
        .await
        .unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

pub fn call(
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

pub fn set_key(present: bool) {
    if present {
        std::env::set_var("COMICVINE_API_KEY", "TESTKEY123");
    } else {
        std::env::remove_var("COMICVINE_API_KEY");
    }
}

pub type Conn = deadpool_postgres::Object;

pub async fn thread(conn: &Conn, user_id: i32, title: &str) -> i32 {
    conn.query_one(
        "INSERT INTO threads (title, issues_remaining, total_issues, queue_position, \
         status, user_id) VALUES ($1, 1, 1, 1, 'active', $2) RETURNING id",
        &[&title, &user_id],
    )
    .await
    .unwrap()
    .get(0)
}

pub async fn issue(conn: &Conn, thread_id: i32, number: &str, position: i32) -> i32 {
    conn.query_one(
        "INSERT INTO issues (thread_id, issue_number, status, created_at, position) \
         VALUES ($1, $2, 'unread', NOW(), $3) RETURNING id",
        &[&thread_id, &number, &position],
    )
    .await
    .unwrap()
    .get(0)
}

/// Seed a CBL source entry whose series name matches the reader's title but
/// whose ComicVine volume has a different name, then install the roster
/// fixture. Proves a CBL source volume is discoverable even when the literal
/// provider search misses it (#6348).
pub async fn seed_cbl_source_volume(
    conn: &Conn,
    source_series_name: &str,
    volume_id: i32,
    roster_name: &str,
    roster_publisher: &str,
    roster_start_year: i32,
) {
    let source: i32 = conn
        .query_one(
            "INSERT INTO cbl_sources (repository, revision_sha, synced_at, created_at, updated_at) \
             VALUES ('test/cbl', 'rev-1', NOW(), NOW(), NOW()) RETURNING id",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    let list: i32 = conn
        .query_one(
            "INSERT INTO cbl_source_lists (source_id, source_path, name, declared_issue_count, \
             content_hash, revision_sha, active, created_at, updated_at) \
             VALUES ($1, 'X-Men.cbl', 'X-Men', 1, 'hash', 'rev-1', TRUE, NOW(), NOW()) \
             RETURNING id",
            &[&source],
        )
        .await
        .unwrap()
        .get(0);
    let external_id = volume_id.to_string();
    let identity: i32 = conn
        .query_one(
            "INSERT INTO external_identities (provider, entity_type, external_id, metadata_json, \
             created_at, updated_at) VALUES ('comicvine', 'series', $1, '{}'::json, NOW(), NOW()) \
             RETURNING id",
            &[&external_id],
        )
        .await
        .unwrap()
        .get(0);
    conn.execute(
        "INSERT INTO cbl_source_entries (list_id, \"position\", series_name, issue_number, \
         volume_year, publication_year, external_series_identity_id, created_at) \
         VALUES ($1, 0, $2, '1', $3, $3, $4, NOW())",
        &[&list, &source_series_name, &roster_start_year, &identity],
    )
    .await
    .unwrap();
    comicpile_roll_service::test_support::install_test_volume_roster(
        &external_id,
        json!({
            "id": volume_id,
            "name": roster_name,
            "publisher": roster_publisher,
            "start_year": roster_start_year,
            "count_of_issues": 1,
        }),
        vec![json!({
            "issue_id": volume_id * 10 + 1,
            "issue_number": "1",
            "title": "Issue 1",
            "_roster_only": true,
        })],
    );
}
