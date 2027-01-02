#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #8400: migration cleanup for the archived recommendation-context
//! selected-candidate FKs.
//!
//! Restores the pre-migration shape, plants one valid row and one row whose
//! both links are dead, runs the shipped migration inside a transaction, and
//! verifies dead links are nulled under the documented rule while valid links
//! and rows survive. The transaction rolls back.

use comicpile_roll_service::test_support;
use tokio_postgres::types::{FromSqlOwned, ToSql};

const MIGRATION_SQL: &str = include_str!(
    "../../migrate/migrations/U1798869017__fk_reader_history_event_rec_ctx_sc_ids.sql"
);

const TABLE: &str = "reader_history_event_recommendation_contexts";

/// `(column, constraint name, target table)` for the two selected-candidate id columns.
const ARCHIVE_CONTEXT_FKS: &[(&str, &str, &str)] = &[
    (
        "sc_thread_id",
        "reader_history_event_recommendation_contexts_sc_thread_id_fkey",
        "threads",
    ),
    (
        "sc_issue_id",
        "reader_history_event_recommendation_contexts_sc_issue_id_fkey",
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

#[tokio::test]
async fn migration_nulls_dead_references_under_its_documented_rule() {
    let (_state, _guard) = setup().await;
    let (mut client, connection) =
        tokio_postgres::connect(&test_support::process_admin_url(), tokio_postgres::NoTls)
            .await
            .expect("connect admin");
    tokio::spawn(connection);

    let tx = client.transaction().await.expect("tx");
    // Restore the pre-migration shape: no FKs, no leading indexes, no insert
    // guard, and sc_thread_id NOT NULL again. The table is empty after reset,
    // so the NOT NULL restore is safe.
    tx.batch_execute(
        "ALTER TABLE public.reader_history_event_recommendation_contexts \
             DROP CONSTRAINT IF EXISTS \
                 reader_history_event_recommendation_contexts_sc_thread_id_fkey, \
             DROP CONSTRAINT IF EXISTS \
                 reader_history_event_recommendation_contexts_sc_issue_id_fkey; \
         DROP INDEX IF EXISTS \
             public.ix_reader_history_event_recommendation_contexts_sc_thread_id; \
         DROP INDEX IF EXISTS \
             public.ix_reader_history_event_recommendation_contexts_sc_issue_id; \
         DROP TRIGGER IF EXISTS tr_reader_history_rec_ctx_sc_link \
             ON public.reader_history_event_recommendation_contexts; \
         ALTER TABLE public.reader_history_event_recommendation_contexts \
             ALTER COLUMN sc_thread_id SET NOT NULL;",
    )
    .await
    .unwrap();

    let user_id: i32 = tx_one(
        &tx,
        "INSERT INTO users (username, email, password_hash) \
         VALUES ('rc-sc-orphans', 'rc-sc-orphans@example.com', 'hash') RETURNING id",
        params!(),
    )
    .await;
    let live_thread: i32 = tx_one(
        &tx,
        "INSERT INTO threads (title, format, issues_remaining, queue_position, status, \
             user_id, created_at, total_issues, reading_progress, is_blocked) \
         VALUES ('Live Orphan Target', 'comic', 1, 1, 'active', $1, now(), 1, 'in_progress', false) \
         RETURNING id",
        params!(user_id),
    )
    .await;
    let live_issue: i32 = tx_one(
        &tx,
        "INSERT INTO issues (thread_id, issue_number, status, created_at, position) \
         VALUES ($1, '1', 'unread', now(), 1) RETURNING id",
        params!(live_thread),
    )
    .await;
    let valid_record: i64 = tx_one(
        &tx,
        "INSERT INTO reader_history_records (operation, reason) \
         VALUES ('delete', 'test') RETURNING id",
        params!(),
    )
    .await;
    let orphan_record: i64 = tx_one(
        &tx,
        "INSERT INTO reader_history_records (operation, reason) \
         VALUES ('delete', 'test') RETURNING id",
        params!(),
    )
    .await;

    // One row with valid references and one row whose both links are dead.
    tx_exec(
        &tx,
        "INSERT INTO public.reader_history_event_recommendation_contexts \
             (history_record_id, context_version, sc_thread_id, sc_issue_id) \
         VALUES ($1, 2, $2, $3)",
        params!(valid_record, live_thread, live_issue),
    )
    .await;
    tx_exec(
        &tx,
        "INSERT INTO public.reader_history_event_recommendation_contexts \
             (history_record_id, context_version, sc_thread_id, sc_issue_id) \
         VALUES ($1, 2, 2000001, 2000002)",
        params!(orphan_record),
    )
    .await;

    tx.batch_execute(MIGRATION_SQL)
        .await
        .expect("the migration must succeed by nulling dead references under its documented rule");

    let orphan_links: (Option<i32>, Option<i32>) = {
        let row = tx
            .query_one(
                "SELECT sc_thread_id, sc_issue_id \
                 FROM public.reader_history_event_recommendation_contexts \
                 WHERE history_record_id = $1",
                params!(orphan_record),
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
                 FROM public.reader_history_event_recommendation_contexts \
                 WHERE history_record_id = $1",
                params!(valid_record),
            )
            .await
            .unwrap();
        (row.get(0), row.get(1))
    };
    assert_eq!(
        valid_links,
        (Some(live_thread), Some(live_issue)),
        "valid references must be preserved untouched"
    );
    let kept: i64 = tx_one(
        &tx,
        "SELECT count(*) FROM public.reader_history_event_recommendation_contexts",
        params!(),
    )
    .await;
    assert_eq!(kept, 2, "the migration must not delete any context row");

    let thread_id_not_null: bool = tx_one(
        &tx,
        "SELECT attnotnull FROM pg_attribute \
         WHERE attrelid = 'public.reader_history_event_recommendation_contexts'::regclass \
           AND attname = 'sc_thread_id'",
        params!(),
    )
    .await;
    assert!(
        !thread_id_not_null,
        "the migration must relax sc_thread_id NOT NULL for SET NULL"
    );

    for (column, expected_constraint, expected_target) in ARCHIVE_CONTEXT_FKS {
        let constrained: i64 = tx_one(
            &tx,
            "SELECT count(*) FROM pg_constraint k \
             JOIN pg_class c ON c.oid = k.conrelid \
             JOIN pg_namespace n ON n.oid = c.relnamespace \
             JOIN pg_class confrel ON confrel.oid = k.confrelid \
             WHERE k.contype = 'f' AND n.nspname = 'public' \
               AND c.relname = $1 \
               AND k.conname = $2 AND confrel.relname = $3 \
               AND k.confdeltype::text = 'n'",
            params!(TABLE, *expected_constraint, *expected_target),
        )
        .await;
        assert_eq!(
            constrained, 1,
            "the migration must add the {expected_constraint} SET NULL FK"
        );

        let indexed: i64 = tx_one(
            &tx,
            "SELECT count(*) FROM pg_indexes \
             WHERE schemaname = 'public' AND tablename = $1 AND indexname = $2",
            params!(TABLE, format!("ix_reader_history_event_recommendation_contexts_{column}")),
        )
        .await;
        assert_eq!(
            indexed, 1,
            "the migration must add the leading index for {column}"
        );

        let comment: String = tx_one(
            &tx,
            "SELECT COALESCE(col_description(c.oid, a.attnum), '') \
             FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace \
             JOIN pg_attribute a ON a.attrelid = c.oid \
             WHERE n.nspname = 'public' AND c.relname = $1 AND a.attname = $2",
            params!(TABLE, *column),
        )
        .await;
        assert!(
            !comment.contains("legacy: #7598"),
            "{TABLE}.{column} still carries legacy: #7598 after migration"
        );
    }

    // The insert guard resolves dangling links on new archive writes too.
    let guarded_record: i64 = tx_one(
        &tx,
        "INSERT INTO reader_history_records (operation, reason) \
         VALUES ('delete', 'test') RETURNING id",
        params!(),
    )
    .await;
    tx_exec(
        &tx,
        "INSERT INTO public.reader_history_event_recommendation_contexts \
             (history_record_id, context_version, sc_thread_id, sc_issue_id) \
         VALUES ($1, 2, 2000003, 2000004)",
        params!(guarded_record),
    )
    .await;
    let guarded_links: (Option<i32>, Option<i32>) = {
        let row = tx
            .query_one(
                "SELECT sc_thread_id, sc_issue_id \
                 FROM public.reader_history_event_recommendation_contexts \
                 WHERE history_record_id = $1",
                params!(guarded_record),
            )
            .await
            .unwrap();
        (row.get(0), row.get(1))
    };
    assert_eq!(
        guarded_links,
        (None, None),
        "insert guard must null dangling links before the FKs check"
    );

    tx.rollback().await.unwrap();
}
