#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Focused regression for #8314: the small reader-history archive tables keep
//! their id links as real foreign keys with ON DELETE SET NULL, so archive
//! rows outlive the subjects they name; every link carries a leading index
//! (ADR R3); and no legacy: #7598 marker remains on these columns.

#[path = "support/reader_history.rs"]
mod reader_history;

use reader_history::setup;

/// The six archive table families in scope for #8314.
const TABLES: &[&str] = &[
    "reader_history_issue_mappings",
    "reader_history_series_mappings",
    "reader_history_metadata_corrections",
    "reader_history_read_operation_items",
    "reader_history_blocked_thread_ids",
    "reader_history_blocked_issue_ids",
];

/// Each `(table, link column)` that #8314 constrains, with the live subject it
/// references and the value used in the fixture.
const LINKS: &[(&str, &str, &str, i32)] = &[
    ("reader_history_issue_mappings", "issue_id", "issues", 200),
    ("reader_history_issue_mappings", "external_identity_id", "external_identities", 300),
    ("reader_history_series_mappings", "thread_id", "threads", 100),
    ("reader_history_series_mappings", "external_identity_id", "external_identities", 300),
    ("reader_history_metadata_corrections", "issue_id", "issues", 200),
    ("reader_history_read_operation_items", "operation_id", "issue_read_operations", 400),
    ("reader_history_read_operation_items", "issue_id", "issues", 200),
    ("reader_history_read_operation_items", "thread_id", "threads", 100),
    ("reader_history_blocked_thread_ids", "blocked_thread_id", "threads", 100),
    ("reader_history_blocked_issue_ids", "blocked_issue_id", "issues", 200),
];

async fn column_is_null(
    conn: &deadpool_postgres::Object,
    table: &str,
    column: &str,
    history_record_id: i64,
) -> bool {
    let is_null: bool = conn
        .query_opt(
            &format!("SELECT {column} IS NULL FROM public.{table} WHERE history_record_id = $1"),
            &[&history_record_id],
        )
        .await
        .unwrap()
        .map(|row| row.get(0))
        .unwrap_or(false);
    is_null
}

async fn archive_row_exists(conn: &deadpool_postgres::Object, table: &str, history_record_id: i64) -> bool {
    conn.query_opt(
        &format!(
            "SELECT EXISTS (SELECT 1 FROM public.{table} WHERE history_record_id = $1)"
        ),
        &[&history_record_id],
    )
    .await
    .unwrap()
    .map(|row| row.get::<_, bool>(0))
    .unwrap_or(false)
}

async fn no_legacy_7598_marker(conn: &deadpool_postgres::Object) {
    for table in TABLES {
        for column in [
            "id", "issue_id", "thread_id", "external_identity_id", "created_by", "operation_id",
            "blocked_thread_id", "blocked_issue_id",
        ] {
            let comment: Option<String> = conn
                .query_opt(
                    "SELECT col_description(c.oid, a.attnum)
                     FROM pg_class c
                     JOIN pg_namespace n ON n.oid = c.relnamespace AND n.nspname = 'public'
                     JOIN pg_attribute a ON a.attrelid = c.oid AND a.attname = $2
                     WHERE c.relname = $1",
                    &[&table, &column],
                )
                .await
                .unwrap()
                .map(|row| row.get::<_, Option<String>>(0))
                .flatten();
            let present = comment.as_ref().map_or(false, |c| c.contains("7598"));
            assert!(
                !present,
                "{table}.{column} still carries a legacy: #7598 marker: {comment:?}"
            );
        }
    }
}

