#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Handler-level HTTP regressions for the migrated same-path Roll v1 routes.
//!
//! Exercises auth, ownership scoping, and error mapping through the mounted
//! router against the canonical disposable PostgreSQL schema.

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
            _ => None,
        })
        .unwrap(),
    ));
    let guard = comicpile_roll_service::test_support::reset_for_test(&state).await;
    let username = format!("{prefix}-{}-{}", std::process::id(), unique_suffix());
    let (token, csrf, user_id) = register_user(&state, &username).await;
    (state, token, csrf, user_id, guard)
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
        .expect("csrf cookie")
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

async fn register_extra_user(state: &Arc<AppState>, prefix: &str) -> (String, String, i32) {
    let username = format!("{prefix}-{}-{}", std::process::id(), unique_suffix());
    register_user(state, &username).await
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

/// Seed the owned/foreign session drill-down rows used by the #5885 HTTP
/// regressions. High, fixed IDs avoid the sequence values allocated by the
/// register calls in `setup_user` / `register_extra_user`.
async fn seed_session_drilldown_fixture(state: &Arc<AppState>, owner_id: i32, foreign_id: i32) {
    let connection = state.pool.get().await.unwrap();
    connection
        .batch_execute(&format!(
            "INSERT INTO threads (id, user_id, title, issues_remaining, total_issues, reading_progress, queue_position, status, is_blocked)
             VALUES (9711, {owner_id}, 'Owned Comic', 2, 2, NULL, 1, 'active', false);
             INSERT INTO sessions (id, user_id, started_at, ended_at, start_die, reading_mode_suggested, snoozed_thread_ids)
             VALUES (9701, {owner_id}, NOW(), NULL, 6, false, '[]'::json),
                    (9702, {foreign_id}, NOW(), NULL, 6, false, '[]'::json);
             INSERT INTO events (id, user_id, session_id, type, timestamp, thread_id, selected_thread_id, die, result, die_after, rating)
             VALUES (9751, {owner_id}, 9701, 'roll', NOW(), 9711, 9711, 6, 4, NULL, NULL),
                    (9752, {owner_id}, 9701, 'rate', NOW() + interval '1 second', 9711, NULL, 6, NULL, 8, 4.0),
                    (9753, {foreign_id}, 9702, 'rate', NOW(), NULL, NULL, 6, NULL, 8, 4.0);
             INSERT INTO snapshots (id, user_id, event_id, thread_states, session_state, created_at, expires_at, description, snapshot_kind, schema_version)
             VALUES (9721, {owner_id}, NULL, '{{}}'::json, '{{}}'::json, NOW(), NOW(), 'Session start', 'session_start', NULL),
                    (9722, {owner_id}, 9752, \'{{\"_version\": 2}}\'::json, '{{}}'::json, NOW() + interval '1 minute', NOW() + interval '90 days', 'After rating', 'delta', 2),
                    (9723, {foreign_id}, 9753, \'{{\"_version\": 2}}\'::json, '{{}}'::json, NOW(), NOW() + interval '90 days', 'Foreign snapshot', 'delta', 2);"
        ))
        .await
        .unwrap();
    drop(connection);
}

#[tokio::test]
async fn retired_session_reads_are_unmounted_even_for_the_owner() {
    // #5886: the read-only session list, detail, drill-down and snapshot
    // listings are retired with no compatibility alias. Even the owner of a
    // seeded session gets the inner router's plain JSON 404 on every method.
    let (state, token, csrf, owner, _guard) = setup_user("sessretired").await;
    let (_token2, _csrf2, foreign) = register_extra_user(&state, "sessretiredf").await;
    seed_session_drilldown_fixture(&state, owner, foreign).await;

    for (method, path) in [
        ("GET", "/api/v2/readingSessions"),
        ("POST", "/api/v2/readingSessions"),
        ("GET", "/api/v2/readingSessions/9701"),
        ("GET", "/api/v2/readingSessions/9701/details"),
        ("GET", "/api/v2/readingSessions/9701/snapshots"),
        ("GET", "/api/v2/undo/9701/snapshots"),
    ] {
        let (status, body) = send(&state, authed(method, path, &token, &csrf, None)).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{method} {path}: {body:?}");
        assert_eq!(
            body["detail"].as_str(),
            Some("Not Found"),
            "{method} {path}"
        );
    }
}

#[tokio::test]
async fn undo_restore_http_is_event_keyed_and_owner_scoped() {
    let (state, token, csrf, owner, _guard) = setup_user("undorest").await;
    let (_token2, _csrf2, foreign) = register_extra_user(&state, "undorestf").await;
    seed_session_drilldown_fixture(&state, owner, foreign).await;

    // #3230: the correction is keyed by snapshot/event identity. The live
    // delta (9722) restores with 204 and its evidence is consumed; no
    // session response wire contract remains.
    let (status, body) = send(
        &state,
        authed(
            "POST",
            "/api/v2/undo/snapshots/9722/restore",
            &token,
            &csrf,
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body:?}");

    // The retired session-start snapshot (9721) and a foreign reader's
    // evidence (9723) are indistinguishable from missing evidence (#3230).
    for path in [
        "/api/v2/undo/snapshots/9721/restore",
        "/api/v2/undo/snapshots/9723/restore",
    ] {
        let (status, body) = send(&state, authed("POST", path, &token, &csrf, None)).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}: {body:?}");
        assert_eq!(
            body["detail"].as_str(),
            Some("Snapshot not found"),
            "{path}"
        );
    }

    // The deleted session-keyed route itself stays unmounted.
    let (status, body) = send(
        &state,
        authed(
            "POST",
            "/api/v2/undo/9701/snapshots/9723/restore",
            &token,
            &csrf,
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body:?}");
    assert_eq!(body["detail"].as_str(), Some("Not Found"));
}

/// #3230 review (round 3) P1+P2: the delta-identity gate must hold through
/// HTTP ingress, not only at the handler-function level. Replay-shaped
/// payloads, missing event identity, and an event owned by another user all
/// answer 404 "Snapshot not found" on the event-keyed
/// `POST /api/v2/undo/snapshots/{id}/restore`, mutate nothing, and retain
/// their rows. The session-keyed restore route itself is deleted (#3230)
/// and tombstoned at the ingress.
#[tokio::test]
async fn undo_restore_http_rejects_unbound_delta_identity_and_replay_payloads() {
    let (state, token, csrf, owner, _guard) = setup_user("undoident").await;
    let (_token2, _csrf2, foreign) = register_extra_user(&state, "undoidentf").await;
    let connection = state.pool.get().await.unwrap();
    connection
        .batch_execute(&format!(
            "INSERT INTO threads (id, user_id, title, issues_remaining, total_issues, reading_progress, queue_position, status, is_blocked)
             VALUES (9711, {owner}, 'Identity Comic', 1, 2, 'in_progress', 1, 'active', false);
             INSERT INTO issues (id, thread_id, issue_number, status, read_at, created_at, position)
             VALUES (9741, 9711, '1', 'read', NOW(), NOW(), 1),
                    (9742, 9711, '2', 'unread', NULL, NOW(), 2);
             INSERT INTO sessions (id, user_id, started_at, ended_at, start_die, reading_mode_suggested, snoozed_thread_ids)
             VALUES (9701, {owner}, NOW(), NULL, 6, false, '[]'::json);
             INSERT INTO events (id, user_id, session_id, type, timestamp, thread_id, issue_id, issue_number, rating, die, die_after)
             VALUES (9751, {owner}, 9701, 'rate', NOW(), 9711, 9741, '1', 4.0, 6, 8),
                    (9753, {foreign}, NULL, 'rate', NOW(), NULL, NULL, NULL, 4.0, 6, 8);
             INSERT INTO snapshots (id, user_id, event_id, thread_states, session_state, created_at, expires_at, description, snapshot_kind, schema_version)
             VALUES (9724, {owner}, 9751, '{{\"_version\": 2, \"9711\": {{\"uses_issue_tracking\": true, \"issue_states\": [{{\"id\": 9741, \"number\": \"1\", \"status\": \"unread\", \"position\": 1}}]}}}}'::json, '{{}}'::json, NOW() + interval '1 minute', NOW() + interval '90 days', 'After rating', 'delta', 2),
                    (9725, {owner}, NULL, '{{\"_version\": 2, \"9711\": {{\"uses_issue_tracking\": true, \"issue_changes\": [{{\"id\": 9741, \"number\": \"1\", \"status\": \"unread\", \"position\": 1}}]}}}}'::json, '{{}}'::json, NOW() + interval '2 minutes', NOW() + interval '90 days', 'After rating', 'delta', 2),
                    (9727, {owner}, 9753, '{{\"_version\": 2, \"9711\": {{\"uses_issue_tracking\": true, \"issue_changes\": [{{\"id\": 9741, \"number\": \"1\", \"status\": \"unread\", \"position\": 1}}]}}}}'::json, '{{}}'::json, NOW() + interval '4 minutes', NOW() + interval '90 days', 'After rating', 'delta', 2);"
        ))
        .await
        .unwrap();
    drop(connection);

    for snapshot_id in [9724, 9725, 9727] {
        let (status, body) = send(
            &state,
            authed(
                "POST",
                &format!("/api/v2/undo/snapshots/{snapshot_id}/restore"),
                &token,
                &csrf,
                None,
            ),
        )
        .await;
        assert_eq!(
            status,
            StatusCode::NOT_FOUND,
            "snapshot {snapshot_id}: {body:?}"
        );
        assert_eq!(
            body["detail"].as_str(),
            Some("Snapshot not found"),
            "snapshot {snapshot_id}"
        );
    }

    let connection = state.pool.get().await.unwrap();
    let issue_status: String = connection
        .query_one("SELECT status FROM issues WHERE id = 9741", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(issue_status, "read", "rejected restores rewrite nothing");
    let surviving: i64 = connection
        .query_one("SELECT count(*) FROM issues WHERE id = 9742", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(surviving, 1, "full replay must not delete the extra issue");
    let undo_events: i64 = connection
        .query_one(
            "SELECT count(*) FROM events WHERE type = 'undo' AND user_id = $1",
            &[&owner],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(undo_events, 0, "rejected restores record no undo event");
    let stored: i64 = connection
        .query_one(
            "SELECT count(*) FROM snapshots WHERE id IN (9724, 9725, 9727)",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(stored, 3, "rejection is non-destructive: rows remain");
}

#[tokio::test]
async fn recommendation_explanation_aliases_are_retired() {
    // #5958: the explanation belongs to the scoped v2 Roll resources. Both
    // legacy aliases must fall through to the inner router's JSON 404.
    let (state, token, csrf, _user_id, _guard) = setup_user("recretired").await;
    for path in [
        "/api/v1/roll/events/1/recommendation-explanation",
        "/api/roll/events/1/recommendation-explanation",
    ] {
        let (status, body) = send(&state, authed("GET", path, &token, &csrf, None)).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}: {body:?}");
        assert_eq!(body["detail"], "Not Found");
    }
}

#[tokio::test]
async fn switch_prerequisite_returns_404_for_missing_or_other_users_issue() {
    let (state, token, csrf, _user_id, _guard) = setup_user("sw404").await;
    let (status, body) = send(
        &state,
        authed(
            "POST",
            "/api/v2/roll/switch-prerequisite",
            &token,
            &csrf,
            Some(json!({"node_type":"issue","node_id":999999})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body:?}");
}

#[tokio::test]
async fn switch_prerequisite_rejects_unsupported_node_type() {
    let (state, token, csrf, _user_id, _guard) = setup_user("sw422").await;
    let (status, body) = send(
        &state,
        authed(
            "POST",
            "/api/v2/roll/switch-prerequisite",
            &token,
            &csrf,
            Some(json!({"node_type":"crossover","node_id":1})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body:?}");
}

/// Blocked thread 10 with one unread issue, an eligible blocker thread 20
/// whose issue satisfies the dependency, and (optionally) a sessionless
/// event-derived pending roll on thread 10.
async fn seed_switch_fixture(state: &AppState, user_id: i32, pending_roll: bool) {
    let connection = state.pool.get().await.unwrap();
    connection
        .batch_execute(&format!(
            r#"INSERT INTO threads
                     (id, user_id, title, issues_remaining, status, queue_position)
                 VALUES (10, {user_id}, 'Blocked Saga', 1, 'active', 1),
                        (20, {user_id}, 'Blocker Saga', 1, 'active', 2);
                 INSERT INTO issues
                     (id, thread_id, issue_number, status, created_at, position)
                 VALUES (100, 10, '1', 'unread', now(), 1),
                        (200, 20, '2', 'unread', now(), 1);
                 UPDATE threads SET total_issues = 1, reading_progress = 'not_started',
                        next_unread_issue_id = 100 WHERE id = 10;
                 UPDATE threads SET total_issues = 1, reading_progress = 'not_started',
                        next_unread_issue_id = 200 WHERE id = 20;
                 INSERT INTO dependencies (created_at, source_issue_id, target_issue_id, origin)
                 VALUES (NOW(), 200, 100, 'reader');"#
        ))
        .await
        .unwrap();
    if pending_roll {
        connection
            .execute(
                "INSERT INTO events
                     (type,user_id,selected_thread_id,issue_id,issue_number,
                      die,result,selection_method,timestamp)
                 VALUES ('roll',$1,10,100,'1',6,0,'roll',NOW())",
                &[&user_id],
            )
            .await
            .unwrap();
    }
    drop(connection);
}

async fn switch_post(
    state: &Arc<AppState>,
    token: &str,
    csrf: &str,
    node_id: i32,
) -> (StatusCode, Value) {
    send(
        state,
        authed(
            "POST",
            "/api/v2/roll/switch-prerequisite",
            token,
            csrf,
            Some(json!({"node_type":"issue","node_id":node_id})),
        ),
    )
    .await
}

/// #4350 sessionless switch end to end: the pending offer is derived from the
/// seeded `roll` event, the `dependency_recovery` event is stamped with a NULL
/// session, and no session row is created. The retired session gate used to
/// answer 404 ("No active session") here.
#[tokio::test]
async fn switch_prerequisite_without_a_session_switches_the_event_derived_offer() {
    let (state, token, csrf, user_id, _guard) = setup_user("swsessionless").await;
    seed_switch_fixture(&state, user_id, true).await;

    let (status, body) = switch_post(&state, &token, &csrf, 200).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["original_thread_id"], 10);
    assert_eq!(body["target_thread_id"], 20);
    assert_eq!(body["target_thread_title"], "Blocker Saga");
    assert_eq!(body["target_issue_id"], 200);
    assert_eq!(body["target_issue_number"], "2");
    assert_eq!(body["changed"], true);

    let connection = state.pool.get().await.unwrap();
    let sessions = connection
        .query_one("SELECT count(*)::int FROM sessions", &[])
        .await
        .unwrap();
    assert_eq!(sessions.get::<_, i32>(0), 0);
    let event = connection
        .query_one(
            "SELECT session_id,selected_thread_id,issue_id,selection_method
             FROM events WHERE type='roll' ORDER BY id DESC LIMIT 1",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(event.get::<_, Option<i32>>(0), None);
    assert_eq!(event.get::<_, i32>(1), 20);
    assert_eq!(event.get::<_, i32>(2), 200);
    assert_eq!(event.get::<_, String>(3), "dependency_recovery");
}

/// Precedence for a sessionless reader with no pending offer at all: naming a
/// real issue reports the precise 409 `no_pending_roll`, while a missing or
/// foreign issue keeps its documented 404 ahead of that gate.
#[tokio::test]
async fn switch_prerequisite_without_a_session_or_a_pending_offer_reports_no_pending_roll() {
    let (state, token, csrf, user_id, _guard) = setup_user("swnopending").await;
    seed_switch_fixture(&state, user_id, false).await;

    let (status, body) = switch_post(&state, &token, &csrf, 200).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body:?}");
    assert_eq!(body["detail"]["code"], "no_pending_roll");

    let (status, body) = switch_post(&state, &token, &csrf, 999999).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body:?}");

    let connection = state.pool.get().await.unwrap();
    let sessions = connection
        .query_one("SELECT count(*)::int FROM sessions", &[])
        .await
        .unwrap();
    assert_eq!(sessions.get::<_, i32>(0), 0);
}
