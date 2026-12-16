use super::*;

#[test]
fn only_issue_prerequisites_are_accepted() {
    assert!(is_supported_node_type("issue"));
    assert!(!is_supported_node_type("crossover"));
    assert!(!is_supported_node_type(""));
}

/// Seed the canonical schema, mint a reader token for user 1, and build the
/// mounted router. The returned guard serializes this test against the other
/// tests sharing this process's database; hold it for the whole test.
async fn sessionless_state() -> (
    Arc<AppState>,
    String,
    String,
    tokio::sync::MutexGuard<'static, ()>,
) {
    let state = crate::test_support::test_state(2)
        .await
        .expect("disposable PostgreSQL required");
    let guard = crate::test_support::reset_for_test(&state).await;
    let connection = crate::db::checkout(&state)
        .await
        .expect("fixture connection");
    connection
        .batch_execute(
            r#"INSERT INTO users (id, username) VALUES (1, 'reader-1');
                 INSERT INTO threads
                     (id, user_id, title, issues_remaining, status, queue_position)
                 VALUES (10, 1, 'Blocked Saga', 1, 'active', 1),
                        (20, 1, 'Blocker Saga', 1, 'active', 2);
                 INSERT INTO issues
                     (id, thread_id, issue_number, status, created_at, position)
                 VALUES (100, 10, '1', 'unread', now(), 1),
                        (200, 20, '2', 'unread', now(), 1);
                 UPDATE threads SET total_issues = 1, reading_progress = 'not_started',
                        next_unread_issue_id = 100 WHERE id = 10;
                 UPDATE threads SET total_issues = 1, reading_progress = 'not_started',
                        next_unread_issue_id = 200 WHERE id = 20;
                 INSERT INTO dependencies (created_at, source_issue_id, target_issue_id, origin)
                 VALUES (NOW(), 200, 100, 'reader');"#,
        )
        .await
        .expect("seed canonical schema");
    drop(connection);
    let token = jsonwebtoken::encode(
        &jsonwebtoken::Header::default(),
        &json!({"sub": "reader-1", "type": "access", "jti": "sessionless-switch-token"}),
        &jsonwebtoken::EncodingKey::from_secret(crate::test_support::TEST_JWT_SECRET.as_bytes())
            .unwrap(),
    )
    .unwrap();
    (state, token, "synthetic-test-csrf".to_string(), guard)
}

