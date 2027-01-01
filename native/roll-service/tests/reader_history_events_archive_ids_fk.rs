#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #8312: reader_history_events_archive id columns carry real history-preserving
//! foreign keys, plus the retired `sessions` link.
//!
//! Focused DB tests: all 16 live-reference columns have `ON DELETE SET NULL`
//! foreign keys with leading indexes, no `legacy: #7598` marker remains, the
//! retired `session_id` is nulled/marked `retired-id`, archive rows survive
//! deletion of every referenced live subject, and the typed archive writer
//! drops dangling links instead of skipping the row.

use comicpile_roll_service::db;
use comicpile_roll_service::test_support;
use tokio_postgres::types::{FromSqlOwned, ToSql};

/// `(column, target table)` for the 16 live-reference columns.
const EVENT_ARCHIVE_FKS: &[(&str, &str)] = &[
    ("id", "events"),
    ("selected_thread_id", "threads"),
    ("thread_id", "threads"),
    ("issue_id", "issues"),
    ("source_roll_event_id", "events"),
    ("user_id", "users"),
    ("linked_roll_event_id", "events"),
    ("rating_dice_event_id", "events"),
    ("undone_by_snapshot_id", "snapshots"),
    ("snoozed_thread_id", "threads"),
    ("dice_command_thread_id", "threads"),
    ("dice_command_issue_id", "issues"),
    ("undo_snapshot_id", "snapshots"),
    ("repair_prerequisite_id", "dependencies"),
    ("repair_list_id", "custom_cbl_lists"),
    ("repair_issue_id", "issues"),
];

