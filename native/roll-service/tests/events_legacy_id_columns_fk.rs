#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #8311 (part of #7598): the seven events legacy id columns have real FKs
//! with explicit ON DELETE SET NULL policies, leading indexes, and no
//! legacy: #7598 comments. Orphaned references are refused.

use comicpile_roll_service::{db, test_support};

fn event_columns() -> &'static [&'static str] {
    &[
        "snoozed_thread_id",
        "dice_command_thread_id",
        "dice_command_issue_id",
        "undo_snapshot_id",
        "repair_prerequisite_id",
        "repair_list_id",
        "repair_issue_id",
    ]
}

#[tokio::test]
async fn events_legacy_id_columns_have_fks_with_set_null() {
    let state = test_support::test_state(1)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let _guard = test_support::reset_for_test(&state).await;
    let conn = db::checkout(&state).await.expect("guard connection");

    for column in event_columns() {
        let fk: Option<String> = conn
            .query_one(
                "SELECT conname
                 FROM pg_constraint
                 WHERE conrelid = 'public.events'::regclass
                   AND conname = $1::text",
                &[&format!("events_{column}_fkey")],
            )
            .await
            .expect("fk constraint query")
            .get(0);
        assert!(
            fk.is_some(),
            "events.{column} must have a real foreign key"
        );

        let del: Option<String> = conn
            .query_one(
                "SELECT pg_get_constraintdef(oid)
                 FROM pg_constraint
                 WHERE conrelid = 'public.events'::regclass
                   AND conname = $1::text",
                &[&format!("events_{column}_fkey")],
            )
            .await
            .expect("fk definition query")
            .get(0);
        assert!(
            del.as_deref().is_some_and(|d| d.to_ascii_uppercase().contains("ON DELETE SET NULL")),
            "events.{column} FK must use ON DELETE SET NULL, got {del:?}"
        );
    }
}

#[tokio::test]
async fn events_legacy_id_columns_have_leading_indexes() {
    let state = test_support::test_state(1)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let _guard = test_support::reset_for_test(&state).await;
    let conn = db::checkout(&state).await.expect("guard connection");

    for column in event_columns() {
        let idx: i64 = conn
            .query_one(
                "SELECT count(*)::bigint
                 FROM pg_index i
                 JOIN pg_class c ON c.oid = i.indrelid
                 WHERE c.relname = 'events'
                   AND i.indisvalid
                   AND i.indkey[0] = (
                       SELECT a.attnum
                       FROM pg_attribute a
                       WHERE a.attrelid = c.oid
                         AND a.attname = $1::text
                   )",
                &[column],
            )
            .await
            .expect("index query")
            .get(0);
        assert!(
            idx > 0,
            "events.{column} must have a leading FK index"
        );
    }
}

#[tokio::test]
async fn events_legacy_id_column_comments_are_removed() {
    let state = test_support::test_state(1)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let _guard = test_support::reset_for_test(&state).await;
    let conn = db::checkout(&state).await.expect("guard connection");

    for column in event_columns() {
        let comment: Option<String> = conn
            .query_one(
                "SELECT col_description('public.events'::regclass, a.attnum)
                 FROM pg_attribute a
                 WHERE a.attrelid = 'public.events'::regclass
                   AND a.attname = $1::text",
                &[column],
            )
            .await
            .expect("comment query")
            .get(0);
        assert!(
            comment.is_none(),
            "events.{column} legacy comment must be removed, got {comment:?}"
        );
    }
}

