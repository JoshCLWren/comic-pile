use super::write;
use crate::auth::AuthenticatedUser;

/// Reset the canonical Alembic schema, seed `statements`, and hold the lock.
async fn seeded(
    url: &str,
    statements: &str,
) -> (tokio_postgres::Client, tokio::sync::MutexGuard<'static, ()>) {
    let state = crate::test_support::test_state(2)
        .await
        .expect("disposable PostgreSQL required");
    let guard = crate::test_support::reset_for_test(&state).await;
    let (client, connection) = tokio_postgres::connect(url, tokio_postgres::NoTls)
        .await
        .expect("disposable Postgres");
    tokio::spawn(async move {
        let _ = connection.await;
    });
    client
        .batch_execute(statements)
        .await
        .expect("seed canonical schema");
    (client, guard)
}

/// #8275: legacy-only context rows (pre-typed-columns) must produce the same
/// offer/explanation output as rows with typed columns populated.
#[tokio::test]
async fn legacy_context_offer_replay_matches_typed_columns() {
    let _admin = crate::test_support::required_test_admin_url();
    let url = crate::test_support::database_url().await;
    let (client, _db) = seeded(
        &url,
        r#"INSERT INTO users (id, username) VALUES (1, 'reader-1');
             INSERT INTO threads
                 (id, user_id, title, issues_remaining, status, queue_position)
             VALUES (10, 1, 'First', 1, 'active', 1),
                    (77, 1, 'Snoozed', 1, 'active', 2);
             INSERT INTO issues
                 (id, thread_id, issue_number, status, created_at, position)
             VALUES (100, 10, '1', 'unread', now(), 1);"#,
    )
    .await;
    let user = AuthenticatedUser::for_test(1);
    let key = "roll-offer-legacy-typed-parity";

    // Legacy row: only JSON context, typed columns NULL (pre-migration shape).
    let legacy_context = serde_json::json!({
        "roll_offer_key": key,
        "snoozed_thread_id": 77,
        "face_landings": [6, 2],
        "resolving_face": 2,
        "direct_face": 2,
    })
    .to_string();
    client
        .execute(
            "INSERT INTO events
                (type, user_id, selected_thread_id, die, result, issue_id, issue_number, selection_method, context, timestamp, roll_offer_key)
             VALUES ('roll', $1, $2, 6, 2, $3, $4, 'rust_uniform', $5::text::json, now(), $6)",
            &[
                &1i32,
                &10i32,
                &100i32,
                &Some("1".to_string()),
                &legacy_context,
                &key,
            ],
        )
        .await
        .unwrap();

    let legacy = write::existing_offer(&client, user, key)
        .await
        .unwrap()
        .expect("legacy row should replay");
    assert_eq!(legacy.thread_id, 10);
    assert_eq!(legacy.die, 6);
    assert_eq!(legacy.result, 2);
    assert_eq!(legacy.issue_id, Some(100));
    assert_eq!(legacy.issue_number.as_deref(), Some("1"));
    assert_eq!(legacy.snoozed_thread_id, Some(77));
    assert_eq!(legacy.sequence.landings, vec![6, 2]);
    assert_eq!(legacy.sequence.resolving_face, 2);
    assert_eq!(legacy.sequence.direct_face, 2);

    // Typed row: same logical event, typed columns populated.
    let typed_key = "roll-offer-typed-8275-parity";
    let typed_context = serde_json::json!({
        "roll_offer_key": typed_key,
        "snoozed_thread_id": 77,
        "face_landings": [6, 2],
        "resolving_face": 2,
        "direct_face": 2,
    })
    .to_string();
    client
        .execute(
            "INSERT INTO events
                (type, user_id, selected_thread_id, die, result, issue_id, issue_number, selection_method, context, timestamp, roll_offer_key,
                 snoozed_thread_id, face_landings, resolving_face, direct_face)
             VALUES ('roll', $1, $2, 6, 2, $3, $4, 'rust_uniform', $5::text::json, now(), $6, $7, $8, $9, $10)",
            &[
                &1i32,
                &10i32,
                &100i32,
                &Some("1".to_string()),
                &typed_context,
                &typed_key,
                &77i32,
                &vec![6i32, 2i32],
                &2i32,
                &2i32,
            ],
        )
        .await
        .unwrap();

    let typed = write::existing_offer(&client, user, typed_key)
        .await
        .unwrap()
        .expect("typed row should replay");
    assert_eq!(typed.thread_id, legacy.thread_id);
    assert_eq!(typed.die, legacy.die);
    assert_eq!(typed.result, legacy.result);
    assert_eq!(typed.issue_id, legacy.issue_id);
    assert_eq!(typed.issue_number, legacy.issue_number);
    assert_eq!(typed.snoozed_thread_id, legacy.snoozed_thread_id);
    assert_eq!(typed.sequence.landings, legacy.sequence.landings);
    assert_eq!(typed.sequence.resolving_face, legacy.sequence.resolving_face);
    assert_eq!(typed.sequence.direct_face, legacy.sequence.direct_face);
}
