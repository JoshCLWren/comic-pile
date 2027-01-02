#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #8401: archived recommendation-context candidate-weight ids get history-preserving FKs.
//!
//! Focused DB tests: archive weight rows survive deletion of the referenced thread
//! with only `candidate_id` cleared, every new FK uses ON DELETE SET NULL plus a
//! leading index, and no `legacy: #7598` marker remains on `candidate_id`.

use comicpile_roll_service::db;
use comicpile_roll_service::test_support;
use tokio_postgres::types::{FromSqlOwned, ToSql};

macro_rules! params {
    ($($value:expr),* $(,)?) => {
        &[$( &$value as &(dyn ToSql + Sync) ),*]
    };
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

/// A history record with the archived context row that weight rows hang from.
async fn insert_history_record(conn: &tokio_postgres::Client) -> i64 {
    let record_id: i64 = one(
        conn,
        "INSERT INTO reader_history_records (operation, reason) \
         VALUES ('delete', 'test') RETURNING id",
        params!(),
    )
    .await;
    conn.execute(
        "INSERT INTO reader_history_event_recommendation_contexts \
         (history_record_id, context_version, sc_thread_id) VALUES ($1, 1, 0)",
        params!(record_id),
    )
    .await
    .unwrap();
    record_id
}

#[tokio::test]
async fn candidate_weight_archive_survives_thread_deletion_and_nulls_link() {
    let state = test_support::test_state(1)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let _guard = test_support::reset_for_test(&state).await;
    let conn = db::checkout(&state).await.expect("connection");

    let user_id = insert_user(&conn, "rc-cw-archive").await;
    let thread_id = insert_thread(&conn, user_id, "Candidate Thread").await;
    let record_id = insert_history_record(&conn).await;

    conn.execute(
        "INSERT INTO reader_history_event_recommendation_context_candidate_weights \
         (history_record_id, position, candidate_id, weight, reasons, factors) \
         VALUES ($1, 0, $2, 0.72, ARRAY['reasons']::text[], ARRAY['factors']::text[])",
        &[&record_id, &thread_id],
    )
    .await
    .unwrap();

    // Delete the referenced thread: archive weight row survives, link is cleared.
    conn.execute("DELETE FROM threads WHERE id = $1", &[&thread_id])
        .await
        .unwrap();

    let count: i64 = conn
        .query_one(
            "SELECT count(*) FROM public.reader_history_event_recommendation_context_candidate_weights \
             WHERE history_record_id = $1 AND position = 0",
            &[&record_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(count, 1, "archive weight row must survive referenced thread deletion");

    let candidate_id: Option<i32> = conn
        .query_one(
            "SELECT candidate_id FROM public.reader_history_event_recommendation_context_candidate_weights \
             WHERE history_record_id = $1 AND position = 0",
            &[&record_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(candidate_id, None, "candidate_id must be nulled when the thread is deleted");

    // Other columns are untouched.
    let weight: f64 = conn
        .query_one(
            "SELECT weight FROM public.reader_history_event_recommendation_context_candidate_weights \
             WHERE history_record_id = $1 AND position = 0",
            &[&record_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(weight, 0.72, "weight must be unchanged");
}

#[tokio::test]
async fn candidate_weight_archive_fk_is_set_null_indexed_and_unmarked() {
    let state = test_support::test_state(1)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let _guard = test_support::reset_for_test(&state).await;
    let conn = db::checkout(&state).await.expect("connection");

    let fks = conn
        .query(
            "SELECT c.relname, a.attname, k.conname, k.confrelid::regclass::text, k.confdeltype::text, \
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
               AND c.relname = 'reader_history_event_recommendation_context_candidate_weights'",
            params!(),
        )
        .await
        .unwrap();

    let comment: String = conn
        .query_one(
            "SELECT COALESCE(col_description(c.oid, a.attnum), '') \
             FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace \
             JOIN pg_attribute a ON a.attrelid = c.oid \
             WHERE n.nspname = 'public' \
               AND c.relname = 'reader_history_event_recommendation_context_candidate_weights' \
               AND a.attname = 'candidate_id'",
            params!(),
        )
        .await
        .unwrap()
        .get(0);
    assert!(
        !comment.contains("legacy: #7598"),
        "candidate_id still carries legacy: #7598"
    );

    let fk = fks
        .iter()
        .find(|r| r.get::<_, String>(1) == "candidate_id")
        .unwrap_or_else(|| panic!("missing FK on candidate_id"));
    assert_eq!(
        fk.get::<_, String>(3),
        "threads",
        "candidate_id FK must reference public.threads"
    );
    assert_eq!(
        fk.get::<_, String>(4),
        "n",
        "candidate_id FK must use ON DELETE SET NULL"
    );
    assert!(
        fk.get::<_, bool>(5),
        "candidate_id FK must have a leading index"
    );
}

#[tokio::test]
async fn deleting_one_candidate_thread_nulls_only_its_weight_row() {
    let state = test_support::test_state(1)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let _guard = test_support::reset_for_test(&state).await;
    let conn = db::checkout(&state).await.expect("connection");

    let user_id = insert_user(&conn, "rc-cw-dead").await;
    let live_thread = insert_thread(&conn, user_id, "Live Thread").await;
    let dead_thread_id = insert_thread(&conn, user_id, "Dead Thread").await;
    let record_id = insert_history_record(&conn).await;

    // A weight row pointing at a thread we are about to delete (a dead reference
    // once that thread is gone).
    conn.execute(
        "INSERT INTO reader_history_event_recommendation_context_candidate_weights \
         (history_record_id, position, candidate_id, weight, reasons, factors) \
         VALUES ($1, 0, $2, 0.5, ARRAY['reasons']::text[], ARRAY['factors']::text[])",
        &[&record_id, &dead_thread_id],
    )
    .await
    .unwrap();
    // A weight row pointing at a live thread (kept).
    conn.execute(
        "INSERT INTO reader_history_event_recommendation_context_candidate_weights \
         (history_record_id, position, candidate_id, weight, reasons, factors) \
         VALUES ($1, 1, $2, 0.5, ARRAY['reasons']::text[], ARRAY['factors']::text[])",
        &[&record_id, &live_thread],
    )
    .await
    .unwrap();

    conn.execute("DELETE FROM threads WHERE id = $1", &[&dead_thread_id])
        .await
        .unwrap();

    let nulled: i64 = conn
        .query_one(
            "SELECT count(*) FROM public.reader_history_event_recommendation_context_candidate_weights \
             WHERE history_record_id = $1 AND candidate_id IS NULL",
            &[&record_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        nulled, 1,
        "exactly one candidate_id must be nulled for the deleted thread"
    );
    let kept: i64 = conn
        .query_one(
            "SELECT count(*) FROM public.reader_history_event_recommendation_context_candidate_weights \
             WHERE history_record_id = $1 AND candidate_id = $2",
            &[&record_id, &live_thread],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        kept, 1,
        "candidate_id must be preserved for the live thread"
    );
}

#[tokio::test]
async fn deleting_a_candidate_thread_still_archives_the_event() {
    let state = test_support::test_state(1)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let _guard = test_support::reset_for_test(&state).await;
    let conn = db::checkout(&state).await.expect("connection");

    let user_id = insert_user(&conn, "rc-cw-cascade").await;
    let thread_id = insert_thread(&conn, user_id, "Cascade Thread").await;
    let event_id: i32 = one(
        &conn,
        "INSERT INTO events (type, user_id, thread_id, selected_thread_id, \"timestamp\") \
         VALUES ('roll', $1, $2, $2, now()) RETURNING id",
        params!(user_id, thread_id),
    )
    .await;
    conn.execute(
        "INSERT INTO event_recommendation_contexts \
         (event_id, context_version, sc_thread_id, has_candidate_weights, \
          candidate_weights_is_null) VALUES ($1, 1, $2, true, false)",
        params!(event_id, thread_id),
    )
    .await
    .unwrap();
    conn.execute(
        "INSERT INTO event_recommendation_context_candidate_weights \
         (event_id, position, candidate_id, weight, reasons, factors) \
         VALUES ($1, 0, $2, 0.5, ARRAY['reasons']::text[], ARRAY['factors']::text[])",
        params!(event_id, thread_id),
    )
    .await
    .unwrap();

    conn.execute("DELETE FROM threads WHERE id = $1", params!(thread_id))
        .await
        .unwrap();

    // The event cascades away with its thread; its archived weights must remain.
    let archived: i64 = one(
        &conn,
        "SELECT count(*) FROM reader_history_event_recommendation_context_candidate_weights \
         WHERE candidate_id IS NULL AND weight = 0.5",
        params!(),
    )
    .await;
    assert_eq!(archived, 1, "the archived weight row was lost");
}

const MIGRATION: &str = include_str!(
    "../../migrate/migrations/U1798786400__fk_reader_history_event_recommendation_context_candidate_weights.sql"
);

/// Put the column back to its pre-migration shape, plant a row that points at no
/// thread, and run the migration itself over it. Everything rolls back.
#[tokio::test]
async fn migration_clears_existing_dead_candidate_ids() {
    let state = test_support::test_state(1)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let _guard = test_support::reset_for_test(&state).await;
    // Only the schema owner may alter the table; app connections cannot.
    let (conn, connection) =
        tokio_postgres::connect(&test_support::process_admin_url(), tokio_postgres::NoTls)
            .await
            .expect("connect admin");
    tokio::spawn(connection);

    let user_id = insert_user(&conn, "rc-cw-migrate").await;
    let live_thread = insert_thread(&conn, user_id, "Live Thread").await;
    let dead_thread = insert_thread(&conn, user_id, "Dead Thread").await;
    let record_id = insert_history_record(&conn).await;
    conn.execute("DELETE FROM threads WHERE id = $1", &[&dead_thread])
        .await
        .unwrap();

    conn.batch_execute(
        "BEGIN;
         DROP TRIGGER tr_reader_history_rec_ctx_weight_link
             ON public.reader_history_event_recommendation_context_candidate_weights;
         ALTER TABLE public.reader_history_event_recommendation_context_candidate_weights
             DROP CONSTRAINT reader_history_event_rec_ctx_cw_candidate_fkey,
             ALTER COLUMN candidate_id SET NOT NULL;",
    )
    .await
    .unwrap();
    for (position, candidate) in [(0_i32, dead_thread), (1, live_thread)] {
        conn.execute(
            "INSERT INTO reader_history_event_recommendation_context_candidate_weights \
             (history_record_id, position, candidate_id, weight, reasons, factors) \
             VALUES ($1, $2, $3, 0.5, ARRAY['reasons']::text[], ARRAY['factors']::text[])",
            &[&record_id, &position, &candidate],
        )
        .await
        .unwrap();
    }

    let migrated = conn.batch_execute(MIGRATION).await;
    let rows = match migrated {
        Ok(()) => conn
            .query(
                "SELECT candidate_id FROM \
                 public.reader_history_event_recommendation_context_candidate_weights \
                 WHERE history_record_id = $1 ORDER BY position",
                &[&record_id],
            )
            .await
            .map_err(|error| error.to_string()),
        Err(error) => Err(format!("{error:?}")),
    };
    conn.batch_execute("ROLLBACK").await.unwrap();

    let links: Vec<Option<i32>> = rows
        .expect("migration must succeed over a dead reference")
        .iter()
        .map(|row| row.get(0))
        .collect();
    assert_eq!(links, vec![None, Some(live_thread)]);
}
