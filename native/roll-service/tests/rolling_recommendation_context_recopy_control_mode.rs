#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #8305 deploy-fix regression: release 2's re-copy
//! (U1798590683__drop_rolling_recommendation_context_json_columns.sql) crashed in
//! production deploy run 52884074784 with SQLSTATE 23502 because it projected
//! `control_mode` straight from the JSON. Rows written before 2026-09-18 have
//! no `control_mode` key; release 1 derives it from `algorithm_version`, so the
//! re-copy must derive it the same way instead of inserting NULL.
//!
//! The test replays the migration's re-copy statements against the pre-release-2
//! column shape, then archives the migrated event so the release-2 archive
//! writer is covered for the same shape.

use comicpile_roll_service::db;
use comicpile_roll_service::test_support;

const RELEASE_TWO_SQL: &str = include_str!(
    "../../migrate/migrations/U1798590683__drop_rolling_recommendation_context_json_columns.sql"
);

fn live_recopy_sql() -> String {
    let candidates = extract_block(
        RELEASE_TWO_SQL,
        "INSERT INTO public.event_rolling_recommendation_context_candidates (",
        "ON CONFLICT (event_id, position) DO NOTHING;",
    );
    format!("{LIVE_CONTEXT_SQL}\n{candidates}")
}

/// The release-2 live re-copy of the context row itself.
const LIVE_CONTEXT_SQL: &str = "\
INSERT INTO public.event_rolling_recommendation_contexts (
        event_id, schema_version, algorithm_version, control_mode, die_size,
        selected_queue_position, selected_index, selection_method,
        session_timezone, local_hour, selected_thread_last_rating,
        selected_thread_last_activity_at, effort_estimate
)
    SELECT
        e.id,
        ((e.rolling_recommendation_context::jsonb) ->> 'schema_version')::integer,
        (e.rolling_recommendation_context::jsonb) ->> 'algorithm_version',
        -- Release 1 derivation; never NULL for a shape release 1 accepted.
        COALESCE(
            NULLIF((e.rolling_recommendation_context::jsonb) ->> 'control_mode', ''),
            CASE WHEN (e.rolling_recommendation_context::jsonb) ->> 'algorithm_version' = 'legacy'
                 THEN 'legacy' ELSE 'contextual' END
        ),
        ((e.rolling_recommendation_context::jsonb) ->> 'die_size')::integer,
        ((e.rolling_recommendation_context::jsonb) ->> 'selected_queue_position')::integer,
        ((e.rolling_recommendation_context::jsonb) ->> 'selected_index')::integer,
        (e.rolling_recommendation_context::jsonb) ->> 'selection_method',
        NULLIF((e.rolling_recommendation_context::jsonb) ->> 'session_timezone', ''),
        CASE
            WHEN (e.rolling_recommendation_context::jsonb) ? 'local_hour'
                 AND jsonb_typeof((e.rolling_recommendation_context::jsonb) -> 'local_hour') = 'number'
                THEN ((e.rolling_recommendation_context::jsonb) ->> 'local_hour')::integer
            ELSE NULL
        END,
        CASE
            WHEN (e.rolling_recommendation_context::jsonb) ? 'selected_thread_last_rating'
                 AND jsonb_typeof((e.rolling_recommendation_context::jsonb) -> 'selected_thread_last_rating') = 'number'
                THEN ((e.rolling_recommendation_context::jsonb) ->> 'selected_thread_last_rating')::double precision
            ELSE NULL
        END,
        CASE
            WHEN (e.rolling_recommendation_context::jsonb) ? 'selected_thread_last_activity_at'
                 AND jsonb_typeof((e.rolling_recommendation_context::jsonb) -> 'selected_thread_last_activity_at') = 'string'
                 AND ((e.rolling_recommendation_context::jsonb) ->> 'selected_thread_last_activity_at') <> ''
                THEN ((e.rolling_recommendation_context::jsonb) ->> 'selected_thread_last_activity_at')::timestamptz
            ELSE NULL
        END,
        CASE
            WHEN (e.rolling_recommendation_context::jsonb) ? 'effort_estimate'
                 AND jsonb_typeof((e.rolling_recommendation_context::jsonb) -> 'effort_estimate') = 'string'
                THEN (e.rolling_recommendation_context::jsonb) ->> 'effort_estimate'
            ELSE NULL
        END
    FROM public.events e
    WHERE e.rolling_recommendation_context IS NOT NULL
      AND jsonb_typeof(e.rolling_recommendation_context::jsonb) = 'object'
    ON CONFLICT (event_id) DO NOTHING;
