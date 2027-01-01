#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #8311: real foreign keys for the seven live `events` legacy #7598 id columns.
//!
//! Proves every column has an ON DELETE SET NULL FK to its real target plus a
//! leading index and no legacy marker, representative deletes preserve the
//! event row while nulling only the link, and the migration refuses orphaned
//! data before changing any row or schema object.

use comicpile_roll_service::db;
use comicpile_roll_service::test_support;
use tokio_postgres::types::{FromSqlOwned, ToSql};

const MIGRATION_SQL: &str = include_str!(
    "../../migrate/migrations/U1798772899__fk_events_legacy_id_columns.sql"
);

const EVENTS_ID_COLUMNS: &[(&str, &str, &str)] = &[
    ("snoozed_thread_id", "events_snoozed_thread_id_fkey", "threads"),
    ("dice_command_thread_id", "events_dice_command_thread_id_fkey", "threads"),
    ("dice_command_issue_id", "events_dice_command_issue_id_fkey", "issues"),
    ("undo_snapshot_id", "events_undo_snapshot_id_fkey", "snapshots"),
    ("repair_prerequisite_id", "events_repair_prerequisite_id_fkey", "dependencies"),
    ("repair_list_id", "events_repair_list_id_fkey", "custom_cbl_lists"),
    ("repair_issue_id", "events_repair_issue_id_fkey", "issues"),
];

macro_rules! params {
    ($($value:expr),* $(,)?) => {
        &[$( &$value as &(dyn ToSql + Sync) ),*]
    };
}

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
        params!(name, email),
    )
    .await
}

async fn insert_thread(conn: &tokio_postgres::Client, user_id: i32, title: &str) -> i32 {
    one(
        conn,
        "INSERT INTO threads (title, format, issues_remaining, queue_position, status, \
             user_id, created_at, total_issues, reading_progress, is_blocked) \
         VALUES ($1, 'comic', 1, 1, 'active', $2, now(), 1, 'in_progress', false) \
         RETURNING id",
        params!(title, user_id),
    )
    .await
}

async fn insert_issue(
    conn: &tokio_postgres::Client,
    thread_id: i32,
    number: &str,
    position: i32,
) -> i32 {
    one(
        conn,
        "INSERT INTO issues (thread_id, issue_number, status, created_at, position) \
         VALUES ($1, $2, 'unread', now(), $3) RETURNING id",
        params!(thread_id, number, position),
    )
    .await
}

async fn event_link(conn: &tokio_postgres::Client, event_id: i32, column: &str) -> Option<i32> {
    let sql = format!("SELECT {column} FROM public.events WHERE id = $1");
    conn.query_one(&sql, params!(event_id))
        .await
        .unwrap()
        .get(0)
}

#[tokio::test]
async fn events_legacy_id_fks_are_set_null_indexed_and_unmarked() {
    let (state, _guard) = setup().await;
    let conn = db::checkout(&state).await.expect("connection");

    for (column, expected_constraint, expected_target) in EVENTS_ID_COLUMNS {
        let fk = conn
            .query_one(
                "SELECT k.conname, confrel.relname, k.confdeltype::text, \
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
                 JOIN pg_class confrel ON confrel.oid = k.confrelid \
                 WHERE k.contype = 'f' AND n.nspname = 'public' \
                   AND c.relname = 'events' AND a.attname = $1",
                params!(*column),
            )
            .await
            .unwrap();
        assert_eq!(
            fk.get::<_, String>(0),
            *expected_constraint,
            "events.{column} FK constraint name"
        );
        assert_eq!(
            fk.get::<_, String>(1),
            *expected_target,
            "events.{column} must reference {expected_target}"
        );
        assert_eq!(
            fk.get::<_, String>(2),
            "n",
            "events.{column} FK must use ON DELETE SET NULL"
        );
        assert!(
            fk.get::<_, bool>(3),
            "events.{column} FK must have a leading index"
        );

        let comment: String = one(
            &conn,
            "SELECT COALESCE(col_description(c.oid, a.attnum), '') \
             FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace \
             JOIN pg_attribute a ON a.attrelid = c.oid \
             WHERE n.nspname = 'public' AND c.relname = 'events' AND a.attname = $1",
            params!(*column),
        )
        .await;
        assert!(
            !comment.contains("legacy: #7598"),
            "events.{column} still carries legacy: #7598"
        );
    }
}

