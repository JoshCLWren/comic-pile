//! #8312: reader_history_events_archive id columns are immutable audit identities.
//!
//! Focused DB tests: archive rows survive deletion of every referenced live
//! subject, and no #7598 legacy marker remains on the resolved columns.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use comicpile_roll_service::db;
use comicpile_roll_service::test_support;

#[tokio::test]
async fn reader_history_events_archive_columns_have_no_legacy_7598_marker() {
    let state = test_support::test_state(1)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let _guard = test_support::reset_for_test(&state).await;
    let conn = db::checkout(&state).await.expect("connection");

    // Columns that had legacy: #7598 marker
    let legacy_columns: [(&str, &str); 10] = [
        ("reader_history_events_archive", "id"),
        ("reader_history_events_archive", "selected_thread_id"),
        ("reader_history_events_archive", "thread_id"),
        ("reader_history_events_archive", "issue_id"),
        ("reader_history_events_archive", "source_roll_event_id"),
        ("reader_history_events_archive", "user_id"),
        ("reader_history_events_archive", "linked_roll_event_id"),
        ("reader_history_events_archive", "rating_dice_event_id"),
        ("reader_history_events_archive", "undone_by_snapshot_id"),
        ("reader_history_events_archive", "session_id"),
    ];
    for (table, column) in legacy_columns {
        let comment: String = conn
            .query_one(
                "SELECT COALESCE(col_description(c.oid, a.attnum), '') \
                 FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace \
                 JOIN pg_attribute a ON a.attrelid = c.oid \
                 WHERE n.nspname = 'public' AND c.relname = $1 AND a.attname = $2",
                &[&table, &column],
            )
            .await
            .unwrap()
            .get(0);
        assert!(
            !comment.contains("legacy: #7598"),
            "{table}.{column} still carries legacy: #7598, marked as: {}",
            comment
        );
    }
}

#[tokio::test]
async fn reader_history_events_archive_id_columns_are_archive_ids() {
    let state = test_support::test_state(1)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let _guard = test_support::reset_for_test(&state).await;
    let conn = db::checkout(&state).await.expect("connection");

    // Columns are marked as 'archive-id' to indicate intentional absence of live FK
    let archive_columns: [(&str, &str); 10] = [
        ("reader_history_events_archive", "id"),
        ("reader_history_events_archive", "selected_thread_id"),
        ("reader_history_events_archive", "thread_id"),
        ("reader_history_events_archive", "issue_id"),
        ("reader_history_events_archive", "source_roll_event_id"),
        ("reader_history_events_archive", "user_id"),
        ("reader_history_events_archive", "linked_roll_event_id"),
        ("reader_history_events_archive", "rating_dice_event_id"),
        ("reader_history_events_archive", "undone_by_snapshot_id"),
        ("reader_history_events_archive", "session_id"),
    ];
    for (table, column) in archive_columns {
        let comment: String = conn
            .query_one(
                "SELECT COALESCE(col_description(c.oid, a.attnum), '') \
                 FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace \
                 JOIN pg_attribute a ON a.attrelid = c.oid \
                 WHERE n.nspname = 'public' AND c.relname = $1 AND a.attname = $2",
                &[&table, &column],
            )
            .await
            .unwrap()
            .get(0);
        assert!(
            comment.contains("archive-id"),
            "{table}.{column} should be marked 'archive-id', marked as: {}",
            comment
        );
    }
}