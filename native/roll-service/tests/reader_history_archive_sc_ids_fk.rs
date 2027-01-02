#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #8400: archived recommendation-context selected-candidate ids get
//! history-preserving FKs (`sc_thread_id` -> threads, `sc_issue_id` -> issues).
//!
//! Focused DB tests: archive context rows survive deletion of the referenced
//! thread/issue with only the dead link cleared, both new FKs use ON DELETE SET
//! NULL plus leading indexes, no `legacy: #7598` marker remains, and the
//! migration nulls pre-existing dead references before constraining the columns.

use comicpile_roll_service::db;
use comicpile_roll_service::test_support;
use tokio_postgres::types::{FromSqlOwned, ToSql};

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

async fn insert_history_record(conn: &tokio_postgres::Client) -> i64 {
    one(
        conn,
        "INSERT INTO reader_history_records (operation, reason) \
         VALUES ('delete', 'test') RETURNING id",
        params!(),
    )
    .await
}

async fn context_links(
    conn: &tokio_postgres::Client,
    history_record_id: i64,
) -> (Option<i32>, Option<i32>) {
    let row = conn
        .query_one(
            "SELECT sc_thread_id, sc_issue_id \
             FROM public.reader_history_event_recommendation_contexts \
             WHERE history_record_id = $1",
            params!(history_record_id),
        )
        .await
        .unwrap();
    (row.get(0), row.get(1))
}

#[tokio::test]
async fn archive_context_fk_columns_are_set_null_fks_indexed_and_unmarked() {
    let (state, _guard) = setup().await;
    let conn = db::checkout(&state).await.expect("connection");

    for (column, expected_constraint, expected_target) in ARCHIVE_CONTEXT_FKS {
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
                   AND c.relname = $1 AND a.attname = $2",
                params!(TABLE, *column),
            )
            .await
            .unwrap_or_else(|error| {
                panic!("{TABLE}.{column} must have a foreign key: {error}")
            });
        assert_eq!(
            fk.get::<_, String>(0),
            *expected_constraint,
            "{TABLE}.{column} FK constraint name"
        );
        assert_eq!(
            fk.get::<_, String>(1),
            *expected_target,
            "{TABLE}.{column} must reference {expected_target}"
        );
        assert_eq!(
            fk.get::<_, String>(2),
            "n",
            "{TABLE}.{column} FK must use ON DELETE SET NULL"
        );
        assert!(
            fk.get::<_, bool>(3),
            "{TABLE}.{column} FK must have a leading index"
        );

        let comment: String = one(
            &conn,
            "SELECT COALESCE(col_description(c.oid, a.attnum), '') \
             FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace \
             JOIN pg_attribute a ON a.attrelid = c.oid \
             WHERE n.nspname = 'public' AND c.relname = $1 AND a.attname = $2",
            params!(TABLE, *column),
        )
        .await;
        assert!(
            !comment.contains("legacy: #7598"),
            "{TABLE}.{column} still carries legacy: #7598"
        );
    }

    // ON DELETE SET NULL needs a nullable column; the migration relaxed
    // sc_thread_id's original NOT NULL for exactly this reason.
    let thread_id_not_null: bool = one(
        &conn,
        "SELECT attnotnull FROM pg_attribute \
         WHERE attrelid = 'public.reader_history_event_recommendation_contexts'::regclass \
           AND attname = 'sc_thread_id'",
        params!(),
    )
    .await;
    assert!(
        !thread_id_not_null,
        "sc_thread_id must be nullable so ON DELETE SET NULL can drop the link"
    );

    let trigger: i64 = one(
        &conn,
        "SELECT count(*) FROM pg_trigger t JOIN pg_class c ON c.oid = t.tgrelid \
         JOIN pg_namespace n ON n.oid = c.relnamespace \
         WHERE n.nspname = 'public' AND c.relname = $1 \
           AND t.tgname = 'tr_reader_history_rec_ctx_sc_link' AND NOT t.tgisinternal",
        params!(TABLE),
    )
    .await;
    assert_eq!(trigger, 1, "archive context insert link guard trigger must exist");
}

