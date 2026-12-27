use super::*;
use axum::http::StatusCode;
use tokio_postgres::NoTls;

#[test]
fn validate_ladder_inputs_and_no_direct_read_transition() {
    assert!(validate("valid-client-001", &DiceCommand::ManualSelect { die: 2 }).is_ok());
    assert!(validate("valid-client-001", &DiceCommand::ManualSelect { die: 30 }).is_err());
    assert!(validate("short", &DiceCommand::Reset).is_err());
    assert!(validate(
        "valid-client-001",
        &DiceCommand::RollRating {
            thread_id: 10,
            issue_id: 100,
            rating: f64::NAN,
        },
    )
    .is_err());
    assert_eq!(
        dice_state::apply_action(12, DiceAction::DirectMarkRead),
        Ok(12)
    );
    assert_eq!(
        dice_state::apply_action(
            6,
            DiceAction::RollRating {
                rating: 4.0,
                liked_threshold: crate::preferences::DEFAULT_LIKED_THRESHOLD,
            },
        ),
        Ok(4)
    );
}

async fn connect(url: &str) -> Client {
    let (client, connection) = tokio_postgres::connect(url, NoTls)
        .await
        .expect("disposable Postgres");
    tokio::spawn(async move {
        let _ = connection.await;
    });
    client
}

/// Seed the canonical Alembic schema and hold it for one serialized test.
///
/// The unique receipt index these tests depend on is a real migration
/// (`ix_events_user_dice_command_key`), not a test-only fixture.
async fn seeded(url: &str) -> (Client, tokio::sync::MutexGuard<'static, ()>) {
    let state = crate::test_support::test_state(2)
        .await
        .expect("disposable PostgreSQL required");
    let guard = crate::test_support::reset_for_test(&state).await;
    let client = connect(url).await;
    client
        .batch_execute(
            "INSERT INTO users (id, username) VALUES (1, 'reader-1'), (2, 'reader-2'); \
             INSERT INTO threads (id, user_id, title, issues_remaining, status, \
                 queue_position) \
             VALUES (10, 1, 'First', 1, 'active', 1), \
                    (20, 2, 'Second', 1, 'active', 2); \
             INSERT INTO issues (id, thread_id, issue_number, status, created_at, position) \
             VALUES (100, 10, '1', 'unread', now(), 1), (200, 20, '1', 'unread', now(), 1);",
        )
        .await
        .expect("seed canonical schema");
    (client, guard)
}