";

fn archive_recopy_sql() -> String {
    extract_block(
        RELEASE_TWO_SQL,
        "INSERT INTO public.reader_history_event_rolling_recommendation_contexts (",
        "ON CONFLICT (history_record_id) DO NOTHING;",
    )
}

fn archive_recopy_candidates_sql() -> String {
    extract_block(
        RELEASE_TWO_SQL,
        "INSERT INTO public.reader_history_event_rolling_recommendation_context_candidates (",
        "ON CONFLICT (history_record_id, position) DO NOTHING;",
    )
}

/// Slice one statement out of the migration so the test runs the shipped SQL
/// rather than a copy of it.
fn extract_block(sql: &str, start_marker: &str, end_marker: &str) -> String {
    let start = sql.find(start_marker).expect("statement start in migration");
    let rest = &sql[start..];
    let end = rest.find(end_marker).expect("statement end in migration");
    rest[..end + end_marker.len()].to_string()
}

fn pre_control_mode_context(candidate_thread_id: i32) -> serde_json::Value {
    // The failing production row: legacy algorithm, no control_mode key, and
    // the optional fields the release-1 copy preserves.
    serde_json::json!({
        "schema_version": 1,
        "algorithm_version": "legacy",
        "die_size": 8,
        "selected_queue_position": 1,
        "bounded_candidate_ids": [candidate_thread_id],
        "selected_index": 0,
        "selection_method": "momentum",
        "session_timezone": "America/Chicago",
        "local_hour": 22,
        "selected_thread_last_rating": 3.5,
        "selected_thread_last_activity_at": "2026-08-27T12:55:57.371149+00",
        "effort_estimate": "light"
    })
}

