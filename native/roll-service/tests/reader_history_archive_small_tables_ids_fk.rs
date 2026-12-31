#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #8314: remaining small reader-history archive table id columns.
//!
//! Focused DB tests: live-subject deletion preserves archive rows and nulls
//! only the link, every new FK has ON DELETE SET NULL plus a leading index,
//! no `legacy: #7598` marker remains, and the typed archive writer nulls
//! dangling snapshot ids instead of skipping the row.

use comicpile_roll_service::db;
use comicpile_roll_service::test_support;

const SMALL_ARCHIVE_ID_COLUMNS: &[(&str, &str)] = &[
    ("reader_history_issue_mappings", "id"),
    ("reader_history_issue_mappings", "issue_id"),
    ("reader_history_issue_mappings", "external_identity_id"),
    ("reader_history_series_mappings", "id"),
    ("reader_history_series_mappings", "thread_id"),
    ("reader_history_series_mappings", "external_identity_id"),
    ("reader_history_metadata_corrections", "id"),
    ("reader_history_metadata_corrections", "issue_id"),
    ("reader_history_metadata_corrections", "created_by"),
    ("reader_history_read_operation_items", "id"),
    ("reader_history_read_operation_items", "operation_id"),
    ("reader_history_read_operation_items", "issue_id"),
    ("reader_history_read_operation_items", "thread_id"),
    ("reader_history_blocked_thread_ids", "blocked_thread_id"),
    ("reader_history_blocked_issue_ids", "blocked_issue_id"),
];

async fn setup() -> (
    std::sync::Arc<comicpile_roll_service::AppState>,
    tokio::sync::MutexGuard<'static, ()>,
) {
    let state = test_support::test_state(1)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let guard = test_support::reset_for_test(&state).await;
    (state, guard)
}

async fn insert_user(conn: &tokio_postgres::Client, name: &str) -> i32 {
    conn.query_one(
        "INSERT INTO users (username, email, password_hash) \
         VALUES ($1, $2, 'hash') RETURNING id",
        &[&name, &format!("{name}@example.com")],
    )
    .await
    .unwrap()
    .get(0)
}

async fn insert_thread(conn: &tokio_postgres::Client, user_id: i32, title: &str) -> i32 {
    conn.query_one(
        "INSERT INTO threads (title, format, issues_remaining, queue_position, status, \
             user_id, created_at, total_issues, reading_progress, is_blocked) \
         VALUES ($1, 'comic', 1, 1, 'active', $2, now(), 1, 'in_progress', false) \
         RETURNING id",
        &[&title, &user_id],
    )
    .await
    .unwrap()
    .get(0)
}

async fn insert_issue(conn: &tokio_postgres::Client, thread_id: i32) -> i32 {
    conn.query_one(
        "INSERT INTO issues (thread_id, issue_number, status, created_at, position) \
         VALUES ($1, '1', 'unread', now(), 1) RETURNING id",
        &[&thread_id],
    )
    .await
    .unwrap()
    .get(0)
}

async fn insert_history_record(conn: &tokio_postgres::Client) -> i64 {
    conn.query_one(
        "INSERT INTO reader_history_records (operation, reason) \
         VALUES ('delete', 'test') RETURNING id",
        &[],
    )
    .await
    .unwrap()
    .get(0)
}

async fn archive_row_count(
    conn: &tokio_postgres::Client,
    table: &str,
    history_record_id: i64,
) -> i64 {
    let sql = format!("SELECT count(*) FROM public.{table} WHERE history_record_id = $1");
    conn.query_one(&sql, &[&history_record_id])
        .await
        .unwrap()
        .get(0)
}

/// Assert the archive row survives and every given link column was nulled.
async fn assert_preserved_with_null_links(
    conn: &tokio_postgres::Client,
    table: &str,
    history_record_id: i64,
    columns: &[&str],
) {
    assert_eq!(
        archive_row_count(conn, table, history_record_id).await,
        1,
        "{table} archive row must survive referenced deletions"
    );
    let selected = columns
        .iter()
        .map(|column| format!("{column}::bigint"))
        .collect::<Vec<_>>()
        .join(", ");
    let sql = format!("SELECT ARRAY[{selected}] FROM public.{table} WHERE history_record_id = $1");
    let links: Vec<Option<i64>> = conn
        .query_one(&sql, &[&history_record_id])
        .await
        .unwrap()
        .get(0);
    assert!(
        links.iter().all(Option::is_none),
        "{table} kept a live link: {links:?}"
    );
}

