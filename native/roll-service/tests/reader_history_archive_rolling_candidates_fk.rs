#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #8402: archived rolling-recommendation candidate thread ids get a
//! history-preserving foreign key.

use comicpile_roll_service::db;
use comicpile_roll_service::test_support;
use tokio_postgres::Client;

const MIGRATION: &str = include_str!(
    "../../migrate/migrations/U1798873342__fk_reader_history_event_rolling_rec_ctx_candidate_thread_id.sql"
);

async fn insert_user(conn: &Client, name: &str) -> i32 {
    let email = format!("{name}@example.com");
    conn.query_one(
        "INSERT INTO users (username, email, password_hash) \
         VALUES ($1, $2, 'hash') RETURNING id",
        &[&name, &email],
    )
    .await
    .unwrap()
    .get(0)
}

async fn insert_thread(conn: &Client, user_id: i32, title: &str) -> i32 {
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

/// A history record with the archived context row the candidates hang from.
async fn insert_history_record(conn: &Client) -> i64 {
    let record_id: i64 = conn
        .query_one(
            "INSERT INTO reader_history_records (operation, reason) \
             VALUES ('delete', 'test') RETURNING id",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    conn.execute(
        "INSERT INTO reader_history_event_rolling_recommendation_contexts \
         (history_record_id, schema_version, algorithm_version, control_mode, die_size, \
          selected_queue_position, selected_index, selection_method) \
         VALUES ($1, 1, 'v1', 'contextual', 6, 1, 0, 'momentum')",
        &[&record_id],
    )
    .await
    .unwrap();
    record_id
}

async fn insert_candidate(conn: &Client, record_id: i64, position: i32, thread_id: i32) {
    conn.execute(
        "INSERT INTO reader_history_event_rolling_recommendation_context_candidates \
         (history_record_id, position, candidate_thread_id) VALUES ($1, $2, $3)",
        &[&record_id, &position, &thread_id],
    )
    .await
    .unwrap();
}

async fn candidate_links(conn: &Client, record_id: i64) -> Vec<Option<i32>> {
    conn.query(
        "SELECT candidate_thread_id \
         FROM reader_history_event_rolling_recommendation_context_candidates \
         WHERE history_record_id = $1 ORDER BY position",
        &[&record_id],
    )
    .await
    .unwrap()
    .iter()
    .map(|row| row.get(0))
    .collect()
}

#[tokio::test]
async fn archived_candidate_survives_thread_deletion_with_only_its_link_cleared() {
    let state = test_support::test_state(1)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let _guard = test_support::reset_for_test(&state).await;
    let conn = db::checkout(&state).await.expect("connection");

    let user_id = insert_user(&conn, "rolling-candidate-archive").await;
    let live = insert_thread(&conn, user_id, "Live").await;
    let doomed = insert_thread(&conn, user_id, "Doomed").await;
    let record_id = insert_history_record(&conn).await;
    insert_candidate(&conn, record_id, 0, doomed).await;
    insert_candidate(&conn, record_id, 1, live).await;

    conn.execute("DELETE FROM threads WHERE id = $1", &[&doomed])
        .await
        .unwrap();
    assert_eq!(candidate_links(&conn, record_id).await, vec![None, Some(live)]);

    // The archive writer can copy an id whose thread is already gone.
    insert_candidate(&conn, record_id, 2, doomed).await;
    assert_eq!(
        candidate_links(&conn, record_id).await,
        vec![None, Some(live), None]
    );
}

#[tokio::test]
async fn archived_candidate_link_is_set_null_indexed_and_unmarked() {
    let state = test_support::test_state(1)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let _guard = test_support::reset_for_test(&state).await;
    let conn = db::checkout(&state).await.expect("connection");

    let row = conn
        .query_one(
            "SELECT k.confrelid::regclass::text, k.confdeltype::text, \
                    EXISTS (SELECT 1 FROM pg_index i \
                            WHERE i.indrelid = k.conrelid AND i.indisvalid \
                              AND i.indkey[0] = k.conkey[1]), \
                    col_description(k.conrelid, k.conkey[1]) \
             FROM pg_constraint k \
             JOIN pg_attribute a ON a.attrelid = k.conrelid AND a.attnum = k.conkey[1] \
             WHERE k.contype = 'f' \
               AND k.conrelid = \
                   'public.reader_history_event_rolling_recommendation_context_candidates'::regclass \
               AND a.attname = 'candidate_thread_id'",
            &[],
        )
        .await
        .expect("candidate_thread_id must have a foreign key");
    assert_eq!(row.get::<_, String>(0), "threads");
    assert_eq!(row.get::<_, String>(1), "n", "ON DELETE SET NULL");
    assert!(row.get::<_, bool>(2), "the key needs a leading index");
    assert_eq!(row.get::<_, Option<String>>(3), None);
}

/// Put the column back to its pre-migration shape, plant a row that points at no
/// thread, and run the migration itself over it. Everything rolls back.
#[tokio::test]
async fn migration_clears_existing_dead_candidate_thread_ids() {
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

    let user_id = insert_user(&conn, "rolling-candidate-migrate").await;
    let live = insert_thread(&conn, user_id, "Live").await;
    let dead = insert_thread(&conn, user_id, "Dead").await;
    let record_id = insert_history_record(&conn).await;
    conn.execute("DELETE FROM threads WHERE id = $1", &[&dead])
        .await
        .unwrap();

    conn.batch_execute(
        "BEGIN;
         DROP TRIGGER tr_reader_history_rolling_rec_ctx_candidate_link
             ON public.reader_history_event_rolling_recommendation_context_candidates;
         ALTER TABLE public.reader_history_event_rolling_recommendation_context_candidates
             DROP CONSTRAINT reader_history_event_rolling_rec_ctx_candidates_thread_fkey,
             ALTER COLUMN candidate_thread_id SET NOT NULL;",
    )
    .await
    .unwrap();
    insert_candidate(&conn, record_id, 0, dead).await;
    insert_candidate(&conn, record_id, 1, live).await;

    let migrated = conn.batch_execute(MIGRATION).await;
    let links = match &migrated {
        Ok(()) => candidate_links(&conn, record_id).await,
        Err(_) => Vec::new(),
    };
    conn.batch_execute("ROLLBACK").await.unwrap();

    migrated.expect("migration must succeed over a dead reference");
    assert_eq!(links, vec![None, Some(live)]);
}
