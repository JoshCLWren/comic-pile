#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #8313: reader_history_issues / reader_history_threads archive id columns.
//!
//! Focused DB tests: archive rows survive deletion of every referenced live
//! row, and no #7598 legacy marker remains on the resolved columns.

use comicpile_roll_service::db;
use comicpile_roll_service::test_support;

#[tokio::test]
async fn reader_history_issues_archive_survives_referenced_deletions() {
    let state = test_support::test_state(1)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let _guard = test_support::reset_for_test(&state).await;
    let conn = db::checkout(&state).await.expect("connection");

    let user_id: i32 = conn
        .query_one(
            "INSERT INTO users (username, email, password_hash) \
             VALUES ('rh-issues', 'rh-issues@example.com', 'hash') RETURNING id",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    let thread_id: i32 = conn
        .query_one(
            "INSERT INTO threads (title, format, issues_remaining, queue_position, status, \
                 user_id, created_at, total_issues, reading_progress, is_blocked) \
             VALUES ('RH Issues', 'comic', 1, 1, 'active', $1, now(), 1, 'in_progress', false) \
             RETURNING id",
            &[&user_id],
        )
        .await
        .unwrap()
        .get(0);
    let issue_id: i32 = conn
        .query_one(
            "INSERT INTO issues (thread_id, issue_number, status, created_at, position) \
             VALUES ($1, '1', 'unread', now(), 1) RETURNING id",
            &[&thread_id],
        )
        .await
        .unwrap()
        .get(0);

    let record_id: i64 = conn
        .query_one(
            "INSERT INTO reader_history_records (source_table, source_id, operation, reason) \
             VALUES ('issues', $1, 'delete', 'test') RETURNING id",
            &[&(issue_id as i64)],
        )
        .await
        .unwrap()
        .get(0);

    conn.execute(
        "INSERT INTO reader_history_issues (history_record_id, reason, archived_at, id, thread_id, \
             issue_number, status, created_at, \"position\") \
         VALUES ($1, 'test', now(), $2, $3, '1', 'unread', now(), 1)",
        &[
            &record_id,
            &issue_id,
            &thread_id,
        ],
    )
    .await
    .unwrap();

    // Delete every referenced live row; archive row must survive.
    conn.execute("DELETE FROM issues WHERE id = $1", &[&issue_id])
        .await
        .unwrap();
    conn.execute("DELETE FROM threads WHERE id = $1", &[&thread_id])
        .await
        .unwrap();

    let count: i64 = conn
        .query_one(
            "SELECT count(*) FROM reader_history_issues WHERE history_record_id = $1",
            &[&record_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(count, 1, "archive row must survive referenced deletions");
}

#[tokio::test]
async fn reader_history_threads_archive_survives_referenced_deletions() {
    let state = test_support::test_state(1)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let _guard = test_support::reset_for_test(&state).await;
    let conn = db::checkout(&state).await.expect("connection");

    let user_id: i32 = conn
        .query_one(
            "INSERT INTO users (username, email, password_hash) \
             VALUES ('rh-threads', 'rh-threads@example.com', 'hash') RETURNING id",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    let thread_id: i32 = conn
        .query_one(
            "INSERT INTO threads (title, format, issues_remaining, queue_position, status, \
                 user_id, created_at, total_issues, reading_progress, is_blocked) \
             VALUES ('RH Threads', 'comic', 1, 1, 'active', $1, now(), 1, 'in_progress', false) \
             RETURNING id",
            &[&user_id],
        )
        .await
        .unwrap()
        .get(0);
    let issue_id: i32 = conn
        .query_one(
            "INSERT INTO issues (thread_id, issue_number, status, created_at, position) \
             VALUES ($1, '1', 'unread', now(), 1) RETURNING id",
            &[&thread_id],
        )
        .await
        .unwrap()
        .get(0);

    let record_id: i64 = conn
        .query_one(
            "INSERT INTO reader_history_records (source_table, source_id, operation, reason) \
             VALUES ('threads', $1, 'delete', 'test') RETURNING id",
            &[&(thread_id as i64)],
        )
        .await
        .unwrap()
        .get(0);

    conn.execute(
        "INSERT INTO reader_history_threads (history_record_id, reason, archived_at, id, user_id, title, \
             format, status, created_at, next_unread_issue_id, total_issues, reading_progress) \
         VALUES ($1, 'test', now(), $2, $3, 'RH Threads', 'comic', 'active', now(), $4, 1, 'in_progress')",
        &[
            &record_id,
            &thread_id,
            &user_id,
            &issue_id,
        ],
    )
    .await
    .unwrap();

    conn.execute("DELETE FROM issues WHERE id = $1", &[&issue_id])
        .await
        .unwrap();
    conn.execute("DELETE FROM threads WHERE id = $1", &[&thread_id])
        .await
        .unwrap();
    conn.execute("DELETE FROM users WHERE id = $1", &[&user_id])
        .await
        .unwrap();

    let count: i64 = conn
        .query_one(
            "SELECT count(*) FROM reader_history_threads WHERE history_record_id = $1",
            &[&record_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(count, 1, "archive row must survive referenced deletions");
}

#[tokio::test]
async fn reader_history_archive_columns_have_no_legacy_7598_marker() {
    let state = test_support::test_state(1)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let _guard = test_support::reset_for_test(&state).await;
    let conn = db::checkout(&state).await.expect("connection");

    let columns = [
        ("reader_history_issues", "id"),
        ("reader_history_issues", "thread_id"),
        ("reader_history_issues", "catalog_issue_id"),
        ("reader_history_issues", "merged_into_issue_id"),
        ("reader_history_issues", "global_issue_mapping_id"),
        ("reader_history_threads", "id"),
        ("reader_history_threads", "user_id"),
        ("reader_history_threads", "catalog_series_id"),
        ("reader_history_threads", "global_series_mapping_id"),
        ("reader_history_threads", "queue_exclusion_group_id"),
        ("reader_history_threads", "next_unread_issue_id"),
    ];
    for (table, column) in columns {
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
            "{table}.{column} still carries legacy: #7598"
        );
    }
}

#[tokio::test]
async fn archive_writer_derives_control_mode_for_pre_control_mode_context() {
    // Regression: the FK migrations redefine reader_history_archive_typed.
    // A stale writer copy dropped the control_mode derivation, so a legacy
    // context with no control_mode key was skipped instead of archived with
    // control_mode 'legacy'.
    let state = test_support::test_state(1)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let _guard = test_support::reset_for_test(&state).await;
    let conn = db::checkout(&state).await.expect("connection");

    let user_id: i32 = conn
        .query_one(
            "INSERT INTO users (username, email, password_hash) \
             VALUES ('rh-mode', 'rh-mode@example.com', 'hash') RETURNING id",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    let thread_id: i32 = conn
        .query_one(
            "INSERT INTO threads (title, format, issues_remaining, queue_position, status, \
                 user_id, created_at, total_issues, reading_progress, is_blocked) \
             VALUES ('RH Mode', 'comic', 1, 1, 'active', $1, now(), 1, 'in_progress', false) \
             RETURNING id",
            &[&user_id],
        )
        .await
        .unwrap()
        .get(0);
    let record_id: i64 = conn
        .query_one(
            "INSERT INTO reader_history_records (source_table, source_id, operation, reason) \
             VALUES ('events', 900002, 'delete', 'test') RETURNING id",
            &[],
        )
        .await
        .unwrap()
        .get(0);

    let row = serde_json::json!({
        "id": 900002,
        "type": "roll",
        "timestamp": "2026-08-27T12:55:57+00:00",
        "user_id": user_id,
        "thread_id": thread_id,
        "rolling_recommendation_context": {
            "schema_version": 1,
            "algorithm_version": "legacy",
            "die_size": 8,
            "selected_queue_position": 1,
            "bounded_candidate_ids": [thread_id],
            "selected_index": 0,
            "selection_method": "momentum"
        }
    });
    // The writer is not executable by the restricted test role; call it on
    // an admin connection to the same cloned database, like the recopy test.
    let db_name: String = conn
        .query_one("SELECT current_database()", &[])
        .await
        .unwrap()
        .get(0);
    drop(conn);
    let base_url = std::env::var("RUST_ROLL_TEST_DATABASE_URL")
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let base = base_url
        .rsplit_once('/')
        .map(|(prefix, _)| prefix.to_string())
        .unwrap_or(base_url);
    let (client, connection) =
        tokio_postgres::connect(&format!("{base}/{db_name}"), tokio_postgres::NoTls)
            .await
            .expect("connect admin");
    tokio::spawn(async move {
        let _ = connection.await;
    });

    client
        .execute(
            "SELECT public.reader_history_archive_typed($1, 'events', 'test', now(), $2)",
            &[&record_id, &row],
        )
        .await
        .unwrap();

    let control_mode: String = client
        .query_one(
            "SELECT control_mode FROM reader_history_event_rolling_recommendation_contexts \
             WHERE history_record_id = $1",
            &[&record_id],
        )
        .await
        .expect("legacy context without control_mode must still be archived")
        .get(0);
    assert_eq!(control_mode, "legacy");
}
