#![allow(clippy::unwrap_used, clippy::expect_used)]
//! PostgreSQL-backed HTTP regressions for the owner-scoped
//! `GET /api/v2/issues/{issue_id}/comicvine` read.
//!
//! The canonical publisher must come from the thread's confirmed series only
//! when that series is the exact issue's provider volume. A corrected issue
//! from another run keeps its own series identity, and an issue-only mapping
//! still resolves the publisher stored on the issue metadata.
//!
//! Requires `RUST_ROLL_TEST_DATABASE_URL` (a disposable local database) and
//! hard-fails without it. Request and row-seeding helpers live in
//! [`comicvine_v2_support`].

#[allow(dead_code)]
mod comicvine_v2_support;

use axum::http::StatusCode;
use comicpile_roll_service::{config::Config, test_support, AppState};
use comicvine_v2_support::{call, issue, register_user, send, thread, unique_suffix, Conn};
use serde_json::{json, Value};
use std::sync::Arc;

/// `(state, bearer token, csrf token, user id)`.
struct Session {
    state: Arc<AppState>,
    token: String,
    csrf: String,
    user_id: i32,
}

async fn setup(prefix: &str) -> (Session, tokio::sync::MutexGuard<'static, ()>) {
    let url = test_support::database_url().await;
    let app = test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some("synthetic-roll-routes-secret".into()),
            // Fixture-only budget (cf. #7068): register runs a debug-build
            // bcrypt hash inside the request budget, which can exceed the
            // production timeouts under CI parallel load.
            "RUST_ROLL_POOL_TIMEOUT_MS" => Some("10000".into()),
            "RUST_ROLL_REQUEST_TIMEOUT_MS" => Some("30000".into()),
            _ => None,
        })
        .unwrap(),
    );
    let state = Arc::new(app);
    let guard = test_support::reset_for_test(&state).await;
    let username = format!("{prefix}-{}-{}", std::process::id(), unique_suffix());
    let (token, csrf, user_id) = register_user(&state, &username).await;
    (
        Session {
            state,
            token,
            csrf,
            user_id,
        },
        guard,
    )
}

async fn connection(session: &Session) -> Conn {
    session.state.pool.get().await.unwrap()
}

/// A ComicVine series identity carrying a provider publisher.
async fn series_identity(conn: &Conn, volume_id: i32, publisher: &str) -> i32 {
    conn.query_one(
        "INSERT INTO external_identities \
         (provider, entity_type, external_id, metadata_json, created_at, updated_at) \
         VALUES ('comicvine', 'series', $1, $2, NOW(), NOW()) RETURNING id",
        &[
            &volume_id.to_string(),
            &json!({"name": format!("Series {volume_id}"), "publisher": publisher}),
        ],
    )
    .await
    .unwrap()
    .get(0)
}

/// A ComicVine issue identity carrying its own provider volume and publisher.
async fn issue_identity(conn: &Conn, external_id: &str, volume_id: i32, publisher: &str) -> i32 {
    conn.query_one(
        "INSERT INTO external_identities \
         (provider, entity_type, external_id, metadata_json, created_at, updated_at) \
         VALUES ('comicvine', 'issue', $1, $2, NOW(), NOW()) RETURNING id",
        &[
            &external_id,
            &json!({
                "name": format!("Issue {external_id}"),
                "issue_number": "3",
                "volume": {"id": volume_id, "name": format!("Volume {volume_id}")},
                "publisher": publisher,
            }),
        ],
    )
    .await
    .unwrap()
    .get(0)
}

async fn map_thread_series(conn: &Conn, thread_id: i32, identity_id: i32) {
    conn.execute(
        "INSERT INTO thread_external_series_mappings \
         (thread_id, external_identity_id, status, confidence, created_at, updated_at) \
         VALUES ($1, $2, 'confirmed', 0.9, NOW(), NOW())",
        &[&thread_id, &identity_id],
    )
    .await
    .unwrap();
}

async fn map_issue(conn: &Conn, issue_id: i32, identity_id: i32) {
    conn.execute(
        "INSERT INTO issue_external_identity_mappings \
         (issue_id, external_identity_id, status, confidence, evidence_json, created_at, updated_at) \
         VALUES ($1, $2, 'confirmed', 0.9, '{}'::json, NOW(), NOW())",
        &[&issue_id, &identity_id],
    )
    .await
    .unwrap();
}

async fn publisher_for(session: &Session, issue_id: i32) -> Value {
    let (status, body) = send(
        &session.state,
        call(
            "GET",
            &format!("/api/v2/issues/{issue_id}/comicvine"),
            &session.token,
            &session.csrf,
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    body["publisher"].clone()
}

#[tokio::test]
async fn thread_series_for_another_volume_does_not_supply_publisher() {
    let (session, _guard) = setup("cvi-conflict").await;
    let conn = connection(&session).await;
    let thread_id = thread(&conn, session.user_id, "Corrected Run").await;
    let issue_id = issue(&conn, thread_id, "3", 1).await;
    // The thread is confirmed to volume 100, but this exact issue was later
    // corrected to volume 200 and carries its own publisher.
    let thread_series = series_identity(&conn, 100, "Thread Publisher").await;
    map_thread_series(&conn, thread_id, thread_series).await;
    let exact = issue_identity(&conn, "9001", 200, "Issue Publisher").await;
    map_issue(&conn, issue_id, exact).await;

    assert_eq!(
        publisher_for(&session, issue_id).await,
        json!("Issue Publisher"),
        "an unrelated thread series must not override the exact issue's publisher"
    );
}

#[tokio::test]
async fn issue_only_mapping_still_resolves_publisher_from_issue_metadata() {
    let (session, _guard) = setup("cvi-issue-only").await;
    let conn = connection(&session).await;
    let thread_id = thread(&conn, session.user_id, "Unmapped Series").await;
    let issue_id = issue(&conn, thread_id, "3", 1).await;
    let exact = issue_identity(&conn, "9002", 200, "Issue Only Publisher").await;
    map_issue(&conn, issue_id, exact).await;

    assert_eq!(
        publisher_for(&session, issue_id).await,
        json!("Issue Only Publisher"),
        "the issue fallback must resolve without a thread series mapping"
    );
}

#[tokio::test]
async fn thread_series_matching_the_issue_volume_supplies_publisher() {
    let (session, _guard) = setup("cvi-match").await;
    let conn = connection(&session).await;
    let thread_id = thread(&conn, session.user_id, "Matched Run").await;
    let issue_id = issue(&conn, thread_id, "3", 1).await;
    let thread_series = series_identity(&conn, 200, "Canonical Series Publisher").await;
    map_thread_series(&conn, thread_id, thread_series).await;
    let exact = issue_identity(&conn, "9003", 200, "Issue Publisher").await;
    map_issue(&conn, issue_id, exact).await;

    assert_eq!(
        publisher_for(&session, issue_id).await,
        json!("Canonical Series Publisher"),
        "the matching confirmed series publisher stays canonical"
    );
}