#[tokio::test]
async fn deleting_each_referenced_subject_preserves_the_event_and_nulls_only_its_link() {
    let (state, _guard) = setup().await;
    let conn = db::checkout(&state).await.expect("connection");

    let user_id = insert_user(&conn, "events-fk-delete").await;
    let target_thread = insert_thread(&conn, user_id, "Target Thread").await;
    let anchor_thread = insert_thread(&conn, user_id, "Anchor Thread").await;
    let target_issue = insert_issue(&conn, anchor_thread, "1", 1).await;
    let other_issue = insert_issue(&conn, anchor_thread, "2", 2).await;
    let prereq_id: i32 = one(
        &conn,
        "INSERT INTO dependencies (created_at, source_issue_id, target_issue_id, note, origin) \
         VALUES (now(), $1, $2, 'events FK fixture', 'reader') RETURNING id",
        params!(target_issue, other_issue),
    )
    .await;
    let list_id: i32 = one(
        &conn,
        "INSERT INTO custom_cbl_lists (user_id, name, created_at, updated_at) \
         VALUES ($1, 'Events FK List', now(), now()) RETURNING id",
        params!(user_id),
    )
    .await;
    let event_id: i32 = one(
        &conn,
        "INSERT INTO events (type, timestamp, user_id, snoozed_thread_id, \
             dice_command_thread_id, dice_command_issue_id, repair_prerequisite_id, \
             repair_list_id, repair_issue_id) \
         VALUES ('reading_graph_repair', now(), $1, $2, $3, $4, $5, $6, $7) RETURNING id",
        params!(
            user_id,
            target_thread,
            target_thread,
            target_issue,
            prereq_id,
            list_id,
            target_issue
        ),
    )
    .await;
    let snapshot_id: i32 = one(
        &conn,
        "INSERT INTO snapshots (user_id, event_id, created_at, expires_at, snapshot_kind, schema_version) \
         VALUES ($1, $2, now(), now() + interval '90 days', 'delta', 2) RETURNING id",
        params!(user_id, event_id),
    )
    .await;
    exec(
        &conn,
        "UPDATE events SET undo_snapshot_id = $1 WHERE id = $2",
        params!(snapshot_id, event_id),
    )
    .await;

    // Every link is populated before any subject is deleted.
    for (column, _, _) in EVENTS_ID_COLUMNS {
        assert!(
            event_link(&conn, event_id, column).await.is_some(),
            "events.{column} must be populated before deletion"
        );
    }

    exec(&conn, "DELETE FROM dependencies WHERE id = $1", params!(prereq_id)).await;
    assert_eq!(event_link(&conn, event_id, "repair_prerequisite_id").await, None);

    exec(&conn, "DELETE FROM custom_cbl_lists WHERE id = $1", params!(list_id)).await;
    assert_eq!(event_link(&conn, event_id, "repair_list_id").await, None);

    exec(&conn, "DELETE FROM snapshots WHERE id = $1", params!(snapshot_id)).await;
    assert_eq!(event_link(&conn, event_id, "undo_snapshot_id").await, None);

    exec(&conn, "DELETE FROM issues WHERE id = $1", params!(target_issue)).await;
    assert_eq!(event_link(&conn, event_id, "dice_command_issue_id").await, None);
    assert_eq!(event_link(&conn, event_id, "repair_issue_id").await, None);

    exec(&conn, "DELETE FROM threads WHERE id = $1", params!(target_thread)).await;
    assert_eq!(event_link(&conn, event_id, "snoozed_thread_id").await, None);
    assert_eq!(event_link(&conn, event_id, "dice_command_thread_id").await, None);

    let kept: i64 = one(
        &conn,
        "SELECT count(*) FROM public.events WHERE id = $1 AND type = 'reading_graph_repair'",
        params!(event_id),
    )
    .await;
    assert_eq!(kept, 1, "the event row must survive every referenced delete");
}