#[tokio::test]
async fn deleting_referenced_issue_and_thread_preserves_archive_context_and_nulls_only_links() {
    let (state, _guard) = setup().await;
    let conn = db::checkout(&state).await.expect("connection");

    let user_id = insert_user(&conn, "rc-sc-delete").await;
    let target_thread = insert_thread(&conn, user_id, "Selected Candidate Thread").await;
    let target_issue = insert_issue(&conn, target_thread, "1", 1).await;
    let record_id = insert_history_record(&conn).await;
    exec(
        &conn,
        "INSERT INTO public.reader_history_event_recommendation_contexts \
             (history_record_id, context_version, sc_thread_id, sc_issue_id, \
              sc_has_issue_number, sc_issue_number, bandwidth) \
         VALUES ($1, 2, $2, $3, true, '1', 'light')",
        params!(record_id, target_thread, target_issue),
    )
    .await;

    assert_eq!(
        context_links(&conn, record_id).await,
        (Some(target_thread), Some(target_issue)),
        "valid links must be stored"
    );

    // Deleting the referenced issue keeps the archive row and nulls only sc_issue_id.
    exec(&conn, "DELETE FROM issues WHERE id = $1", params!(target_issue)).await;
    assert_eq!(
        context_links(&conn, record_id).await,
        (Some(target_thread), None),
        "sc_issue_id must be nulled while sc_thread_id stays linked"
    );
    let (context_version, bandwidth): (i32, Option<String>) = {
        let row = conn
            .query_one(
                "SELECT context_version, bandwidth \
                 FROM public.reader_history_event_recommendation_contexts \
                 WHERE history_record_id = $1",
                params!(record_id),
            )
            .await
            .unwrap();
        (row.get(0), row.get(1))
    };
    assert_eq!(context_version, 2, "other context columns must stay unchanged");
    assert_eq!(bandwidth.as_deref(), Some("light"), "bandwidth must stay unchanged");

    // Deleting the referenced thread keeps the archive row and nulls sc_thread_id.
    exec(&conn, "DELETE FROM threads WHERE id = $1", params!(target_thread)).await;
    assert_eq!(
        context_links(&conn, record_id).await,
        (None, None),
        "sc_thread_id must be nulled by ON DELETE SET NULL"
    );
    let kept: i64 = one(
        &conn,
        "SELECT count(*) FROM public.reader_history_event_recommendation_contexts \
         WHERE history_record_id = $1 AND context_version = 2 AND bandwidth = 'light'",
        params!(record_id),
    )
    .await;
    assert_eq!(kept, 1, "archive context row must survive every referenced delete");
}

#[tokio::test]
async fn deleting_selected_candidate_thread_still_archives_event_context() {
    let (state, _guard) = setup().await;
    let conn = db::checkout(&state).await.expect("connection");

    let user_id = insert_user(&conn, "rc-sc-cascade").await;
    let thread_id = insert_thread(&conn, user_id, "Cascade Selected Thread").await;
    let issue_id = insert_issue(&conn, thread_id, "1", 1).await;
    let event_id: i32 = one(
        &conn,
        "INSERT INTO events \
             (type, timestamp, user_id, thread_id, selected_thread_id, issue_id) \
         VALUES ('roll', now(), $1, $2, $2, $3) RETURNING id",
        params!(user_id, thread_id, issue_id),
    )
    .await;
    exec(
        &conn,
        "INSERT INTO public.event_recommendation_contexts \
             (event_id, context_version, sc_thread_id, sc_issue_id, \
              sc_has_issue_number, sc_issue_number, \
              sc_has_effort_minutes, sc_effort_minutes, sc_has_effort_band, sc_effort_band, \
              sc_has_effort_source, sc_effort_source, sc_has_effort_confidence, sc_effort_confidence, \
              sc_has_effort_sample_count, sc_effort_sample_count, \
              has_candidate_weights, candidate_weights_is_null, \
              has_selected_weight, selected_weight, \
              has_bandwidth, bandwidth, \
              has_bandwidth_source, bandwidth_source, \
              has_bandwidth_confidence, bandwidth_confidence, \
              has_random_bypass, random_bypass, \
              has_balanced_neutrality, balanced_neutrality, \
              has_algorithm_version, algorithm_version, \
              has_control_mode, control_mode) \
         VALUES ($1, 2, $2, $3, true, '1', \
                 true, 11.25, true, 'light', \
                 true, 'observed_thread', true, 0.8, \
                 true, 5, \
                 true, false, \
                 true, 0.72, \
                 true, 'light', \
                 true, 'default', \
                 true, 0.0, \
                 true, false, \
                 true, false, \
                 true, 'v1-contextual', \
                 true, 'contextual')",
        params!(event_id, thread_id, issue_id),
    )
    .await;
    exec(
        &conn,
        "INSERT INTO public.event_recommendation_context_candidate_weights \
             (event_id, position, candidate_id, weight, reasons, factors) \
         VALUES ($1, 0, $2, 0.72, ARRAY['bandwidth_light_favors_low_effort'], ARRAY['bandwidth_light_favors_low_effort'])",
        params!(event_id, thread_id),
    )
    .await;

    // Deleting the referenced thread cascades its issue and event through the
    // archive triggers. The archived context row must survive with dead links cleared.
    exec(&conn, "DELETE FROM threads WHERE id = $1", params!(thread_id)).await;

    let archived = conn
        .query(
            "SELECT c.sc_thread_id, c.sc_issue_id, c.sc_issue_number \
             FROM public.reader_history_event_recommendation_contexts c \
             JOIN public.reader_history_events_archive e \
               ON e.history_record_id = c.history_record_id",
            params!(),
        )
        .await
        .unwrap();
    assert_eq!(
        archived.len(),
        1,
        "the deleted event's archived context row must remain"
    );
    let row = &archived[0];
    assert_eq!(
        row.get::<_, Option<i32>>(0),
        None,
        "sc_thread_id must be nulled in the archived context row"
    );
    assert_eq!(
        row.get::<_, Option<i32>>(1),
        None,
        "sc_issue_id must be nulled in the archived context row"
    );
    assert_eq!(
        row.get::<_, Option<String>>(2).as_deref(),
        Some("1"),
        "archived context must keep unrelated selected-candidate fields"
    );
}
