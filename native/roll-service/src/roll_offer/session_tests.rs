use crate::{auth::AuthenticatedUser, issue_service::IssueReadRateRequest, router};
use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use serde_json::json;
use tower::ServiceExt;

/// Seed a disposable database through the canonical pooled checkout (the
/// reading_session/unsnooze test pattern), dropping the connection before
/// any handler runs so the size-2 test pool cannot starve it.
async fn seeded_state(
    seed: &str,
) -> (
    std::sync::Arc<crate::AppState>,
    tokio::sync::MutexGuard<'static, ()>,
) {
    let _admin = crate::test_support::required_test_admin_url();
    let state = crate::test_support::test_state(2)
        .await
        .expect("disposable PostgreSQL required");
    let guard = crate::test_support::reset_for_test(&state).await;
    let connection = crate::db::checkout(&state)
        .await
        .expect("fixture connection");
    connection
        .batch_execute(seed)
        .await
        .expect("seed canonical schema");
    drop(connection);
    (state, guard)
}

fn token(username: &str, jti: &str) -> String {
    jsonwebtoken::encode(
        &jsonwebtoken::Header::default(),
        &json!({ "sub": username, "type": "access", "jti": jti }),
        &jsonwebtoken::EncodingKey::from_secret(crate::test_support::TEST_JWT_SECRET.as_bytes())
            .unwrap(),
    )
    .unwrap()
}

async fn post_offer(
    app: &axum::Router,
    token: &str,
    body: serde_json::Value,
) -> (StatusCode, serde_json::Value) {
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v2/roll/offer")
                .header("content-type", "application/json")
                .header("authorization", format!("Bearer {token}"))
                .header("cookie", "csrf_token=synthetic-test-csrf")
                .header("x-csrf-token", "synthetic-test-csrf")
                .body(Body::from(body.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), 8192)
        .await
        .expect("offer body");
    (status, serde_json::from_slice(&bytes).unwrap_or_default())
}

fn reader_seed(username: &str, session_row: bool) -> String {
    let session_seed = if session_row {
        "INSERT INTO sessions (id, user_id, started_at, start_die)
         VALUES (1, 1, now(), 6);"
    } else {
        ""
    };
    format!(
        r#"INSERT INTO users (id, username) VALUES (1, '{username}');
         INSERT INTO threads
             (id, user_id, title, issues_remaining, status, queue_position,
              total_issues, reading_progress)
         VALUES (10, 1, 'Saga', 1, 'active', 1, 1, 'in_progress'),
                (11, 1, 'Monstress', 1, 'active', 2, 1, 'in_progress');
         INSERT INTO issues
             (id, thread_id, issue_number, status, created_at, position)
         VALUES (100, 10, '1', 'unread', now(), 1),
                (110, 11, '1', 'unread', now(), 1);
         UPDATE threads SET next_unread_issue_id = 100 WHERE id = 10;
         UPDATE threads SET next_unread_issue_id = 110 WHERE id = 11;
         {session_seed}"#
    )
}

