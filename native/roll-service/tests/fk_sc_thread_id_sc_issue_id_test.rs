#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #8398: the live typed recommendation-context table
//! `event_recommendation_contexts` carries real foreign keys on
//! `sc_thread_id` and `sc_issue_id` with ON DELETE SET NULL, leading indexes
//! and no `legacy: #7598` markers.
//!
//! Focused DB tests: the canonical schema constrains and indexes both columns
//! with SET NULL semantics; existing valid context rows survive deletion of
//! the referenced issue and thread with only the dead link nulled; and the
//! migration nulls dead references under its documented rule before adding
//! constraints, without deleting or altering valid rows.

use comicpile_roll_service::db;
use comicpile_roll_service::test_support;
use tokio_postgres::types::{FromSqlOwned, ToSql};

const MIGRATION_SQL: &str =
    include_str!("../../migrate/migrations/U1798824529__fk_event_rec_ctx_sc_ids.sql");

/// `(column, constraint name, target table)` for the two selected-candidate id columns.
const CONTEXT_FKS: &[(&str, &str, &str)] = &[
    (
        "sc_thread_id",
        "event_recommendation_contexts_sc_thread_id_fkey",
        "threads",
    ),
    (
        "sc_issue_id",
        "event_recommendation_contexts_sc_issue_id_fkey",
        "issues",
    ),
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

async fn tx_exec(tx: &tokio_postgres::Transaction<'_>, sql: &str, params: &[&(dyn ToSql + Sync)]) {
    tx.execute(sql, params).await.unwrap();
}

async fn tx_one<T: FromSqlOwned>(
    tx: &tokio_postgres::Transaction<'_>,
    sql: &str,
    params: &[&(dyn ToSql + Sync)],
) -> T {
    tx.query_one(sql, params).await.unwrap().get(0)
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

async fn insert_event(conn: &tokio_postgres::Client, user_id: i32, thread_id: i32) -> i32 {
    one(
        conn,
        "INSERT INTO events (type, timestamp, user_id, thread_id) \
         VALUES ('roll', now(), $1, $2) RETURNING id",
        params!(user_id, thread_id),
    )
    .await
}

/// The `(sc_thread_id, sc_issue_id)` links of one context row.
async fn context_links(
    conn: &tokio_postgres::Client,
    event_id: i32,
) -> (Option<i32>, Option<i32>) {
    let row = conn
        .query_one(
            "SELECT sc_thread_id, sc_issue_id \
             FROM public.event_recommendation_contexts WHERE event_id = $1",
            params!(event_id),
        )
        .await
        .unwrap();
    (row.get(0), row.get(1))
}

#[tokio::test]
async fn context_fk_columns_are_set_null_fks_indexed_and_unmarked() {
    let (state, _guard) = setup().await;
    let conn = db::checkout(&state).await.expect("connection");

    for (column, expected_constraint, expected_target) in CONTEXT_FKS {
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
                   AND c.relname = 'event_recommendation_contexts' AND a.attname = $1",
                params!(*column),
            )
            .await
            .unwrap_or_else(|error| {
                panic!(
                    "event_recommendation_contexts.{column} must have a foreign key: {error}"
                )
            });
        assert_eq!(
            fk.get::<_, String>(0),
            *expected_constraint,
            "event_recommendation_contexts.{column} FK constraint name"
        );
        assert_eq!(
            fk.get::<_, String>(1),
            *expected_target,
            "event_recommendation_contexts.{column} must reference {expected_target}"
        );
        assert_eq!(
            fk.get::<_, String>(2),
            "n",
            "event_recommendation_contexts.{column} FK must use ON DELETE SET NULL"
        );
        assert!(
            fk.get::<_, bool>(3),
            "event_recommendation_contexts.{column} FK must have a leading index"
        );

        let comment: String = one(
            &conn,
            "SELECT COALESCE(col_description(c.oid, a.attnum), '') \
             FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace \
             JOIN pg_attribute a ON a.attrelid = c.oid \
             WHERE n.nspname = 'public' AND c.relname = 'event_recommendation_contexts' \
               AND a.attname = $1",
            params!(*column),
        )
        .await;
        assert!(
            !comment.contains("legacy: #7598"),
            "event_recommendation_contexts.{column} still carries legacy: #7598"
        );
    }

    // ON DELETE SET NULL needs a nullable column; the migration relaxed
    // sc_thread_id's original NOT NULL for exactly this reason.
    let thread_id_not_null: bool = one(
        &conn,
        "SELECT attnotnull FROM pg_attribute \
         WHERE attrelid = 'public.event_recommendation_contexts'::regclass \
           AND attname = 'sc_thread_id'",
        params!(),
    )
    .await;
    assert!(
        !thread_id_not_null,
        "sc_thread_id must be nullable so ON DELETE SET NULL can drop the link"
    );
}

#[tokio::test]
async fn deleting_referenced_issue_and_thread_preserves_context_and_nulls_only_links() {
    let (state, _guard) = setup().await;
    let conn = db::checkout(&state).await.expect("connection");

    let user_id = insert_user(&conn, "ctx-fk-delete").await;
    let anchor_thread = insert_thread(&conn, user_id, "Context Anchor Thread").await;
    let target_thread = insert_thread(&conn, user_id, "Context Target Thread").await;
    let target_issue = insert_issue(&conn, target_thread, "1", 1).await;
    // The context's event sits on the anchor thread: deleting the target
    // thread must not cascade through events.thread_id (ON DELETE CASCADE)
    // into the context row, so the assertions prove only the new FKs'
    // SET NULL behavior.
    let event_id = insert_event(&conn, user_id, anchor_thread).await;
    exec(
        &conn,
        "INSERT INTO event_recommendation_contexts \
             (event_id, context_version, sc_thread_id, sc_issue_id) \
         VALUES ($1, 2, $2, $3)",
        params!(event_id, target_thread, target_issue),
    )
    .await;

    let (thread_link, issue_link) = context_links(&conn, event_id).await;
    assert_eq!(thread_link, Some(target_thread), "valid sc_thread_id link");
    assert_eq!(issue_link, Some(target_issue), "valid sc_issue_id link");

    // Deleting the referenced issue keeps the context row and nulls only
    // sc_issue_id.
    exec(&conn, "DELETE FROM issues WHERE id = $1", params!(target_issue)).await;
    let (thread_link, issue_link) = context_links(&conn, event_id).await;
    assert_eq!(
        thread_link,
        Some(target_thread),
        "sc_thread_id must stay linked while the thread exists"
    );
    assert_eq!(issue_link, None, "sc_issue_id must be nulled by ON DELETE SET NULL");

    // Deleting the referenced thread keeps the context row and nulls only
    // sc_thread_id.
    exec(
        &conn,
        "DELETE FROM threads WHERE id = $1",
        params!(target_thread),
    )
    .await;
    let (thread_link, issue_link) = context_links(&conn, event_id).await;
    assert_eq!(
        thread_link,
        None,
        "sc_thread_id must be nulled by ON DELETE SET NULL"
    );
    assert_eq!(issue_link, None, "sc_issue_id stays nulled");
    let kept: i64 = one(
        &conn,
        "SELECT count(*) FROM public.event_recommendation_contexts WHERE event_id = $1",
        params!(event_id),
    )
    .await;
    assert_eq!(kept, 1, "the context row must survive every referenced delete");
}

#[tokio::test]
async fn migration_nulls_dead_references_under_its_documented_rule() {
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
    // Restore the pre-migration shape: no FKs, no leading indexes, and
    // sc_thread_id NOT NULL again. The table is empty after the reset, so the
    // NOT NULL restore is safe.
    tx.batch_execute(
        "ALTER TABLE public.event_recommendation_contexts \
             DROP CONSTRAINT IF EXISTS event_recommendation_contexts_sc_thread_id_fkey, \
             DROP CONSTRAINT IF EXISTS event_recommendation_contexts_sc_issue_id_fkey; \
         DROP INDEX IF EXISTS public.ix_event_recommendation_contexts_sc_thread_id; \
         DROP INDEX IF EXISTS public.ix_event_recommendation_contexts_sc_issue_id; \
         ALTER TABLE public.event_recommendation_contexts \
             ALTER COLUMN sc_thread_id SET NOT NULL;",
    )
    .await
    .unwrap();

    let user_id: i32 = tx_one(
        &tx,
        "INSERT INTO users (username, email, password_hash) \
         VALUES ('ctx-fk-orphans', 'ctx-fk-orphans@example.com', 'hash') RETURNING id",
        params!(),
    )
    .await;
    let anchor_thread: i32 = tx_one(
        &tx,
        "INSERT INTO threads (title, format, issues_remaining, queue_position, status, \
             user_id, created_at, total_issues, reading_progress, is_blocked) \
         VALUES ('Orphan Anchor', 'comic', 1, 1, 'active', $1, now(), 1, 'in_progress', false) \
         RETURNING id",
        params!(user_id),
    )
    .await;
    let target_thread: i32 = tx_one(
        &tx,
        "INSERT INTO threads (title, format, issues_remaining, queue_position, status, \
             user_id, created_at, total_issues, reading_progress, is_blocked) \
         VALUES ('Orphan Target', 'comic', 1, 1, 'active', $1, now(), 1, 'in_progress', false) \
         RETURNING id",
        params!(user_id),
    )
    .await;
    let target_issue: i32 = tx_one(
        &tx,
        "INSERT INTO issues (thread_id, issue_number, status, created_at, position) \
         VALUES ($1, '1', 'unread', now(), 1) RETURNING id",
        params!(target_thread),
    )
    .await;
    let valid_event: i32 = tx_one(
        &tx,
        "INSERT INTO events (type, timestamp, user_id, thread_id) \
         VALUES ('roll', now(), $1, $2) RETURNING id",
        params!(user_id, anchor_thread),
    )
    .await;
    let orphan_event: i32 = tx_one(
        &tx,
        "INSERT INTO events (type, timestamp, user_id, thread_id) \
         VALUES ('roll', now(), $1, $2) RETURNING id",
        params!(user_id, anchor_thread),
    )
    .await;
    // One row with valid references and one row whose both links are dead.
    tx_exec(
        &tx,
        "INSERT INTO event_recommendation_contexts \
             (event_id, context_version, sc_thread_id, sc_issue_id) \
         VALUES ($1, 2, $2, $3)",
        params!(valid_event, target_thread, target_issue),
    )
    .await;
    tx_exec(
        &tx,
        "INSERT INTO event_recommendation_contexts \
             (event_id, context_version, sc_thread_id, sc_issue_id) \
         VALUES ($1, 2, 2000001, 2000002)",
        params!(orphan_event),
    )
    .await;

    tx.batch_execute(MIGRATION_SQL)
        .await
        .expect("the migration must succeed by nulling dead references under its documented rule");

    let orphan_links: (Option<i32>, Option<i32>) = {
        let row = tx
            .query_one(
                "SELECT sc_thread_id, sc_issue_id \
                 FROM public.event_recommendation_contexts WHERE event_id = $1",
                params!(orphan_event),
            )
            .await
            .unwrap();
        (row.get(0), row.get(1))
    };
    assert_eq!(
        orphan_links,
        (None, None),
        "dead references must be nulled, not deleted or kept"
    );
    let valid_links: (Option<i32>, Option<i32>) = {
        let row = tx
            .query_one(
                "SELECT sc_thread_id, sc_issue_id \
                 FROM public.event_recommendation_contexts WHERE event_id = $1",
                params!(valid_event),
            )
            .await
            .unwrap();
        (row.get(0), row.get(1))
    };
    assert_eq!(
        valid_links,
        (Some(target_thread), Some(target_issue)),
        "valid references must be preserved untouched"
    );
    let kept: i64 = tx_one(
        &tx,
        "SELECT count(*) FROM public.event_recommendation_contexts",
        params!(),
    )
    .await;
    assert_eq!(kept, 2, "the migration must not delete any context row");

    let thread_id_not_null: bool = tx_one(
        &tx,
        "SELECT attnotnull FROM pg_attribute \
         WHERE attrelid = 'public.event_recommendation_contexts'::regclass \
           AND attname = 'sc_thread_id'",
        params!(),
    )
    .await;
    assert!(
        !thread_id_not_null,
        "the migration must relax sc_thread_id NOT NULL for SET NULL"
    );

    for (column, expected_constraint, expected_target) in CONTEXT_FKS {
        let constrained: i64 = tx_one(
            &tx,
            "SELECT count(*) FROM pg_constraint k \
             JOIN pg_class c ON c.oid = k.conrelid \
             JOIN pg_namespace n ON n.oid = c.relnamespace \
             JOIN pg_class confrel ON confrel.oid = k.confrelid \
             WHERE k.contype = 'f' AND n.nspname = 'public' \
               AND c.relname = 'event_recommendation_contexts' \
               AND k.conname = $1 AND confrel.relname = $2 \
               AND k.confdeltype::text = 'n'",
            params!(*expected_constraint, *expected_target),
        )
        .await;
        assert_eq!(
            constrained, 1,
            "the migration must add the {expected_constraint} SET NULL FK"
        );

        let indexed: i64 = tx_one(
            &tx,
            "SELECT count(*) FROM pg_indexes \
             WHERE schemaname = 'public' \
               AND tablename = 'event_recommendation_contexts' \
               AND indexname = $1",
            params!(format!("ix_event_recommendation_contexts_{column}")),
        )
        .await;
        assert_eq!(
            indexed, 1,
            "the migration must add the leading index for {column}"
        );
    }

    tx.rollback().await.unwrap();
}