/// Every classified link column in query order, including retired `session_id`.
const EVENT_ARCHIVE_LINKS: &[&str] = &[
    "id",
    "selected_thread_id",
    "thread_id",
    "issue_id",
    "source_roll_event_id",
    "user_id",
    "linked_roll_event_id",
    "rating_dice_event_id",
    "undone_by_snapshot_id",
    "session_id",
    "snoozed_thread_id",
    "dice_command_thread_id",
    "dice_command_issue_id",
    "undo_snapshot_id",
    "repair_prerequisite_id",
    "repair_list_id",
    "repair_issue_id",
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

async fn exec(conn: &tokio_postgres::Client, sql: &str, params: &[&(dyn ToSql + Sync)]) {
    conn.execute(sql, params).await.unwrap();
}

async fn one<T: FromSqlOwned>(
    conn: &tokio_postgres::Client,
    sql: &str,
    params: &[&(dyn ToSql + Sync)],
) -> T {
    conn.query_one(sql, params).await.unwrap().get(0)
}

async fn insert_user(conn: &tokio_postgres::Client, name: &str) -> i32 {
    let email = format!("{name}@example.com");
    one(
        conn,
        "INSERT INTO users (username, email, password_hash) \
         VALUES ($1, $2, 'hash') RETURNING id",
        &[&name, &email],
    )
    .await
}

async fn insert_thread(conn: &tokio_postgres::Client, user_id: i32, title: &str) -> i32 {
    one(
        conn,
        "INSERT INTO threads (title, format, issues_remaining, queue_position, status, \
             user_id, created_at, total_issues, reading_progress, is_blocked) \
         VALUES ($1, 'comic', 4, 1, 'active', $2, now(), 4, 'in_progress', false) \
         RETURNING id",
        &[&title, &user_id],
    )
    .await
}

async fn insert_issue(conn: &tokio_postgres::Client, thread_id: i32, position: i32) -> i32 {
    let number = position.to_string();
    one(
        conn,
        "INSERT INTO issues (thread_id, issue_number, status, created_at, position) \
         VALUES ($1, $2, 'unread', now(), $3) RETURNING id",
        &[&thread_id, &number, &position],
    )
    .await
}

async fn insert_event(conn: &tokio_postgres::Client, user_id: i32, thread_id: i32) -> i32 {
    one(
        conn,
        "INSERT INTO events (type, timestamp, user_id, thread_id) \
         VALUES ('roll', now(), $1, $2) RETURNING id",
        &[&user_id, &thread_id],
    )
    .await
}

async fn insert_history_record(conn: &tokio_postgres::Client) -> i64 {
    one(
        conn,
        "INSERT INTO reader_history_records (operation, reason) \
         VALUES ('delete', 'test') RETURNING id",
        &[],
    )
    .await
}

/// Return the archive row count and values for [`EVENT_ARCHIVE_LINKS`].
async fn archive_links(
    conn: &tokio_postgres::Client,
    history_record_id: i64,
) -> (i64, Vec<Option<i64>>) {
    let count: i64 = one(
        conn,
        "SELECT count(*) FROM public.reader_history_events_archive WHERE history_record_id = $1",
        &[&history_record_id],
    )
    .await;
    let columns = EVENT_ARCHIVE_LINKS
        .iter()
        .map(|column| format!("{column}::bigint"))
        .collect::<Vec<_>>()
        .join(", ");
    let sql = format!(
        "SELECT ARRAY[{columns}] FROM public.reader_history_events_archive \
         WHERE history_record_id = $1"
    );
    let links: Vec<Option<i64>> = one(conn, &sql, &[&history_record_id]).await;
    (count, links)
}

fn link(links: &[Option<i64>], column: &str) -> Option<i64> {
    let index = EVENT_ARCHIVE_LINKS
        .iter()
        .position(|candidate| *candidate == column)
        .unwrap_or_else(|| panic!("unknown archive link column {column}"));
    links[index]
}

#[tokio::test]
async fn event_archive_columns_are_set_null_fks_indexed_and_unmarked() {
    let (state, _guard) = setup().await;
    let conn = db::checkout(&state).await.expect("connection");

    let legacy_count: i64 = one(
        &conn,
        "SELECT count(*) FROM pg_attribute a \
         WHERE a.attrelid = 'public.reader_history_events_archive'::regclass \
           AND a.attnum > 0 AND NOT a.attisdropped \
           AND COALESCE(col_description(a.attrelid, a.attnum), '') LIKE '%legacy: #7598%'",
        &[],
    )
    .await;
    assert_eq!(legacy_count, 0, "legacy: #7598 remains on reader_history_events_archive");

    let session_comment: String = one(
        &conn,
        "SELECT COALESCE(col_description(c.oid, a.attnum), '') \
         FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace \
         JOIN pg_attribute a ON a.attrelid = c.oid \
         WHERE n.nspname = 'public' AND c.relname = 'reader_history_events_archive' \
           AND a.attname = 'session_id'",
        &[],
    )
    .await;
    assert_eq!(session_comment, "retired-id", "session_id must carry the retired marker");

    let session_check: i64 = one(
        &conn,
        "SELECT count(*) FROM pg_constraint \
         WHERE conrelid = 'public.reader_history_events_archive'::regclass \
           AND contype = 'c' AND pg_get_constraintdef(oid) LIKE '%session_id IS NULL%'",
        &[],
    )
    .await;
    assert_eq!(session_check, 1, "session_id must stay null once retired");

    let fks = conn
        .query(
            "SELECT a.attname, k.conname, r.relname, k.confdeltype::text, \
                    EXISTS ( \
                        SELECT 1 FROM pg_index i \
                        WHERE i.indrelid = k.conrelid AND i.indisvalid AND i.indisready \
                          AND i.indnkeyatts >= array_length(k.conkey, 1) \
                          AND (i.indkey::int2[])[0:array_length(k.conkey, 1) - 1] = k.conkey \
                    ) \
             FROM pg_constraint k \
             JOIN pg_class c ON c.oid = k.conrelid \
             JOIN pg_class r ON r.oid = k.confrelid \
             JOIN pg_namespace n ON n.oid = c.relnamespace \
             JOIN pg_attribute a ON a.attrelid = c.oid AND a.attnum = ANY(k.conkey) \
             WHERE k.contype = 'f' AND n.nspname = 'public' \
               AND c.relname = 'reader_history_events_archive'",
            &[],
        )
        .await
        .unwrap();

    for (column, target_table) in EVENT_ARCHIVE_FKS {
        let expected_name = format!("reader_history_events_archive_{column}_fkey");
        let row = fks
            .iter()
            .find(|row| row.get::<_, String>(0) == *column)
            .unwrap_or_else(|| panic!("missing FK on reader_history_events_archive.{column}"));
        assert_eq!(row.get::<_, String>(1), expected_name);
        assert_eq!(row.get::<_, String>(2), *target_table);
        assert_eq!(
            row.get::<_, String>(3),
            "n",
            "FK {expected_name} must use ON DELETE SET NULL"
        );
        assert!(row.get::<_, bool>(4), "FK {expected_name} must have a leading index");
    }
    assert!(
        fks.iter().all(|row| row.get::<_, String>(0) != "session_id"),
        "retired session_id must not have a foreign key"
    );
}

#[tokio::test]
async fn event_archive_row_survives_referenced_subject_deletions() {
    let (state, _guard) = setup().await;
    let conn = db::checkout(&state).await.expect("connection");

    let user_id = insert_user(&conn, "rh-events").await;
    let thread_id = insert_thread(&conn, user_id, "RH Events").await;
    let issue_id = insert_issue(&conn, thread_id, 1).await;
    let dice_issue_id = insert_issue(&conn, thread_id, 2).await;
    let repair_issue_id = insert_issue(&conn, thread_id, 3).await;
    let dependency_target_id = insert_issue(&conn, thread_id, 4).await;
    let event_id = insert_event(&conn, user_id, thread_id).await;
    let source_event_id = insert_event(&conn, user_id, thread_id).await;
    let linked_event_id = insert_event(&conn, user_id, thread_id).await;
    let rating_event_id = insert_event(&conn, user_id, thread_id).await;
    let snapshot_id: i32 = one(
        &conn,
        "INSERT INTO snapshots (event_id, created_at, snapshot_kind, user_id) \
         VALUES ($1, now(), 'delta', $2) RETURNING id",
        &[&event_id, &user_id],
    )
    .await;
    let dependency_id: i32 = one(
        &conn,
        "INSERT INTO dependencies (created_at, source_issue_id, target_issue_id) \
         VALUES (now(), $1, $2) RETURNING id",
        &[&issue_id, &dependency_target_id],
    )
    .await;
    let list_id: i32 = one(
        &conn,
        "INSERT INTO custom_cbl_lists (user_id, name, created_at, updated_at) \
         VALUES ($1, 'RH Events List', now(), now()) RETURNING id",
        &[&user_id],
    )
    .await;

    let record_id = insert_history_record(&conn).await;
    exec(
        &conn,
        "INSERT INTO reader_history_events_archive ( \
             history_record_id, reason, archived_at, id, selected_thread_id, thread_id, \
             issue_id, source_roll_event_id, user_id, linked_roll_event_id, \
             rating_dice_event_id, undone_by_snapshot_id, snoozed_thread_id, \
             dice_command_thread_id, dice_command_issue_id, undo_snapshot_id, \
             repair_prerequisite_id, repair_list_id, repair_issue_id \
         ) VALUES ( \
             $1, 'test', now(), $2, $3, $3, $4, $5, $6, $7, $8, $9, $3, $3, $10, $9, \
             $11, $12, $13 \
         )",
        &[
            &record_id,
            &event_id,
            &thread_id,
            &issue_id,
            &source_event_id,
            &user_id,
            &linked_event_id,
            &rating_event_id,
            &snapshot_id,
            &dice_issue_id,
            &dependency_id,
            &list_id,
            &repair_issue_id,
        ],
    )
    .await;

    // Snapshot deletion nulls both snapshot links and nothing else.
    exec(&conn, "DELETE FROM snapshots WHERE id = $1", &[&snapshot_id]).await;
    let (count, links) = archive_links(&conn, record_id).await;
    assert_eq!(count, 1, "archive row must survive snapshot deletion");
    assert_eq!(link(&links, "undone_by_snapshot_id"), None);
    assert_eq!(link(&links, "undo_snapshot_id"), None);
    assert_eq!(link(&links, "id"), Some(i64::from(event_id)));

    // Dependency and Reading List deletion null their links.
    exec(&conn, "DELETE FROM dependencies WHERE id = $1", &[&dependency_id]).await;
    exec(&conn, "DELETE FROM custom_cbl_lists WHERE id = $1", &[&list_id]).await;
    let (count, links) = archive_links(&conn, record_id).await;
    assert_eq!(count, 1);
    assert_eq!(link(&links, "repair_prerequisite_id"), None);
    assert_eq!(link(&links, "repair_list_id"), None);

    // Issue deletion nulls the three issue links.
    exec(
        &conn,
        "DELETE FROM issues WHERE id = ANY($1)",
        &[&vec![issue_id, dice_issue_id, repair_issue_id, dependency_target_id]],
    )
    .await;
    let (count, links) = archive_links(&conn, record_id).await;
    assert_eq!(count, 1);
    for column in ["issue_id", "dice_command_issue_id", "repair_issue_id"] {
        assert_eq!(link(&links, column), None, "{column} link must be nulled");
    }

    // Event deletion nulls the event identity/reference links.
    exec(
        &conn,
        "DELETE FROM events WHERE id = ANY($1)",
        &[&vec![event_id, source_event_id, linked_event_id, rating_event_id]],
    )
    .await;
    let (count, links) = archive_links(&conn, record_id).await;
    assert_eq!(count, 1);
    for column in [
        "id",
        "source_roll_event_id",
        "linked_roll_event_id",
        "rating_dice_event_id",
    ] {
        assert_eq!(link(&links, column), None, "{column} link must be nulled");
    }

    // Thread deletion nulls the four thread links.
    exec(&conn, "DELETE FROM threads WHERE id = $1", &[&thread_id]).await;
    let (count, links) = archive_links(&conn, record_id).await;
    assert_eq!(count, 1);
    for column in [
        "selected_thread_id",
        "thread_id",
        "snoozed_thread_id",
        "dice_command_thread_id",
    ] {
        assert_eq!(link(&links, column), None, "{column} link must be nulled");
    }

    // User deletion nulls the user link; the archive row still survives.
    exec(&conn, "DELETE FROM users WHERE id = $1", &[&user_id]).await;
    let (count, links) = archive_links(&conn, record_id).await;
    assert_eq!(count, 1, "archive row must survive every referenced deletion");
    assert_eq!(link(&links, "user_id"), None);
    assert_eq!(link(&links, "session_id"), None);
}

#[tokio::test]
async fn event_archive_writer_nulls_dangling_links_and_retired_session() {
    let (state, _guard) = setup().await;
    let conn = db::checkout(&state).await.expect("connection");
    let db_name: String = one(&conn, "SELECT current_database()", &[]).await;
    drop(conn);
    let base_url = std::env::var("RUST_ROLL_TEST_DATABASE_URL")
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let base = base_url
        .rsplit_once('/')
        .map(|(prefix, _)| prefix.to_string())
        .unwrap_or(base_url);
    let (client, connection) = tokio_postgres::connect(
        &format!("{base}/{db_name}"),
        tokio_postgres::NoTls,
    )
    .await
    .expect("connect admin");
    tokio::spawn(async move {
        let _ = connection.await;
    });

    let record_id = insert_history_record(&client).await;
    let payload = serde_json::json!({
        "id": 999_001,
        "selected_thread_id": 999_002,
        "thread_id": 999_003,
        "issue_id": 999_004,
        "source_roll_event_id": 999_005,
        "user_id": 999_006,
        "linked_roll_event_id": 999_007,
        "rating_dice_event_id": 999_008,
        "undone_by_snapshot_id": 999_009,
        "session_id": 999_010,
        "snoozed_thread_id": 999_011,
        "dice_command_thread_id": 999_012,
        "dice_command_issue_id": 999_013,
        "undo_snapshot_id": 999_014,
        "repair_prerequisite_id": 999_015,
        "repair_list_id": 999_016,
        "repair_issue_id": 999_017
    });
    exec(
        &client,
        "SELECT public.reader_history_archive_typed($1, 'events', 'test', now(), $2)",
        &[&record_id, &payload],
    )
    .await;
    let (count, links) = archive_links(&client, record_id).await;
    assert_eq!(count, 1, "writer must keep the archive row for dangling links");
    assert!(
        links.iter().all(Option::is_none),
        "writer kept a dangling or retired link: {links:?}"
    );
}