#[tokio::test]
async fn events_legacy_id_columns_reject_orphaned_references() {
    let state = test_support::test_state(1)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let _guard = test_support::reset_for_test(&state).await;
    let conn = db::checkout(&state).await.expect("guard connection");

    // Seed the subjects every FK points to.
    conn.batch_execute(
        "INSERT INTO users (id, username) VALUES (1, 'reader-1');
         INSERT INTO threads (id, user_id, title, format, status, issues_remaining, queue_position, created_at)
           VALUES (101, 1, 'Saga', 'trade', 'active', 3, 1, now());
         INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
           VALUES (1001, 101, '1', 'unread', now(), 1);
         INSERT INTO snapshots (id, user_id, created_at, snapshot_kind, schema_version, expires_at)
           VALUES (5001, 1, now(), 'delta', 2, now() + interval '90 days');
         INSERT INTO dependencies (id, created_at, source_issue_id, target_issue_id, origin, note, classification, provenance)
           VALUES (7001, now(), 1001, 1001, 'reader', NULL, NULL, NULL);
         INSERT INTO custom_cbl_lists (id, user_id, name, created_at, updated_at)
           VALUES (8001, 1, 'List', now(), now());",
    )
    .await
    .expect("seed subjects");

    // Every column rejects a referenced id that does not exist.
    for (column, bad_value, bad_table) in [
        ("snoozed_thread_id", 99999_i32, "threads"),
        ("dice_command_thread_id", 99999_i32, "threads"),
        ("dice_command_issue_id", 99999_i32, "issues"),
        ("undo_snapshot_id", 99999_i32, "snapshots"),
        ("repair_prerequisite_id", 99999_i32, "dependencies"),
        ("repair_list_id", 99999_i32, "custom_cbl_lists"),
        ("repair_issue_id", 99999_i32, "issues"),
    ] {
        let err = conn
            .execute(
                &format!(
                    "INSERT INTO events (type, timestamp, user_id, {column})
                     VALUES ('roll', now(), 1, $1::int)",
                    column = column
                ),
                &[&bad_value],
            )
            .await
            .unwrap_err();
        assert!(
            err.code().map(|c| c.code()) == Some("23503"),
            "inserting orphaned {column} referencing {bad_table} must violate the FK, got {err:?}"
        );
    }
}

#[tokio::test]
async fn events_legacy_id_columns_null_on_delete_subject() {
    let state = test_support::test_state(1)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let _guard = test_support::reset_for_test(&state).await;
    let conn = db::checkout(&state).await.expect("guard connection");

    conn.batch_execute(
        "INSERT INTO users (id, username) VALUES (1, 'reader-1'), (2, 'reader-2');
         INSERT INTO threads (id, user_id, title, format, status, issues_remaining, queue_position, created_at)
           VALUES (101, 1, 'Saga', 'trade', 'active', 3, 1, now()),
                  (102, 2, 'Other', 'trade', 'active', 3, 1, now());
         INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
           VALUES (1001, 101, '1', 'unread', now(), 1),
                  (1002, 102, '1', 'unread', now(), 1);
         INSERT INTO snapshots (id, user_id, created_at, snapshot_kind, schema_version, expires_at)
           VALUES (5001, 1, now(), 'delta', 2, now() + interval '90 days');
         INSERT INTO dependencies (id, created_at, source_issue_id, target_issue_id, origin, note, classification, provenance)
           VALUES (7001, now(), 1001, 1001, 'reader', NULL, NULL, NULL);
         INSERT INTO custom_cbl_lists (id, user_id, name, created_at, updated_at)
           VALUES (8001, 1, 'List', now(), now());
         INSERT INTO events (id, type, timestamp, user_id,
                             snoozed_thread_id, dice_command_thread_id, dice_command_issue_id,
                             undo_snapshot_id, repair_prerequisite_id, repair_list_id, repair_issue_id)
           VALUES (1, 'roll', now(), 1,
                   101, 101, 1001,
                   5001, 7001, 8001, 1001);",
    )
    .await
    .expect("seed event");

    // Deleting each referenced subject nulls the link but preserves the event row.
    conn.execute("DELETE FROM public.threads WHERE id = 101", &[])
        .await
        .expect("delete thread 101");
    conn.execute("DELETE FROM public.snapshots WHERE id = 5001", &[])
        .await
        .expect("delete snapshot 5001");
    conn.execute("DELETE FROM public.dependencies WHERE id = 7001", &[])
        .await
        .expect("delete dependency 7001");
    conn.execute("DELETE FROM public.custom_cbl_lists WHERE id = 8001", &[])
        .await
        .expect("delete list 8001");
    conn.execute("DELETE FROM public.issues WHERE id = 1001", &[])
        .await
        .expect("delete issue 1001");

    let remaining: i64 = conn
        .query_one("SELECT count(*)::bigint FROM public.events WHERE id = 1", &[])
        .await
        .expect("event count query")
        .get(0);
    assert_eq!(remaining, 1, "event row must survive subject deletion");

    for column in event_columns() {
        let value: Option<i32> = conn
            .query_one(
                &format!("SELECT {column} FROM public.events WHERE id = 1"),
                &[],
            )
            .await
            .unwrap_or_else(|_| panic!("{column} query"))
            .get(0);
        assert_eq!(
            value, None,
            "events.{column} must be NULL after its subject is deleted"
        );
    }
}
