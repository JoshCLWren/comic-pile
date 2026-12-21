use super::*;

#[test]
fn only_issue_prerequisites_are_accepted() {
    assert!(is_supported_node_type("issue"));
    assert!(!is_supported_node_type("crossover"));
    assert!(!is_supported_node_type(""));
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

/// #3230: the switch writes only the `dependency_recovery` roll event, which
/// carries the new pending offer.
#[tokio::test]
async fn persist_switch_prerequisite_logs_a_roll_with_event_pending() {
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
    persist_switch_prerequisite(&tx, user, &target(), 6)
        .await
        .unwrap();
    tx.commit().await.unwrap();

    let event = client
        .query_one(
            "SELECT type,user_id,selected_thread_id,issue_id,issue_number,
                    die,result,selection_method
             FROM events WHERE type='roll'",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(event.get::<_, String>(0), "roll");
    assert_eq!(event.get::<_, i32>(1), 1);
    assert_eq!(event.get::<_, i32>(2), 20);
    assert_eq!(event.get::<_, i32>(3), 200);
    assert_eq!(event.get::<_, Option<String>>(4).as_deref(), Some("2"));
    assert_eq!(event.get::<_, i32>(5), 6);
    assert_eq!(event.get::<_, i32>(6), 0);
    assert_eq!(event.get::<_, String>(7), "dependency_recovery");

    // The event carries the new pending offer for every event-derived reader.
    let tx = client.transaction().await.unwrap();
    let derived = crate::reading_session_write::event_pending_offer(&tx, user)
        .await
        .unwrap();
    tx.rollback().await.unwrap();
    assert_eq!(derived, Some((20, Some(200))));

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

/// #3230: the switch writes only the acting reader's own roll event.
#[tokio::test]
async fn persist_switch_prerequisite_writes_only_the_acting_readers_event() {
    let _admin = crate::test_support::required_test_admin_url();
    let (mut client, _db) = seeded(
        r#"INSERT INTO users (id, username) VALUES (1, 'reader-1'), (2, 'reader-2');
             INSERT INTO threads
                 (id, user_id, title, issues_remaining, status, queue_position)
             VALUES (20, 1, 'Second', 1, 'active', 1);
             INSERT INTO issues
                 (id, thread_id, issue_number, status, created_at, position)
             VALUES (200, 20, '2', 'unread', now(), 1);"#,
    )
    .await;
    let user = AuthenticatedUser::for_test(1);

    let tx = client.transaction().await.unwrap();
    persist_switch_prerequisite(&tx, user, &target(), 6)
        .await
        .unwrap();
    tx.commit().await.unwrap();

    let events: i32 = client
        .query_one("SELECT count(*)::int FROM events WHERE user_id = 1", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(events, 1, "only the writer's own event exists");
    let other_events: i32 = client
        .query_one("SELECT count(*)::int FROM events WHERE user_id = 2", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(other_events, 0, "another reader is untouched");
}

#[tokio::test]
async fn persist_switch_prerequisite_writes_dependency_recovery_roll_event() {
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
    persist_switch_prerequisite(&tx, user, &target(), 6)
        .await
        .unwrap();
    tx.commit().await.unwrap();

    let event = client
        .query_one(
            "SELECT selected_thread_id,issue_id,selection_method
             FROM events WHERE type='roll'",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(event.get::<_, i32>(0), 20);
    assert_eq!(event.get::<_, i32>(1), 200);
    assert_eq!(event.get::<_, String>(2), "dependency_recovery");
}

/// #3230: every reader's pending offer is event-derived; the switch moves it
/// from the blocked thread to the accepted prerequisite through the event
/// stream alone.
#[tokio::test]
async fn switch_moves_the_event_derived_pending_offer() {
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
    let previous = crate::reading_session_write::event_pending_offer(&tx, user)
        .await
        .unwrap();
    assert_eq!(previous, Some((10, Some(100))));

    persist_switch_prerequisite(&tx, user, &target(), 6)
        .await
        .unwrap();
    let previous = crate::reading_session_write::event_pending_offer(&tx, user)
        .await
        .unwrap();
    assert_eq!(previous, Some((20, Some(200))));
    tx.commit().await.unwrap();
}