#[tokio::test]
async fn mapping_archives_survive_referenced_deletions() {
    let (state, _guard) = setup().await;
    let conn = db::checkout(&state).await.expect("connection");

    let user_id = insert_user(&conn, "rh-map").await;
    let thread_id = insert_thread(&conn, user_id, "RH Map").await;
    let issue_id = insert_issue(&conn, thread_id).await;
    let ext_issue_id: i32 = conn
        .query_one(
            "INSERT INTO external_identities (provider, entity_type, external_id, metadata_json, created_at, updated_at) \
             VALUES ('comicvine', 'issue', 'rh-map-issue', '{}'::json, now(), now()) RETURNING id",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    let ext_series_id: i32 = conn
        .query_one(
            "INSERT INTO external_identities (provider, entity_type, external_id, metadata_json, created_at, updated_at) \
             VALUES ('comicvine', 'series', 'rh-map-series', '{}'::json, now(), now()) RETURNING id",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    let issue_mapping_id: i32 = conn
        .query_one(
            "INSERT INTO issue_external_identity_mappings \
             (issue_id, external_identity_id, status, created_at, updated_at, evidence_json) \
             VALUES ($1, $2, 'confirmed', now(), now(), '{}'::json) RETURNING id",
            &[&issue_id, &ext_issue_id],
        )
        .await
        .unwrap()
        .get(0);
    let series_mapping_id: i32 = conn
        .query_one(
            "INSERT INTO thread_external_series_mappings \
             (thread_id, external_identity_id, status, created_at, updated_at) \
             VALUES ($1, $2, 'confirmed', now(), now()) RETURNING id",
            &[&thread_id, &ext_series_id],
        )
        .await
        .unwrap()
        .get(0);

    let issue_record = insert_history_record(&conn).await;
    let series_record = insert_history_record(&conn).await;
    conn.execute(
        "INSERT INTO reader_history_issue_mappings \
         (history_record_id, reason, archived_at, id, issue_id, external_identity_id) \
         VALUES ($1, 'test', now(), $2, $3, $4)",
        &[&issue_record, &issue_mapping_id, &issue_id, &ext_issue_id],
    )
    .await
    .unwrap();
    conn.execute(
        "INSERT INTO reader_history_series_mappings \
         (history_record_id, reason, archived_at, id, thread_id, external_identity_id) \
         VALUES ($1, 'test', now(), $2, $3, $4)",
        &[&series_record, &series_mapping_id, &thread_id, &ext_series_id],
    )
    .await
    .unwrap();

    conn.execute(
        "DELETE FROM issue_external_identity_mappings WHERE id = $1",
        &[&issue_mapping_id],
    )
    .await
    .unwrap();
    conn.execute(
        "DELETE FROM thread_external_series_mappings WHERE id = $1",
        &[&series_mapping_id],
    )
    .await
    .unwrap();
    conn.execute(
        "DELETE FROM external_identities WHERE id = ANY($1)",
        &[&vec![ext_issue_id, ext_series_id]],
    )
    .await
    .unwrap();
    conn.execute("DELETE FROM issues WHERE id = $1", &[&issue_id])
        .await
        .unwrap();
    conn.execute("DELETE FROM threads WHERE id = $1", &[&thread_id])
        .await
        .unwrap();

    assert_preserved_with_null_links(
        &conn,
        "reader_history_issue_mappings",
        issue_record,
        &["id", "issue_id", "external_identity_id"],
    )
    .await;
    assert_preserved_with_null_links(
        &conn,
        "reader_history_series_mappings",
        series_record,
        &["id", "thread_id", "external_identity_id"],
    )
    .await;
}

#[tokio::test]
async fn corrections_and_read_item_archives_survive_referenced_deletions() {
    let (state, _guard) = setup().await;
    let conn = db::checkout(&state).await.expect("connection");

    let user_id = insert_user(&conn, "rh-corr").await;
    let thread_id = insert_thread(&conn, user_id, "RH Corrections").await;
    let issue_id = insert_issue(&conn, thread_id).await;
    let correction_id: i32 = conn
        .query_one(
            "INSERT INTO issue_metadata_corrections \
             (issue_id, field_name, canonical_value, created_by, created_at, updated_at) \
             VALUES ($1, 'name', 'Canonical', $2, now(), now()) RETURNING id",
            &[&issue_id, &user_id],
        )
        .await
        .unwrap()
        .get(0);
    let operation_id: i64 = conn
        .query_one(
            "INSERT INTO issue_read_operations (user_id, operation_type) \
             VALUES ($1, 'bulk_mark_read') RETURNING id",
            &[&user_id],
        )
        .await
        .unwrap()
        .get(0);
    let read_item_id: i64 = conn
        .query_one(
            "INSERT INTO issue_read_operation_items \
             (operation_id, issue_id, thread_id, issue_number, previous_status) \
             VALUES ($1, $2, $3, '1', 'unread') RETURNING id",
            &[&operation_id, &issue_id, &thread_id],
        )
        .await
        .unwrap()
        .get(0);

    let correction_record = insert_history_record(&conn).await;
    let read_item_record = insert_history_record(&conn).await;
    conn.execute(
        "INSERT INTO reader_history_metadata_corrections \
         (history_record_id, reason, archived_at, id, issue_id, created_by) \
         VALUES ($1, 'test', now(), $2, $3, $4)",
        &[&correction_record, &correction_id, &issue_id, &user_id],
    )
    .await
    .unwrap();
    conn.execute(
        "INSERT INTO reader_history_read_operation_items \
         (history_record_id, reason, archived_at, id, operation_id, issue_id, thread_id) \
         VALUES ($1, 'test', now(), $2, $3, $4, $5)",
        &[
            &read_item_record,
            &read_item_id,
            &operation_id,
            &issue_id,
            &thread_id,
        ],
    )
    .await
    .unwrap();

    conn.execute(
        "DELETE FROM issue_metadata_corrections WHERE id = $1",
        &[&correction_id],
    )
    .await
    .unwrap();
    conn.execute(
        "DELETE FROM issue_read_operation_items WHERE id = $1",
        &[&read_item_id],
    )
    .await
    .unwrap();
    conn.execute(
        "DELETE FROM issue_read_operations WHERE id = $1",
        &[&operation_id],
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

    assert_preserved_with_null_links(
        &conn,
        "reader_history_metadata_corrections",
        correction_record,
        &["id", "issue_id", "created_by"],
    )
    .await;
    assert_preserved_with_null_links(
        &conn,
        "reader_history_read_operation_items",
        read_item_record,
        &["id", "operation_id", "issue_id", "thread_id"],
    )
    .await;
}

#[tokio::test]
async fn blocked_id_archives_survive_referenced_deletions() {
    let (state, _guard) = setup().await;
    let conn = db::checkout(&state).await.expect("connection");

    let user_id = insert_user(&conn, "rh-blocked").await;
    let thread_id = insert_thread(&conn, user_id, "RH Blocked Parent").await;
    let other_thread_id = insert_thread(&conn, user_id, "RH Blocked Other").await;
    let issue_id = insert_issue(&conn, thread_id).await;
    let other_issue_id = insert_issue(&conn, thread_id).await;

    let record_id = insert_history_record(&conn).await;
    conn.execute(
        "INSERT INTO reader_history_threads (history_record_id, reason, archived_at, id, user_id) \
         VALUES ($1, 'test', now(), $2, $3)",
        &[&record_id, &thread_id, &user_id],
    )
    .await
    .unwrap();
    conn.execute(
        "INSERT INTO reader_history_blocked_thread_ids (history_record_id, \"position\", blocked_thread_id) \
         VALUES ($1, 0, $2)",
        &[&record_id, &other_thread_id],
    )
    .await
    .unwrap();
    conn.execute(
        "INSERT INTO reader_history_blocked_issue_ids (history_record_id, \"position\", blocked_issue_id) \
         VALUES ($1, 0, $2)",
        &[&record_id, &other_issue_id],
    )
    .await
    .unwrap();

    conn.execute("DELETE FROM threads WHERE id = $1", &[&other_thread_id])
        .await
        .unwrap();
    conn.execute("DELETE FROM issues WHERE id = $1", &[&other_issue_id])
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

    assert_preserved_with_null_links(
        &conn,
        "reader_history_blocked_thread_ids",
        record_id,
        &["blocked_thread_id"],
    )
    .await;
    assert_preserved_with_null_links(
        &conn,
        "reader_history_blocked_issue_ids",
        record_id,
        &["blocked_issue_id"],
    )
    .await;
}

#[tokio::test]
async fn small_archive_fks_are_set_null_indexed_and_unmarked() {
    let (state, _guard) = setup().await;
    let conn = db::checkout(&state).await.expect("connection");
    let fks = conn
        .query(
            "SELECT c.relname, a.attname, k.conname, k.confdeltype, \
                    EXISTS ( \
                        SELECT 1 FROM pg_index i \
                        WHERE i.indrelid = k.conrelid AND i.indisvalid AND i.indisready \
                          AND i.indnkeyatts >= array_length(k.conkey, 1) \
                          AND (i.indkey::int2[])[0:array_length(k.conkey, 1) - 1] = k.conkey \
                    ) \
             FROM pg_constraint k \
             JOIN pg_class c ON c.oid = k.conrelid \
             JOIN pg_namespace n ON n.oid = c.relnamespace \
             JOIN pg_attribute a ON a.attrelid = c.oid AND a.attnum = ANY(k.conkey) \
             WHERE k.contype = 'f' AND n.nspname = 'public' \
               AND c.relname LIKE 'reader_history_%'",
            &[],
        )
        .await
        .unwrap();
    for (table, column) in SMALL_ARCHIVE_ID_COLUMNS {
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
        let fk = fks
            .iter()
            .find(|r| r.get::<_, String>(0) == *table && r.get::<_, String>(1) == *column)
            .unwrap_or_else(|| panic!("missing FK on {table}.{column}"));
        assert_eq!(
            fk.get::<_, char>(3),
            'n',
            "FK {} must use ON DELETE SET NULL",
            fk.get::<_, String>(2)
        );
        assert!(
            fk.get(4),
            "FK {} must have a leading index",
            fk.get::<_, String>(2)
        );
    }
}

#[tokio::test]
async fn archive_writer_nulls_dangling_links_for_small_tables() {
    let (state, _guard) = setup().await;
    let conn = db::checkout(&state).await.expect("connection");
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

    let cases = [
        (
            "issue_external_identity_mappings",
            "reader_history_issue_mappings",
            serde_json::json!({"id": 999_001, "issue_id": 999_002, "external_identity_id": 999_003}),
            ["id", "issue_id", "external_identity_id"].as_slice(),
        ),
        (
            "thread_external_series_mappings",
            "reader_history_series_mappings",
            serde_json::json!({"id": 999_004, "thread_id": 999_005, "external_identity_id": 999_006}),
            ["id", "thread_id", "external_identity_id"].as_slice(),
        ),
        (
            "issue_metadata_corrections",
            "reader_history_metadata_corrections",
            serde_json::json!({"id": 999_007, "issue_id": 999_008, "created_by": 999_009}),
            ["id", "issue_id", "created_by"].as_slice(),
        ),
        (
            "issue_read_operation_items",
            "reader_history_read_operation_items",
            serde_json::json!({"id": 999_010, "operation_id": 999_011, "issue_id": 999_012, "thread_id": 999_013}),
            ["id", "operation_id", "issue_id", "thread_id"].as_slice(),
        ),
        (
            "threads",
            "reader_history_blocked_thread_ids",
            serde_json::json!({"id": 999_014, "blocked_by_thread_ids": [999_015], "blocked_by_issue_ids": [999_016]}),
            ["blocked_thread_id"].as_slice(),
        ),
    ];
    for (source, table, row, columns) in cases {
        let record_id: i64 = client
            .query_one(
                "INSERT INTO reader_history_records (operation, reason) \
                 VALUES ('delete', 'writer-guard') RETURNING id",
                &[],
            )
            .await
            .unwrap()
            .get(0);
        client
            .execute(
                "SELECT public.reader_history_archive_typed($1, $2, 'test', now(), $3)",
                &[&record_id, &source, &row],
            )
            .await
            .unwrap();
        assert_preserved_with_null_links(&client, table, record_id, columns).await;
    }
    let blocked_issue: Option<i32> = client
        .query_one(
            "SELECT blocked_issue_id FROM reader_history_blocked_issue_ids \
             ORDER BY history_record_id DESC LIMIT 1",
            &[],
        )
        .await
        .expect("writer archived dangling blocked issue ids")
        .get(0);
    assert_eq!(blocked_issue, None);
}