#[tokio::test]
async fn concurrent_retries_are_exactly_once_and_other_commands_serialize() {
    let _admin = crate::test_support::required_test_admin_url();
    let url = crate::test_support::database_url().await;
    let (seed, _db) = seeded(&url).await;
    drop(seed);
    let mut first = connect(&url).await;
    let mut second = connect(&url).await;
    let cmd = DiceCommand::Reroll { thread_id: 10 };
    let (one, two) = tokio::join!(
        async {
            let tx = first.transaction().await.unwrap();
            let result = persist_in_transaction(
                &tx,
                AuthenticatedUser::for_test(1),
                "same-client-key-001",
                &cmd,
            )
            .await
            .unwrap();
            tx.commit().await.unwrap();
            result
        },
        async {
            let tx = second.transaction().await.unwrap();
            let result = persist_in_transaction(
                &tx,
                AuthenticatedUser::for_test(1),
                "same-client-key-001",
                &cmd,
            )
            .await
            .unwrap();
            tx.commit().await.unwrap();
            result
        }
    );
    assert_eq!(one.event_id, two.event_id);
    assert_eq!(one.die_before, 6);
    assert_eq!(one.die_after, 8);
    assert_ne!(one.replayed, two.replayed);
    let receipt = first
        .query_one(
            "SELECT dice_command_key, context->>'dice_command_key' FROM events WHERE id = $1",
            &[&one.event_id],
        )
        .await
        .unwrap();
    assert_eq!(receipt.get::<_, &str>(0), "same-client-key-001");
    assert_eq!(receipt.get::<_, &str>(1), "same-client-key-001");

    let mut third = connect(&url).await;
    let mut fourth = connect(&url).await;
    let (a, b) = tokio::join!(
        execute_standalone(
            &mut third,
            AuthenticatedUser::for_test(1),
            "other-client-key-002",
            &DiceCommand::ManualSelect { die: 12 },
        ),
        execute_standalone(
            &mut fourth,
            AuthenticatedUser::for_test(1),
            "other-client-key-003",
            &DiceCommand::Reset,
        )
    );
    let a = a.unwrap();
    let b = b.unwrap();
    assert_ne!(a.event_id, b.event_id);
    assert!(
        (a.die_before == 8 && b.die_before == 12 && b.die_after == 6)
            || (b.die_before == 8 && a.die_before == 6 && a.die_after == 12)
    );
    let client = connect(&url).await;
    let count: i64 = client
        .query_one("SELECT COUNT(*) FROM events WHERE user_id = 1", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(count, 3);
}

#[tokio::test]
async fn owner_checks_lock_references_through_commit() {
    let _admin = crate::test_support::required_test_admin_url();
    let url = crate::test_support::database_url().await;
    let (seed, _db) = seeded(&url).await;
    drop(seed);
    let mut writer = connect(&url).await;
    let transfer = connect(&url).await;
    let tx = writer.transaction().await.unwrap();

    let result = persist_in_transaction(
        &tx,
        AuthenticatedUser::for_test(1),
        "owner-transfer-001",
        &DiceCommand::RollRating {
            thread_id: 10,
            issue_id: 100,
            rating: 4.5,
        },
    )
    .await
    .unwrap();
    assert_eq!(result.die_after, 4);

    // An owner check without a held row lock would let this transfer
    // race between validation and the event commit.
    transfer
        .batch_execute("SET lock_timeout = '250ms'")
        .await
        .unwrap();
    let err = transfer
        .execute("UPDATE threads SET user_id = 2 WHERE id = 10", &[])
        .await
        .unwrap_err();
    assert_eq!(
        err.code(),
        Some(&tokio_postgres::error::SqlState::LOCK_NOT_AVAILABLE)
    );
    let err = transfer
        .execute("UPDATE issues SET thread_id = 20 WHERE id = 100", &[])
        .await
        .unwrap_err();
    assert_eq!(
        err.code(),
        Some(&tokio_postgres::error::SqlState::LOCK_NOT_AVAILABLE)
    );

    tx.commit().await.unwrap();
    transfer
        .batch_execute("SET lock_timeout = 0")
        .await
        .unwrap();
    transfer
        .execute("UPDATE threads SET user_id = 2 WHERE id = 10", &[])
        .await
        .unwrap();

    let mut retry = connect(&url).await;
    let tx = retry.transaction().await.unwrap();
    let err = persist_in_transaction(
        &tx,
        AuthenticatedUser::for_test(1),
        "owner-transfer-002",
        &DiceCommand::Reroll { thread_id: 10 },
    )
    .await
    .unwrap_err();
    assert_eq!(err.status(), StatusCode::NOT_FOUND);
    tx.rollback().await.unwrap();
}

#[tokio::test]
async fn rejects_cross_user_references_key_conflicts_and_invalid_rating() {
    let _admin = crate::test_support::required_test_admin_url();
    let url = crate::test_support::database_url().await;
    let (seed, _db) = seeded(&url).await;
    drop(seed);
    let mut client = connect(&url).await;
    let user = AuthenticatedUser::for_test(1);

    let tx = client.transaction().await.unwrap();
    let foreign = persist_in_transaction(
        &tx,
        user,
        "foreign-thread-001",
        &DiceCommand::Reroll { thread_id: 20 },
    )
    .await
    .unwrap_err();
    assert_eq!(foreign.status(), StatusCode::NOT_FOUND);
    tx.rollback().await.unwrap();

    let tx = client.transaction().await.unwrap();
    let foreign_issue = persist_in_transaction(
        &tx,
        user,
        "foreign-issue-001",
        &DiceCommand::RollRating {
            thread_id: 10,
            issue_id: 200,
            rating: 4.5,
        },
    )
    .await
    .unwrap_err();
    assert_eq!(foreign_issue.status(), StatusCode::NOT_FOUND);
    tx.rollback().await.unwrap();

    let result = execute_standalone(
        &mut client,
        user,
        "collision-key-001",
        &DiceCommand::ManualSelect { die: 4 },
    )
    .await
    .unwrap();
    assert_eq!(result.die_after, 4);
    let conflict = execute_standalone(
        &mut client,
        user,
        "collision-key-001",
        &DiceCommand::ManualSelect { die: 20 },
    )
    .await
    .unwrap_err();
    assert_eq!(conflict.status(), StatusCode::CONFLICT);
    let replay = execute_standalone(
        &mut client,
        user,
        "collision-key-001",
        &DiceCommand::ManualSelect { die: 4 },
    )
    .await
    .unwrap();
    assert_eq!(replay.event_id, result.event_id);
    assert!(replay.replayed);
}

#[tokio::test]
async fn idempotency_keys_are_scoped_to_the_reader() {
    let _admin = crate::test_support::required_test_admin_url();
    let url = crate::test_support::database_url().await;
    let (seed, _db) = seeded(&url).await;
    drop(seed);
    let mut client = connect(&url).await;
    let alice = AuthenticatedUser::for_test(1);
    let bob = AuthenticatedUser::for_test(2);

    let alice_receipt = execute_standalone(
        &mut client,
        alice,
        "shared-client-key-001",
        &DiceCommand::ManualSelect { die: 4 },
    )
    .await
    .unwrap();
    // The same key text and command from a different reader is a distinct
    // action and must not replay the first reader's receipt.
    let bob_receipt = execute_standalone(
        &mut client,
        bob,
        "shared-client-key-001",
        &DiceCommand::ManualSelect { die: 4 },
    )
    .await
    .unwrap();
    assert_ne!(alice_receipt.event_id, bob_receipt.event_id);
    assert!(!bob_receipt.replayed);
    assert_eq!(bob_receipt.die_after, 4);
}

#[tokio::test]
async fn undo_dice_backfill_copies_only_gaps_and_preserves_dice_replay() {
    let _admin = crate::test_support::required_test_admin_url();
    let url = crate::test_support::database_url().await;
    let (mut client, _db) = seeded(&url).await;
    let migration = include_str!(
        "../../../migrate/migrations/U1798292210__event_context_backfill_undo_dice.sql"
    );
    let legacy = r#"{"dice_command_key":"legacy-dice-7923","dice_command":{"kind":"manual_select","die":12},"undone_by_snapshot_id":45,"undo_of_issue_read_operation":4294967338,"kept":"yes"}"#;
    let event_id: i32 = client
        .query_one(
            "INSERT INTO events (user_id, type, timestamp, die, die_after, context)
             VALUES (1, 'manual_die', NOW(), 6, 12, $1::text::json) RETURNING id",
            &[&legacy],
        )
        .await
        .unwrap()
        .get(0);
    let preexisting = client
        .query_one(
            r#"INSERT INTO events (user_id, type, timestamp, context, undone_by_snapshot_id)
               VALUES (1, 'rate', NOW(), '{"undone_by_snapshot_id":44}'::json, 99)
               RETURNING id"#,
            &[],
        )
        .await
        .unwrap();
    let preexisting_id: i32 = preexisting.get(0);
    let before = client
        .query_one(
            "SELECT dice_command_key FROM events WHERE id = $1",
            &[&event_id],
        )
        .await
        .unwrap();
    assert_eq!(before.get::<_, Option<String>>(0), None);
    for _ in 0..2 {
        client.batch_execute(migration).await.unwrap();
        let row = client
            .query_one(
                "SELECT undone_by_snapshot_id, undo_of_issue_read_operation, dice_command_key,
                        context::text FROM events WHERE id = $1",
                &[&event_id],
            )
            .await
            .unwrap();
        assert_eq!(row.get::<_, i32>(0), 45);
        assert_eq!(row.get::<_, i64>(1), 4_294_967_338);
        assert_eq!(row.get::<_, &str>(2), "legacy-dice-7923");
        assert_eq!(row.get::<_, &str>(3), legacy);
        let row = client
            .query_one(
                "SELECT undone_by_snapshot_id FROM events WHERE id = $1",
                &[&preexisting_id],
            )
            .await
            .unwrap();
        assert_eq!(row.get::<_, i32>(0), 99);
    }

    // Drop only the legacy key in this fixture so a JSON-only replay cannot pass.
    client
        .execute(
            "UPDATE events SET context = (context::jsonb - 'dice_command_key')::json
             WHERE id = $1",
            &[&event_id],
        )
        .await
        .unwrap();
    let replay = execute_standalone(
        &mut client,
        AuthenticatedUser::for_test(1),
        "legacy-dice-7923",
        &DiceCommand::ManualSelect { die: 12 },
    )
    .await
    .unwrap();
    assert_eq!(
        replay,
        DiceMutation {
            event_id,
            die_before: 6,
            die_after: 12,
            replayed: true
        }
    );

    client
        .batch_execute(
            r#"INSERT INTO events (user_id, type, timestamp, context)
               VALUES (1, 'unsnooze', NOW(), '{"dice_command_key":"legacy-unsnooze-7923","dice_command":{"kind":"unsnooze","thread_id":10}}'::json),
                      (1, 'rate', NOW(), '{"undone_by_snapshot_id":"not-an-int"}'::json);"#,
        )
        .await
        .unwrap();
    let collision = execute_standalone(
        &mut client,
        AuthenticatedUser::for_test(1),
        "legacy-unsnooze-7923",
        &DiceCommand::Reset,
    )
    .await
    .unwrap_err();
    assert!(matches!(collision, ApiError::Conflict(_)));
    let invalid = client.batch_execute(migration).await.unwrap_err();
    assert_eq!(
        invalid.code(),
        Some(&tokio_postgres::error::SqlState::INVALID_TEXT_REPRESENTATION)
    );
}