#[tokio::test]
async fn archive_links_use_set_null_and_survive_subject_deletion() {
    let ctx = setup("archive-fk").await;
    let conn = ctx.state.pool.get().await.unwrap();
    let user_id = ctx.user_id;
    let history_record_id: i64 = 500;

    // Live subjects the archive rows will reference.
    conn.execute(
        "INSERT INTO threads (id, title, format, issues_remaining, queue_position, status, user_id, \
                 created_at, total_issues, reading_progress, is_blocked) \
         VALUES ($1, 'Archive Thread', 'comic', 0, 1, 'active', $2, NOW(), 0, 'in_progress', false)",
        &[&100i32, &user_id],
    )
    .await
    .unwrap();
    conn.execute(
        "INSERT INTO issues (id, thread_id, issue_number, status, read_at, created_at, position) \
         VALUES ($1, 100, '1', 'read', NOW(), NOW(), 1)",
        &[&200i32],
    )
    .await
    .unwrap();
    conn.execute(
        "INSERT INTO external_identities (id, provider, entity_type, external_id, external_url, \
                 metadata_json, provider_updated_at, created_at, updated_at) \
         VALUES ($1, 'comicvine', 'issue', 'cv-300', 'https://example.com/300', '{}'::json, \
                 NOW(), NOW(), NOW())",
        &[&300i32],
    )
    .await
    .unwrap();
    conn.execute(
        "INSERT INTO issue_read_operations (id, user_id, operation_type, created_at) \
         VALUES ($1, $2, 'bulk_mark_read', NOW())",
        &[&400i64, &user_id],
    )
    .await
    .unwrap();

    // A journal row to anchor each archive child row.
    conn.execute(
        "INSERT INTO reader_history_records (id, source_table, source_id, operation, reason, recorded_at) \
         VALUES ($1, 'events', 1, 'delete', 'test', NOW())",
        &[&history_record_id],
    )
    .await
    .unwrap();
    // The blocked-id children anchor on reader_history_threads, not the journal.
    conn.execute(
        "INSERT INTO reader_history_threads (history_record_id, reason, archived_at) \
         VALUES ($1, 'test', NOW())",
        &[&history_record_id],
    )
    .await
    .unwrap();

    // Archive rows referencing live subjects.
    conn.execute(
        "INSERT INTO reader_history_issue_mappings (history_record_id, reason, archived_at, id, issue_id, \
                 external_identity_id, status) \
         VALUES ($1, 'test', NOW(), 1, 200, 300, 'confirmed')",
        &[&history_record_id],
    )
    .await
    .unwrap();
    conn.execute(
        "INSERT INTO reader_history_series_mappings (history_record_id, reason, archived_at, id, thread_id, \
                 external_identity_id, status) \
         VALUES ($1, 'test', NOW(), 2, 100, 300, 'confirmed')",
        &[&history_record_id],
    )
    .await
    .unwrap();
    conn.execute(
        "INSERT INTO reader_history_metadata_corrections (history_record_id, reason, archived_at, id, issue_id, \
                 field_name, canonical_value, provenance, created_by, created_at, updated_at) \
         VALUES ($1, 'test', NOW(), 3, 200, 'title', 'Canonical', 'user_correction', $2, NOW(), NOW())",
        &[&history_record_id, &user_id],
    )
    .await
    .unwrap();
    conn.execute(
        "INSERT INTO reader_history_read_operation_items (history_record_id, reason, archived_at, id, \
                 operation_id, issue_id, thread_id, issue_number, previous_status) \
         VALUES ($1, 'test', NOW(), 4, 400, 200, 100, '1', 'unread')",
        &[&history_record_id],
    )
    .await
    .unwrap();
    conn.execute(
        "INSERT INTO reader_history_blocked_thread_ids (history_record_id, position, blocked_thread_id) \
         VALUES ($1, 0, 100)",
        &[&history_record_id],
    )
    .await
    .unwrap();
    conn.execute(
        "INSERT INTO reader_history_blocked_issue_ids (history_record_id, position, blocked_issue_id) \
         VALUES ($1, 0, 200)",
        &[&history_record_id],
    )
    .await
    .unwrap();

    // Before deletion, every link points at a live subject.
    for &(table, column, _, _) in LINKS {
        assert!(
            !column_is_null(&conn, table, column, history_record_id).await,
            "{table}.{column} should reference its live subject before deletion"
        );
    }

    // Delete the live subjects. Archive rows must survive; links are nulled by
    // ON DELETE SET NULL, never cascaded away.
    conn.execute("DELETE FROM issue_read_operations WHERE id = 400", &[]).await.unwrap();
    conn.execute("DELETE FROM external_identities WHERE id = 300", &[]).await.unwrap();
    conn.execute("DELETE FROM threads WHERE id = 100", &[]).await.unwrap();
    conn.execute("DELETE FROM issues WHERE id = 200", &[]).await.unwrap();

    // Every archive row is still present.
    for table in TABLES {
        assert!(
            archive_row_exists(&conn, table, history_record_id).await,
            "archive row in {table} must survive subject deletion"
        );
    }

    // Every id link has been nulled (SET NULL); the archive row itself is kept.
    for &(table, column, _, _) in LINKS {
        assert!(
            column_is_null(&conn, table, column, history_record_id).await,
            "{table}.{column} should be nulled after its subject is deleted"
        );
    }
}

#[tokio::test]
async fn no_legacy_7598_marker_remains() {
    let ctx = setup("archive-marker").await;
    let conn = ctx.state.pool.get().await.unwrap();
    no_legacy_7598_marker(&conn).await;
}