/// #4350: a reader with no session row rolls sessionlessly — no row is
/// created, the roll event is sessionless, and Roll Again still snoozes the
/// named offer (event-derived previous offer) and steps the die.
#[tokio::test]
async fn sessionless_offer_and_roll_again_create_no_session() {
    let (state, _db) = seeded_state(&reader_seed("sessionless-offer", false)).await;
    let app = router(state.clone());
    let token = token("sessionless-offer", "sessionless-offer-token");

    let (status, first) = post_offer(
        &app,
        &token,
        json!({ "idempotency_key": "sessionless-offer-001" }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{first}");
    let first_thread = first["thread_id"].as_i64().expect("offered thread");

    let (status, second) = post_offer(
        &app,
        &token,
        json!({
            "idempotency_key": "sessionless-offer-002",
            "expected_pending_thread_id": first_thread,
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{second}");
    assert_eq!(second["snoozed_thread_id"].as_i64(), Some(first_thread));
    assert_eq!(
        second["die_size"].as_i64(),
        Some(8),
        "snooze steps d6 -> d8"
    );

    let connection = crate::db::checkout(&state)
        .await
        .expect("assertion connection");
    let sessions: i64 = connection
        .query_one("SELECT count(*) FROM sessions WHERE user_id = 1", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(sessions, 0, "offers must not initialize a session");
    let sessionless_rolls: i64 = connection
        .query_one(
            "SELECT count(*) FROM events
              WHERE user_id = 1 AND type = 'roll' AND session_id IS NULL",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(sessionless_rolls, 2);
}

/// #3230: a legacy session row is inert. The offer stamps no session id on
/// its event and never advances the pending bridge; the offer event alone
/// carries the pending selection for every event-derived reader.
#[tokio::test]
async fn offer_with_a_legacy_session_row_leaves_the_bridge_inert() {
    let (state, _db) = seeded_state(&reader_seed("bridged-offer", true)).await;
    let app = router(state.clone());
    let token = token("bridged-offer", "bridged-offer-token");

    let (status, body) = post_offer(
        &app,
        &token,
        json!({ "idempotency_key": "bridged-offer-00001" }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let offered = body["thread_id"].as_i64().expect("offered thread") as i32;

    let mut connection = crate::db::checkout(&state)
        .await
        .expect("assertion connection");
    // #3230: events are keyed by operation/identity, never by reading session —
    // even with a live session row, the roll event is not stamped with
    // session_id.
    let event_session: Option<i32> = connection
        .query_one(
            "SELECT session_id FROM events
              WHERE user_id = 1 AND type = 'roll' ORDER BY id DESC LIMIT 1",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(event_session, None);
    // The retired bridge is inert storage: the offer does not write it.
    let pending: Option<i32> = connection
        .query_one("SELECT pending_thread_id FROM sessions WHERE id = 1", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(pending, None);
    // The offer event carries the pending selection instead.
    let derived: Option<(i32, Option<i32>)> = {
        let tx = connection.build_transaction().start().await.unwrap();
        let pending = crate::reading_session_write::event_pending_offer(
            &tx,
            AuthenticatedUser::for_test(1),
        )
        .await
        .unwrap();
        tx.rollback().await.unwrap();
        pending
    };
    assert_eq!(derived.map(|(thread, _)| thread), Some(offered));
}

/// Foreign pending is invisible: naming another reader's offered thread as
/// the expected pending offer conflicts (409) instead of snoozing or
/// stepping the caller's die, and neither reader gains a session row.
#[tokio::test]
async fn foreign_expected_pending_conflicts_without_a_session() {
    let seed = r#"INSERT INTO users (id, username) VALUES (1, 'offer-owner'), (2, 'foreign-reader');
         INSERT INTO threads
             (id, user_id, title, issues_remaining, status, queue_position,
              total_issues, reading_progress)
         VALUES (10, 1, 'Saga', 1, 'active', 1, 1, 'in_progress'),
                (11, 1, 'Monstress', 1, 'active', 2, 1, 'in_progress'),
                (20, 2, 'Bone', 1, 'active', 1, 1, 'in_progress'),
                (21, 2, 'Elfquest', 1, 'active', 2, 1, 'in_progress');
         INSERT INTO issues
             (id, thread_id, issue_number, status, created_at, position)
         VALUES (100, 10, '1', 'unread', now(), 1),
                (110, 11, '1', 'unread', now(), 1),
                (200, 20, '1', 'unread', now(), 1),
                (210, 21, '1', 'unread', now(), 1);
         UPDATE threads SET next_unread_issue_id = 100 WHERE id = 10;
         UPDATE threads SET next_unread_issue_id = 110 WHERE id = 11;
         UPDATE threads SET next_unread_issue_id = 200 WHERE id = 20;
         UPDATE threads SET next_unread_issue_id = 210 WHERE id = 21;"#;
    let (state, _db) = seeded_state(seed).await;
    let app = router(state.clone());
    let owner_token = token("offer-owner", "offer-owner-token");
    let foreign_token = token("foreign-reader", "foreign-reader-token");

    let (status, first) = post_offer(
        &app,
        &owner_token,
        json!({ "idempotency_key": "foreign-owner-00001" }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{first}");
    let foreign_pending = first["thread_id"].as_i64().expect("offered thread");

    let (status, rejected) = post_offer(
        &app,
        &foreign_token,
        json!({
            "idempotency_key": "foreign-reader-001",
            "expected_pending_thread_id": foreign_pending,
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{rejected}");

    let connection = crate::db::checkout(&state)
        .await
        .expect("assertion connection");
    let sessions: i64 = connection
        .query_one("SELECT count(*) FROM sessions", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(sessions, 0, "neither reader may gain a session row");
    let foreign_rolls: i64 = connection
        .query_one(
            "SELECT count(*) FROM events WHERE user_id = 2 AND type = 'roll'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(foreign_rolls, 0, "a conflicted offer writes no roll event");
}

/// Empty reader (no threads at all) gets the typed empty-pool 400 and no
/// session row or roll event is created for them.
#[tokio::test]
async fn empty_reader_offer_is_a_typed_bad_request_without_a_session() {
    let (state, _db) =
        seeded_state("INSERT INTO users (id, username) VALUES (1, 'empty-reader');").await;
    let app = router(state.clone());
    let token = token("empty-reader", "empty-reader-token");

    let (status, body) = post_offer(
        &app,
        &token,
        json!({ "idempotency_key": "empty-reader-00001" }),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");

    let connection = crate::db::checkout(&state)
        .await
        .expect("assertion connection");
    let sessions: i64 = connection
        .query_one("SELECT count(*) FROM sessions WHERE user_id = 1", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(sessions, 0, "offers must not initialize a session");
    let rolls: i64 = connection
        .query_one(
            "SELECT count(*) FROM events WHERE user_id = 1 AND type = 'roll'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(rolls, 0);
}

fn read_rate(key: &str, source: Option<&str>) -> IssueReadRateRequest {
    IssueReadRateRequest {
        status: Some("read".to_string()),
        rating: Some(4.0),
        issue_number_alias: None,
        idempotency_key: key.to_string(),
        source: source.map(str::to_string),
    }
}

/// #4350 issue_service guard, sessionless: a direct Save of the offered
/// issue does not retire the event-derived pending offer, the preserved
/// Roll completion passes the guard once, and a second fresh-key
/// completion conflicts exactly like the retired session bridge did.
#[tokio::test]
async fn sessionless_roll_offer_completion_guard_uses_event_pending() {
    let (state, _db) = seeded_state(
        r#"INSERT INTO users (id, username) VALUES (1, 'guard-reader');
         INSERT INTO threads
             (id, user_id, title, status, issues_remaining, reading_progress,
              queue_position, queue_position_is_manual, is_blocked, total_issues)
         VALUES (10, 1, 'Offered run', 'active', 1, 'in_progress', 1, false, false, 1);
         INSERT INTO issues
             (id, thread_id, issue_number, status, position, created_at)
         VALUES (101, 10, '1', 'unread', 1, now());
         UPDATE threads SET next_unread_issue_id = 101 WHERE id = 10;
         INSERT INTO events
             (user_id, type, selected_thread_id, die, result, issue_id, issue_number, context)
         VALUES (1, 'roll', 10, 6, 1, 101, '1', '{}'::json);"#,
    )
    .await;
    let user = AuthenticatedUser::for_test(1);

    // Direct Save reads + rates the offered issue; pending survives it.
    let mut connection = crate::db::checkout(&state)
        .await
        .expect("fixture connection");
    let tx = connection.build_transaction().start().await.unwrap();
    crate::issue_service::persist(&tx, user, 101, &read_rate("guard-direct-0001", None))
        .await
        .expect("direct save");
    tx.commit().await.unwrap();

    // Preserved-offer completion with no further change passes the guard.
    let tx = connection.build_transaction().start().await.unwrap();
    crate::issue_service::persist(
        &tx,
        user,
        101,
        &read_rate("guard-roll-offer-01", Some("roll_offer")),
    )
    .await
    .expect("preserved roll completion is still pending");
    tx.commit().await.unwrap();

    // A second fresh-key completion finds the offer retired: 409.
    let tx = connection.build_transaction().start().await.unwrap();
    let err = crate::issue_service::persist(
        &tx,
        user,
        101,
        &read_rate("guard-roll-offer-02", Some("roll_offer")),
    )
    .await
    .expect_err("retired offer must conflict");
    assert_eq!(err.status(), StatusCode::CONFLICT);
    tx.rollback().await.unwrap();

    let sessions: i64 = connection
        .query_one("SELECT count(*) FROM sessions WHERE user_id = 1", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(sessions, 0, "guard path must not initialize a session");
}
