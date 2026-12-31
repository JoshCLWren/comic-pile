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
    let merged_issue_id: i32 = conn
        .query_one(
            "INSERT INTO issues (thread_id, issue_number, status, created_at, position) \
             VALUES ($1, '2', 'unread', now(), 2) RETURNING id",
            &[&thread_id],
        )
        .await
        .unwrap()
        .get(0);
    let catalog_issue_id: i64 = conn
        .query_one(
            "INSERT INTO catalog_issues (external_id) VALUES ('ci-1') RETURNING id",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    let mapping_id: i32 = conn
        .query_one(
            "INSERT INTO global_comicvine_issue_mappings (issue_id) VALUES ($1) RETURNING id",
            &[&issue_id],
        )
        .await
        .unwrap()
        .get(0);

    let record_id: i64 = conn
        .query_one(
            "INSERT INTO reader_history_records (source_table, source_id, operation, reason, row_data) \
             VALUES ('issues', $1, 'delete', 'test', '{}'::jsonb) RETURNING id",
            &[&issue_id],
        )
        .await
        .unwrap()
        .get(0);

    conn.execute(
        "INSERT INTO reader_history_issues (history_record_id, reason, archived_at, id, thread_id, \
             issue_number, status, created_at, \"position\", catalog_issue_id, merged_into_issue_id, \
             global_issue_mapping_id) \
         VALUES ($1, 'test', now(), $2, $3, '1', 'unread', now(), 1, $4, $5, $6)",
        &[
            &record_id,
            &issue_id,
            &thread_id,
            &catalog_issue_id,
            &merged_issue_id,
            &mapping_id,
        ],
    )
    .await
    .unwrap();

    // Delete every referenced live row; archive row must survive.
    conn.execute("DELETE FROM global_comicvine_issue_mappings WHERE id = $1", &[&mapping_id])
        .await
        .unwrap();
    conn.execute("DELETE FROM catalog_issues WHERE id = $1", &[&catalog_issue_id])
        .await
        .unwrap();
    conn.execute("DELETE FROM issues WHERE id = $1", &[&merged_issue_id])
        .await
        .unwrap();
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
    let catalog_series_id: i64 = conn
        .query_one(
            "INSERT INTO catalog_series (external_id) VALUES ('cs-1') RETURNING id",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    let mapping_id: i32 = conn
        .query_one(
            "INSERT INTO global_comicvine_series_mappings (thread_id) VALUES ($1) RETURNING id",
            &[&thread_id],
        )
        .await
        .unwrap()
        .get(0);
    let group_id: i32 = conn
        .query_one(
            "INSERT INTO queue_exclusion_groups (name) VALUES ('g1') RETURNING id",
            &[],
        )
        .await
        .unwrap()
        .get(0);

    let record_id: i64 = conn
        .query_one(
            "INSERT INTO reader_history_records (source_table, source_id, operation, reason, row_data) \
             VALUES ('threads', $1, 'delete', 'test', '{}'::jsonb) RETURNING id",
            &[&thread_id],
        )
        .await
        .unwrap()
        .get(0);

    conn.execute(
        "INSERT INTO reader_history_threads (history_record_id, reason, archived_at, id, user_id, title, \
             format, status, created_at, catalog_series_id, global_series_mapping_id, \
             queue_exclusion_group_id, next_unread_issue_id, total_issues, reading_progress) \
         VALUES ($1, 'test', now(), $2, $3, 'RH Threads', 'comic', 'active', now(), $4, $5, $6, $7, 1, 'in_progress')",
        &[
            &record_id,
            &thread_id,
            &user_id,
            &catalog_series_id,
            &mapping_id,
            &group_id,
            &issue_id,
        ],
    )
    .await
    .unwrap();

    conn.execute("DELETE FROM queue_exclusion_groups WHERE id = $1", &[&group_id])
        .await
        .unwrap();
    conn.execute("DELETE FROM global_comicvine_series_mappings WHERE id = $1", &[&mapping_id])
        .await
        .unwrap();
    conn.execute("DELETE FROM catalog_series WHERE id = $1", &[&catalog_series_id])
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