#[tokio::test]
async fn migration_refuses_orphans_without_changing_rows_or_schema() {
    let (state, _guard) = setup().await;
    let pool_conn = db::checkout(&state).await.expect("connection");
    let db_name: String = one(&pool_conn, "SELECT current_database()", params!()).await;
    drop(pool_conn);

    let base_url = std::env::var("RUST_ROLL_TEST_DATABASE_URL")
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let base = base_url
        .rsplit_once('/')
        .map(|(prefix, _)| prefix.to_string())
        .unwrap_or(base_url);
    let (mut client, connection) =
        tokio_postgres::connect(&format!("{base}/{db_name}"), tokio_postgres::NoTls)
            .await
            .expect("connect admin");
    tokio::spawn(async move {
        let _ = connection.await;
    });

    let tx = client.transaction().await.expect("tx");
    tx.batch_execute(
        "ALTER TABLE public.events \
             DROP CONSTRAINT IF EXISTS events_snoozed_thread_id_fkey, \
             DROP CONSTRAINT IF EXISTS events_dice_command_thread_id_fkey, \
             DROP CONSTRAINT IF EXISTS events_dice_command_issue_id_fkey, \
             DROP CONSTRAINT IF EXISTS events_undo_snapshot_id_fkey, \
             DROP CONSTRAINT IF EXISTS events_repair_prerequisite_id_fkey, \
             DROP CONSTRAINT IF EXISTS events_repair_list_id_fkey, \
             DROP CONSTRAINT IF EXISTS events_repair_issue_id_fkey; \
         DROP INDEX IF EXISTS public.ix_events_snoozed_thread_id; \
         DROP INDEX IF EXISTS public.ix_events_dice_command_thread_id; \
         DROP INDEX IF EXISTS public.ix_events_dice_command_issue_id; \
         DROP INDEX IF EXISTS public.ix_events_undo_snapshot_id; \
         DROP INDEX IF EXISTS public.ix_events_repair_prerequisite_id; \
         DROP INDEX IF EXISTS public.ix_events_repair_list_id; \
         DROP INDEX IF EXISTS public.ix_events_repair_issue_id;",
    )
    .await
    .unwrap();

    let user_id: i32 = tx
        .query_one(
            "INSERT INTO users (username, email, password_hash) \
             VALUES ('events-fk-orphans', 'events-fk-orphans@example.com', 'hash') RETURNING id",
            params!(),
        )
        .await
        .unwrap()
        .get(0);
    tx.execute(
        "INSERT INTO events (type, timestamp, user_id, snoozed_thread_id, \
             dice_command_thread_id, dice_command_issue_id, undo_snapshot_id, \
             repair_prerequisite_id, repair_list_id, repair_issue_id) \
         VALUES ('reading_graph_repair', now(), $1, 2000001, 2000002, 2000003, \
                 2000004, 2000005, 2000006, 2000007)",
        params!(user_id),
    )
    .await
    .unwrap();

    let before_rows: Vec<String> = tx
        .query("SELECT to_jsonb(e)::text FROM public.events e ORDER BY e.id", params!())
        .await
        .unwrap()
        .iter()
        .map(|row| row.get(0))
        .collect();

    tx.execute("SAVEPOINT migration_attempt", params!())
        .await
        .unwrap();
    let error = tx
        .batch_execute(MIGRATION_SQL)
        .await
        .expect_err("orphaned event links must refuse the migration");
    tx.execute("ROLLBACK TO SAVEPOINT migration_attempt", params!())
        .await
        .unwrap();

    let message = error
        .as_db_error()
        .map(|db_error| db_error.message().to_string())
        .unwrap_or_else(|| error.to_string());
    for expected in [
        "snoozed_thread_id=1",
        "dice_command_thread_id=1",
        "dice_command_issue_id=1",
        "undo_snapshot_id=1",
        "repair_prerequisite_id=1",
        "repair_list_id=1",
        "repair_issue_id=1",
    ] {
        assert!(
            message.contains(expected),
            "refusal must report {expected}: {message}"
        );
    }

    let after_rows: Vec<String> = tx
        .query("SELECT to_jsonb(e)::text FROM public.events e ORDER BY e.id", params!())
        .await
        .unwrap()
        .iter()
        .map(|row| row.get(0))
        .collect();
    assert_eq!(before_rows, after_rows, "refusal must not change event rows");

    let constraints: i64 = tx
        .query_one(
            "SELECT count(*) FROM pg_constraint k \
             JOIN pg_class c ON c.oid = k.conrelid \
             JOIN pg_namespace n ON n.oid = c.relnamespace \
             WHERE k.contype = 'f' AND n.nspname = 'public' AND c.relname = 'events' \
               AND k.conname IN ( \
                   'events_snoozed_thread_id_fkey', \
                   'events_dice_command_thread_id_fkey', \
                   'events_dice_command_issue_id_fkey', \
                   'events_undo_snapshot_id_fkey', \
                   'events_repair_prerequisite_id_fkey', \
                   'events_repair_list_id_fkey', \
                   'events_repair_issue_id_fkey')",
            params!(),
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(constraints, 0, "refusal must not add any foreign key");

    let indexes: i64 = tx
        .query_one(
            "SELECT count(*) FROM pg_indexes \
             WHERE schemaname = 'public' AND tablename = 'events' \
               AND indexname IN ( \
                   'ix_events_snoozed_thread_id', \
                   'ix_events_dice_command_thread_id', \
                   'ix_events_dice_command_issue_id', \
                   'ix_events_undo_snapshot_id', \
                   'ix_events_repair_prerequisite_id', \
                   'ix_events_repair_list_id', \
                   'ix_events_repair_issue_id')",
            params!(),
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(indexes, 0, "refusal must not add any index");

    tx.rollback().await.unwrap();
}