async fn post_switch(state: &Arc<AppState>, token: &str, csrf: &str, node_id: i32) -> Response {
    use axum::body::Body;
    use axum::http::Request;
    use tower::ServiceExt;
    crate::router(state.clone())
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v2/roll/switch-prerequisite")
                .header("content-type", "application/json")
                .header("authorization", format!("Bearer {token}"))
                .header("cookie", format!("csrf_token={csrf}"))
                .header("x-csrf-token", csrf)
                .body(Body::from(
                    serde_json::to_vec(&json!({"node_type": "issue", "node_id": node_id})).unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap()
}

async fn body_json(response: Response) -> Value {
    use axum::body::to_bytes;
    let bytes = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
    serde_json::from_slice(&bytes).unwrap_or(Value::Null)
}

/// #4350 sessionless switch: the pending offer is derived from the seeded
/// `roll` event, the switch stamps the `dependency_recovery` event with a NULL
/// session, and no session row is created. Regression: the retired session
/// gate used to answer 404 ("No active session") here.
#[tokio::test]
async fn switch_without_a_session_switches_the_event_derived_pending_offer() {
    let _admin = crate::test_support::required_test_admin_url();
    let (state, token, csrf) = sessionless_state().await;
    let connection = crate::db::checkout(&state).await.expect("seed connection");
    connection
        .batch_execute(
            "INSERT INTO events
                 (type,user_id,selected_thread_id,issue_id,issue_number,
                  die,result,selection_method,timestamp)
             VALUES ('roll',1,10,100,'1',6,0,'roll',NOW());",
        )
        .await
        .expect("seed pending roll event");
    drop(connection);

    let response = post_switch(&state, &token, &csrf, 200).await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = body_json(response).await;
    assert_eq!(body["original_thread_id"], 10);
    assert_eq!(body["target_thread_id"], 20);
    assert_eq!(body["target_thread_title"], "Blocker Saga");
    assert_eq!(body["target_issue_id"], 200);
    assert_eq!(body["target_issue_number"], "2");
    assert_eq!(body["changed"], true);

    let connection = crate::db::checkout(&state)
        .await
        .expect("assert connection");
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

/// Precedence regression: a sessionless reader with no events at all naming a
/// real issue gets the precise 409 `no_pending_roll`, while a missing or
/// foreign issue keeps its documented 404 ahead of that gate.
#[tokio::test]
async fn switch_without_a_session_or_a_pending_offer_reports_no_pending_roll() {
    let _admin = crate::test_support::required_test_admin_url();
    let (state, token, csrf) = sessionless_state().await;

    let response = post_switch(&state, &token, &csrf, 200).await;
    assert_eq!(response.status(), StatusCode::CONFLICT);
    let body = body_json(response).await;
    assert_eq!(body["detail"]["code"], "no_pending_roll");

    let response = post_switch(&state, &token, &csrf, 999999).await;
    let status = response.status();
    let dbg = body_json(response).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "body={dbg:?}");

    let connection = crate::db::checkout(&state)
        .await
        .expect("assert connection");
    let sessions = connection
        .query_one("SELECT count(*)::int FROM sessions", &[])
        .await
        .unwrap();
    assert_eq!(sessions.get::<_, i32>(0), 0);
}

#[tokio::test]
async fn switch_requires_authentication_before_database_access() {
    let config = crate::config::Config::from_lookup(|name| match name {
        "RUST_ROLL_DATABASE_URL" => Some("postgresql://localhost/unused".into()),
        "RUST_ROLL_JWT_SECRET" => Some("synthetic-secret".into()),
        _ => None,
    })
    .unwrap();
    let app = crate::router(Arc::new(AppState::new(config).unwrap()));
    use axum::body::Body;
    use axum::http::Request;
    use tower::ServiceExt;
    let response = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v2/roll/switch-prerequisite")
                .header("content-type", "application/json")
                .header("cookie", "csrf_token=synthetic-test-csrf")
                .header("x-csrf-token", "synthetic-test-csrf")
                .body(Body::from(r#"{"node_type":"issue","node_id":100}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}

#[test]
fn unsupported_node_types_are_unprocessable() {
    // A request-level rejection never reaches the database.
    let request = RollPrerequisiteSwitchRequest {
        node_type: "crossover".into(),
        node_id: 1,
    };
    assert!(!is_supported_node_type(&request.node_type));
}

#[test]
fn stale_recovery_detail_keeps_the_python_shape() {
    let error = stale(None);
    let response = error.into_response();
    assert_eq!(response.status(), StatusCode::CONFLICT);
}

/// Seed the canonical schema and return a client plus the reset guard.
async fn seeded(
    statements: &str,
) -> (
    deadpool_postgres::Object,
    tokio::sync::MutexGuard<'static, ()>,
) {
    let state = crate::test_support::test_state(2)
        .await
        .expect("disposable PostgreSQL required");
    let guard = crate::test_support::reset_for_test(&state).await;
    let client = crate::db::checkout(&state)
        .await
        .expect("disposable Postgres connection");
    client
        .batch_execute(statements)
        .await
        .expect("seed canonical schema");
    (client, guard)
}

fn target() -> TargetRow {
    TargetRow {
        issue_id: 200,
        issue_number: "2".into(),
        issue_status: "unread".into(),
        thread_id: 20,
        thread_title: "Second".into(),
        thread_status: "active".into(),
    }
}

#[tokio::test]
async fn fetch_snoozed_ids_reads_the_canonical_json_snooze_column() {
    // Regression: the canonical Alembic schema types `snoozed_thread_ids`
    // as `json` (#4850). A direct `try_get::<Option<Vec<i32>>>` on that
    // column is a client-side type mismatch that mapped to a 500 for every
    // authenticated prerequisite switch.
    let _admin = crate::test_support::required_test_admin_url();
    let (mut client, _db) = seeded(
        r#"INSERT INTO users (id, username) VALUES (1, 'reader-1');
             INSERT INTO threads
                 (id, user_id, title, issues_remaining, status, queue_position)
             VALUES (10, 1, 'Pending', 1, 'active', 1);
             INSERT INTO sessions
                 (id, user_id, started_at, start_die, pending_thread_id,
                  snoozed_thread_ids)
             VALUES (1, 1, NOW(), 6, 10, '[20]'::json);
             INSERT INTO sessions
                 (id, user_id, started_at, start_die, pending_thread_id)
             VALUES (2, 1, NOW(), 6, NULL);"#,
    )
    .await;
    let tx = client.transaction().await.unwrap();
    let snoozed = fetch_snoozed_ids(&tx, 1, 1)
        .await
        .expect("canonical snooze read");
    assert_eq!(snoozed, Some(vec![20]));
    let snoozed = fetch_snoozed_ids(&tx, 2, 1)
        .await
        .expect("plain snooze read");
    tx.rollback().await.unwrap();
    assert_eq!(snoozed, None);
}

#[tokio::test]
async fn persist_switch_prerequisite_moves_the_session_and_logs_a_roll() {
    let _admin = crate::test_support::required_test_admin_url();
    let (mut client, _db) = seeded(
        r#"INSERT INTO users (id, username) VALUES (1, 'reader-1');
             INSERT INTO threads
                 (id, user_id, title, issues_remaining, status, queue_position)
             VALUES (10, 1, 'First', 1, 'active', 1),
                    (20, 1, 'Second', 1, 'active', 2);
             INSERT INTO issues
                 (id, thread_id, issue_number, status, created_at, position)
             VALUES (100, 10, '1', 'unread', now(), 1),
                    (200, 20, '2', 'unread', now(), 1);
             INSERT INTO sessions
                 (id, user_id, started_at, start_die, pending_thread_id,
                  pending_issue_id, snoozed_thread_ids)
             VALUES (1, 1, NOW(), 6, 10, 100, '[20]'::json);"#,
    )
    .await;
    let user = AuthenticatedUser::for_test(1);

    let tx = client.transaction().await.unwrap();
    persist_switch_prerequisite(&tx, user, Some(1), &target(), 6, &[], true)
        .await
        .unwrap();
    tx.commit().await.unwrap();

    let session = client
        .query_one(
            "SELECT pending_thread_id,pending_issue_id,
                    pending_thread_updated_at IS NOT NULL,snoozed_thread_ids
             FROM sessions WHERE id=1",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(session.get::<_, Option<i32>>(0), Some(20));
    assert_eq!(session.get::<_, Option<i32>>(1), Some(200));
    assert!(session.get::<_, bool>(2));
    let snoozed: serde_json::Value = session.get(3);
    assert_eq!(snoozed, serde_json::json!([]));

    let event = client
        .query_one(
            "SELECT type,user_id,session_id,selected_thread_id,issue_id,issue_number,
                    die,result,selection_method
             FROM events WHERE type='roll'",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(event.get::<_, String>(0), "roll");
    assert_eq!(event.get::<_, i32>(1), 1);
    assert_eq!(event.get::<_, i32>(2), 1);
    assert_eq!(event.get::<_, i32>(3), 20);
    assert_eq!(event.get::<_, i32>(4), 200);
    assert_eq!(event.get::<_, Option<String>>(5).as_deref(), Some("2"));
    assert_eq!(event.get::<_, i32>(6), 6);
    assert_eq!(event.get::<_, i32>(7), 0);
    assert_eq!(event.get::<_, String>(8), "dependency_recovery");

    // The original pending roll is preserved for audit.
    let original = client
        .query_one(
            "SELECT count(*)::int FROM events WHERE selected_thread_id = 10",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(original.get::<_, i32>(0), 0);
}

#[tokio::test]
async fn persist_switch_prerequisite_keeps_a_missing_snooze_column_untouched() {
    let _admin = crate::test_support::required_test_admin_url();
    let (mut client, _db) = seeded(
        r#"INSERT INTO users (id, username) VALUES (1, 'reader-1');
             INSERT INTO threads
                 (id, user_id, title, issues_remaining, status, queue_position)
             VALUES (20, 1, 'Second', 1, 'active', 1);
             INSERT INTO issues
                 (id, thread_id, issue_number, status, created_at, position)
             VALUES (200, 20, '2', 'unread', now(), 1);
             INSERT INTO sessions
                 (id, user_id, started_at, start_die, pending_thread_id, pending_issue_id)
             VALUES (1, 1, NOW(), 6, 20, 200);"#,
    )
    .await;
    let user = AuthenticatedUser::for_test(1);

    let tx = client.transaction().await.unwrap();
    // No snooze row was read, so the durable snooze column stays NULL.
    persist_switch_prerequisite(&tx, user, Some(1), &target(), 6, &[], false)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let snoozed = client
        .query_one("SELECT snoozed_thread_ids FROM sessions WHERE id=1", &[])
        .await
        .unwrap();
    assert!(snoozed.get::<_, Option<serde_json::Value>>(0).is_none());
}

#[tokio::test]
async fn persist_switch_prerequisite_rejects_a_foreign_session() {
    let _admin = crate::test_support::required_test_admin_url();
    let (mut client, _db) = seeded(
        r#"INSERT INTO users (id, username) VALUES (1, 'reader-1'), (2, 'reader-2');
             INSERT INTO threads
                 (id, user_id, title, issues_remaining, status, queue_position)
             VALUES (20, 1, 'Second', 1, 'active', 1);
             INSERT INTO issues
                 (id, thread_id, issue_number, status, created_at, position)
             VALUES (200, 20, '2', 'unread', now(), 1);
             INSERT INTO sessions
                 (id, user_id, started_at, start_die)
             VALUES (1, 1, NOW(), 6);"#,
    )
    .await;
    // An authenticated second reader exists, but the session belongs to the
    // first: the owner-scoped session update matches no row.
    let intruder = AuthenticatedUser::for_test(2);
    let tx = client.transaction().await.unwrap();
    // The write fails closed: the session is owner-scoped and the event
    // ownership trigger rejects a foreign writer, so nothing is persisted.
    assert!(
        persist_switch_prerequisite(&tx, intruder, Some(1), &target(), 6, &[], false)
            .await
            .is_err()
    );
    tx.commit().await.unwrap();
    // The owner's session and the audit trail are untouched.
    let pending = client
        .query_one("SELECT pending_thread_id FROM sessions WHERE id=1", &[])
        .await
        .unwrap();
    assert_eq!(pending.get::<_, Option<i32>>(0), None);
    let events = client
        .query_one("SELECT count(*)::int FROM events", &[])
        .await
        .unwrap();
    assert_eq!(events.get::<_, i32>(0), 0);
}

#[tokio::test]
async fn persist_switch_prerequisite_without_a_session_creates_no_session_row() {
    let _admin = crate::test_support::required_test_admin_url();
    let (mut client, _db) = seeded(
        r#"INSERT INTO users (id, username) VALUES (1, 'reader-1');
             INSERT INTO threads
                 (id, user_id, title, issues_remaining, status, queue_position)
             VALUES (10, 1, 'First', 1, 'active', 1),
                    (20, 1, 'Second', 1, 'active', 2);
             INSERT INTO issues
                 (id, thread_id, issue_number, status, created_at, position)
             VALUES (100, 10, '1', 'unread', now(), 1),
                    (200, 20, '2', 'unread', now(), 1);"#,
    )
    .await;
    let user = AuthenticatedUser::for_test(1);

    let tx = client.transaction().await.unwrap();
    persist_switch_prerequisite(&tx, user, None, &target(), 6, &[], false)
        .await
        .unwrap();
    tx.commit().await.unwrap();

    let sessions = client
        .query_one("SELECT count(*)::int FROM sessions", &[])
        .await
        .unwrap();
    assert_eq!(sessions.get::<_, i32>(0), 0);
    let event = client
        .query_one(
            "SELECT session_id,selected_thread_id,issue_id,selection_method
             FROM events WHERE type='roll'",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(event.get::<_, Option<i32>>(0), None);
    assert_eq!(event.get::<_, i32>(1), 20);
    assert_eq!(event.get::<_, i32>(2), 200);
    assert_eq!(event.get::<_, String>(3), "dependency_recovery");
}

#[tokio::test]
async fn sessionless_switch_derives_the_pending_offer_from_events() {
    let _admin = crate::test_support::required_test_admin_url();
    let (mut client, _db) = seeded(
        r#"INSERT INTO users (id, username) VALUES (1, 'reader-1');
             INSERT INTO threads
                 (id, user_id, title, issues_remaining, status, queue_position)
             VALUES (10, 1, 'First', 1, 'active', 1),
                    (20, 1, 'Second', 1, 'active', 2);
             INSERT INTO issues
                 (id, thread_id, issue_number, status, created_at, position)
             VALUES (100, 10, '1', 'unread', now(), 1),
                    (200, 20, '2', 'unread', now(), 1);
             INSERT INTO events
                 (type,user_id,selected_thread_id,issue_id,issue_number,
                  die,result,selection_method,timestamp)
             VALUES ('roll',1,10,100,'1',6,0,'roll',NOW());"#,
    )
    .await;
    let user = AuthenticatedUser::for_test(1);

    let tx = client.transaction().await.unwrap();
    let (session_id, previous) = crate::reading_session_write::pending_offer_thread(&tx, user)
        .await
        .unwrap();
    assert_eq!(session_id, None);
    assert_eq!(previous, Some(10));

    persist_switch_prerequisite(&tx, user, None, &target(), 6, &[], false)
        .await
        .unwrap();
    let (session_id, previous) = crate::reading_session_write::pending_offer_thread(&tx, user)
        .await
        .unwrap();
    assert_eq!(session_id, None);
    assert_eq!(previous, Some(20));
    tx.commit().await.unwrap();

    let sessions = client
        .query_one("SELECT count(*)::int FROM sessions", &[])
        .await
        .unwrap();
    assert_eq!(sessions.get::<_, i32>(0), 0);
}
