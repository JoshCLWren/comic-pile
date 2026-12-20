use crate::router;
use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use serde_json::json;
use tower::ServiceExt;

/// #4350 event-derived unsnooze: the newest snooze event alone restores
/// the roll and die for a reader with no live session row. The retired
/// bootstrap gate returned 404 ("No active session") here; unsnooze now
/// writes its sessionless event without creating a session.
#[tokio::test]
async fn unsnooze_without_a_session_restores_from_the_snooze_event() {
    let _admin = crate::test_support::required_test_admin_url();
    let state = crate::test_support::test_state(2)
        .await
        .expect("disposable PostgreSQL required");
    let _guard = crate::test_support::reset_for_test(&state).await;
    // Canonical pooled checkout (the reading_session test pattern), dropped
    // before the handler runs so the size-2 test pool cannot starve it.
    let connection = crate::db::checkout(&state)
        .await
        .expect("fixture connection");
    connection
        .batch_execute(
            r#"INSERT INTO users (id, username) VALUES (1, 'unsnooze-reader');
             INSERT INTO threads
                 (id, user_id, title, issues_remaining, status, queue_position)
             VALUES (10, 1, 'Saga', 1, 'active', 1);
             INSERT INTO issues
                 (id, thread_id, issue_number, status, created_at, position)
             VALUES (100, 10, '1', 'unread', now(), 1);
             INSERT INTO events (user_id, type, timestamp, die, thread_id)
             VALUES (1, 'snooze', NOW(), 6, 10);"#,
        )
        .await
        .expect("seed canonical schema");
    drop(connection);

    let app = router(state.clone());
    let token = jsonwebtoken::encode(
        &jsonwebtoken::Header::default(),
        &json!({
            "sub": "unsnooze-reader",
            "type": "access",
            "jti": "unsnooze-sessionless-token",
        }),
        &jsonwebtoken::EncodingKey::from_secret(crate::test_support::TEST_JWT_SECRET.as_bytes())
            .unwrap(),
    )
    .unwrap();
    let response = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v2/roll/unsnooze")
                .header("content-type", "application/json")
                .header("authorization", format!("Bearer {token}"))
                .header("cookie", "csrf_token=synthetic-test-csrf")
                .header("x-csrf-token", "synthetic-test-csrf")
                .body(Body::from(r#"{"thread_id":10}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let bytes = axum::body::to_bytes(response.into_body(), 4096)
        .await
        .expect("unsnooze body");
    let body: serde_json::Value = serde_json::from_slice(&bytes).expect("unsnooze JSON");
    assert_eq!(body["restored"], true);
    assert_eq!(body["die_size"], 6);

    let connection = crate::db::checkout(&state)
        .await
        .expect("assertion connection");
    let sessions: i64 = connection
        .query_one("SELECT count(*) FROM sessions WHERE user_id = 1", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(sessions, 0, "unsnooze must not initialize a session");
    let unsnoozes: i64 = connection
        .query_one(
            "SELECT count(*) FROM events WHERE user_id = 1 AND type = 'unsnooze'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(unsnoozes, 1);
}

/// #7628: a Roll Again writes its snooze with `clock_timestamp()` and its
/// replacement offer with `NOW()` (the transaction start), so the older snooze
/// carries the later timestamp. Unsnooze must order by event id, never by that
/// mixed timestamp, or it restores the passed series over the newer offer.
#[tokio::test]
async fn unsnooze_does_not_restore_a_series_superseded_by_roll_again() {
    let _admin = crate::test_support::required_test_admin_url();
    let state = crate::test_support::test_state(2)
        .await
        .expect("disposable PostgreSQL required");
    let _guard = crate::test_support::reset_for_test(&state).await;
    let connection = crate::db::checkout(&state)
        .await
        .expect("fixture connection");
    connection
        .batch_execute(
            r#"INSERT INTO users (id, username) VALUES (1, 'unsnooze-reader');
             INSERT INTO threads
                 (id, user_id, title, issues_remaining, status, queue_position)
             VALUES (10, 1, 'Passed series', 1, 'active', 1),
                    (11, 1, 'Reroll winner', 1, 'active', 2);
             INSERT INTO issues
                 (id, thread_id, issue_number, status, created_at, position)
             VALUES (100, 10, '1', 'unread', now(), 1),
                    (110, 11, '1', 'unread', now(), 1);
             -- Roll Again: the snooze is written first with clock_timestamp(),
             -- then the replacement offer with NOW() (earlier transaction time).
             INSERT INTO events (user_id, type, timestamp, die, thread_id)
             VALUES (1, 'snooze', clock_timestamp(), 6, 10);
             INSERT INTO events (user_id, type, timestamp, die, selected_thread_id)
             VALUES (1, 'roll', NOW(), 6, 11);"#,
        )
        .await
        .expect("seed canonical schema");
    drop(connection);

    let app = router(state.clone());
    let token = jsonwebtoken::encode(
        &jsonwebtoken::Header::default(),
        &json!({
            "sub": "unsnooze-reader",
            "type": "access",
            "jti": "unsnooze-superseded-token",
        }),
        &jsonwebtoken::EncodingKey::from_secret(crate::test_support::TEST_JWT_SECRET.as_bytes())
            .unwrap(),
    )
    .unwrap();
    let response = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v2/roll/unsnooze")
                .header("content-type", "application/json")
                .header("authorization", format!("Bearer {token}"))
                .header("cookie", "csrf_token=synthetic-test-csrf")
                .header("x-csrf-token", "synthetic-test-csrf")
                .body(Body::from(r#"{"thread_id":10}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let bytes = axum::body::to_bytes(response.into_body(), 4096)
        .await
        .expect("unsnooze body");
    let body: serde_json::Value = serde_json::from_slice(&bytes).expect("unsnooze JSON");
    assert_eq!(
        body["restored"], false,
        "the newer Roll Again offer wins over the passed series' snooze"
    );

    let connection = crate::db::checkout(&state)
        .await
        .expect("assertion connection");
    let unsnoozes: i64 = connection
        .query_one(
            "SELECT count(*) FROM events WHERE user_id = 1 AND type = 'unsnooze'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(unsnoozes, 0, "no restore event may be written");
}