#[tokio::test]
async fn release_two_recopy_derives_control_mode_for_pre_control_mode_rows() {
    let state = test_support::test_state(1)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let _guard = test_support::reset_for_test(&state).await;
    let pool_conn = db::checkout(&state).await.expect("connection");
    let db_name: String = pool_conn
        .query_one("SELECT current_database()", &[])
        .await
        .unwrap()
        .get(0);
    drop(pool_conn);

    let base_url = std::env::var("RUST_ROLL_TEST_DATABASE_URL")
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let base = base_url
        .rsplit_once('/')
        .map(|(prefix, _)| prefix.to_string())
        .unwrap_or(base_url);
    let admin_url = format!("{base}/{db_name}");
    let (mut client, connection) = tokio_postgres::connect(&admin_url, tokio_postgres::NoTls)
        .await
        .expect("connect admin");
    tokio::spawn(async move {
        let _ = connection.await;
    });

    let tx = client.transaction().await.expect("tx");

    // Pre-release-2 shape: both JSON columns exist again.
    tx.execute(
        "ALTER TABLE public.events ADD COLUMN rolling_recommendation_context json",
        &[],
    )
    .await
    .unwrap();
    tx.execute(
        "ALTER TABLE public.reader_history_events_archive ADD COLUMN rolling_recommendation_context json",
        &[],
    )
    .await
    .unwrap();

    let user_id: i32 = tx
        .query_one(
            "INSERT INTO users (username, email, password_hash) \
             VALUES ('rolling-recopied-mode', 'rolling-recopied-mode@example.com', 'hash') \
             RETURNING id",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    let thread_id: i32 = tx
        .query_one(
            "INSERT INTO threads (title, format, issues_remaining, queue_position, \
                 status, user_id, created_at, total_issues, reading_progress, is_blocked) \
             VALUES ('Pre Control Mode Candidate', 'comic', 3, 1, 'active', $1, now(), 3, 'in_progress', false) \
             RETURNING id",
            &[&user_id],
        )
        .await
        .unwrap()
        .get(0);

    let event_id: i32 = tx
        .query_one(
            "INSERT INTO events (type, timestamp, user_id, thread_id, rolling_recommendation_context) \
             VALUES ('roll', now(), $1, $2, $3) RETURNING id",
            &[&user_id, &thread_id, &pre_control_mode_context(thread_id)],
        )
        .await
        .unwrap()
        .get(0);

    let history_record_id: i64 = tx
        .query_one(
            "INSERT INTO reader_history_records (source_table, source_id, operation, reason) \
             VALUES ('events', 900001, 'delete', 'rolling-recopy-regression') RETURNING id",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    tx.execute(
        "INSERT INTO reader_history_events_archive \
             (history_record_id, reason, archived_at, id, type, timestamp, rolling_recommendation_context) \
         VALUES ($1, 'rolling-recopy-regression', now(), 900001, 'roll', now(), $2)",
        &[&history_record_id, &pre_control_mode_context(thread_id)],
    )
    .await
    .unwrap();

    // The shipped release-2 re-copy must not fail on the missing key, and must
    // derive the same typed values release 1 derives.
    tx.batch_execute(&live_recopy_sql()).await.unwrap();
    tx.batch_execute(&archive_recopy_sql()).await.unwrap();
    tx.batch_execute(&archive_recopy_candidates_sql())
        .await
        .unwrap();

    let typed = tx
        .query_one(
            "SELECT algorithm_version, control_mode, die_size, selected_queue_position, \
                    selected_index, selection_method, session_timezone, local_hour, \
                    selected_thread_last_rating, effort_estimate \
             FROM public.event_rolling_recommendation_contexts WHERE event_id = $1",
            &[&event_id],
        )
        .await
        .expect("release-2 re-copy must insert the pre-control_mode row");
    assert_eq!(typed.get::<_, String>(0), "legacy");
    assert_eq!(
        typed.get::<_, String>(1),
        "legacy",
        "control_mode is derived from algorithm_version 'legacy'"
    );
    assert_eq!(typed.get::<_, i32>(2), 8);
    assert_eq!(typed.get::<_, i32>(3), 1);
    assert_eq!(typed.get::<_, i32>(4), 0);
    assert_eq!(typed.get::<_, String>(5), "momentum");
    assert_eq!(
        typed.get::<_, Option<String>>(6).as_deref(),
        Some("America/Chicago")
    );
    assert_eq!(typed.get::<_, Option<i32>>(7), Some(22));
    assert_eq!(typed.get::<_, Option<f64>>(8), Some(3.5));
    assert_eq!(typed.get::<_, Option<String>>(9).as_deref(), Some("light"));

    let candidates: Vec<i32> = tx
        .query(
            "SELECT candidate_thread_id FROM public.event_rolling_recommendation_context_candidates \
             WHERE event_id = $1 ORDER BY position",
            &[&event_id],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| row.get(0))
        .collect();
    assert_eq!(candidates, vec![thread_id]);

    let archived = tx
        .query_one(
            "SELECT algorithm_version, control_mode, die_size, selection_method \
             FROM public.reader_history_event_rolling_recommendation_contexts \
             WHERE history_record_id = $1",
            &[&history_record_id],
        )
        .await
        .expect("release-2 re-copy must insert the pre-control_mode archive row");
    assert_eq!(archived.get::<_, String>(0), "legacy");
    assert_eq!(archived.get::<_, String>(1), "legacy");
    assert_eq!(archived.get::<_, i32>(2), 8);
    assert_eq!(archived.get::<_, String>(3), "momentum");

    tx.rollback().await.unwrap();
}
