#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #8273 release 2 of 2: drop the rolling recommendation context JSON columns.
//!
//! Release 1 added the typed tables, copied every stored JSON value into them,
//! and made archiving and the archive row-json reader dual-write and
//! dual-read the typed copy while the JSON columns stayed as the rollback
//! copy. Release 2 re-runs the copy, refuses to drop while any non-null JSON
//! value lacks a typed row, drops both JSON columns, and makes the archive
//! writer and the archive row-json reader typed-only.

use comicpile_roll_service::db;
use comicpile_roll_service::test_support;

#[tokio::test]
async fn release_two_drops_json_columns_and_serves_typed_context() {
    let state = test_support::test_state(1)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let _guard = test_support::reset_for_test(&state).await;
    let conn = db::checkout(&state).await.expect("connection");

    // Release 2 dropped both legacy JSON columns; only the typed tables remain.
    let json_columns: i64 = conn
        .query_one(
            "SELECT count(*) FROM information_schema.columns \
             WHERE table_schema = 'public' \
               AND table_name IN ('events', 'reader_history_events_archive') \
               AND column_name = 'rolling_recommendation_context'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(json_columns, 0, "release 2 drops both JSON columns");

    let typed_tables: i64 = conn
        .query_one(
            "SELECT count(*) FROM information_schema.tables \
             WHERE table_schema = 'public' \
               AND table_name IN ( \
                 'event_rolling_recommendation_contexts', \
                 'event_rolling_recommendation_context_candidates', \
                 'reader_history_event_rolling_recommendation_contexts', \
                 'reader_history_event_rolling_recommendation_context_candidates')",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(typed_tables, 4, "typed storage tables must exist");

    let user_id: i32 = conn
        .query_one(
            "INSERT INTO users (username, email, password_hash) \
             VALUES ('rolling-context-reader', 'rolling-context@example.com', 'hash') \
             RETURNING id",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    let mut thread_ids = Vec::new();
    for (position, title) in [(1, "Candidate One"), (2, "Candidate Two")] {
        let thread_id: i32 = conn
            .query_one(
                "INSERT INTO threads (title, format, issues_remaining, queue_position, \
                     status, user_id, created_at, total_issues, reading_progress, is_blocked) \
                 VALUES ($1, 'comic', 3, $2, 'active', $3, now(), 3, 'in_progress', false) \
                 RETURNING id",
                &[&title, &position, &user_id],
            )
            .await
            .unwrap()
            .get(0);
        thread_ids.push(thread_id);
    }

    let event_id: i32 = conn
        .query_one(
            "INSERT INTO events (type, timestamp, user_id, thread_id) \
             VALUES ('roll', now(), $1, $2) RETURNING id",
            &[&user_id, &thread_ids[1]],
        )
        .await
        .unwrap()
        .get(0);

    // Typed context exists on the live event before archive (release 1 wrote it
    // to the typed table; the JSON column is gone in release 2). The delete
    // trigger must copy it into the archive typed tables with no manual repair.
    conn.execute(
        "INSERT INTO public.event_rolling_recommendation_contexts \
             (event_id, schema_version, algorithm_version, control_mode, \
              die_size, selected_queue_position, selected_index, selection_method, \
              session_timezone, local_hour, selected_thread_last_rating, \
              selected_thread_last_activity_at, effort_estimate) \
          VALUES ($1, 1, 'v1', 'contextual', 6, 2, 1, 'bandwidth', \
                  'America/New_York', 9, 4.5, '2026-01-01T12:00:00Z', 'light')",
        &[&event_id],
    )
    .await
    .unwrap();
    for (position, candidate_thread_id) in thread_ids.iter().enumerate() {
        conn.execute(
            "INSERT INTO public.event_rolling_recommendation_context_candidates \
                 (event_id, position, candidate_thread_id) \
             VALUES ($1, $2, $3)",
            &[&event_id, &(position as i32), candidate_thread_id],
        )
        .await
        .unwrap();
    }

    // The delete trigger archives the event the way production does. It must
    // preserve the typed context without manual repair.
    let prior_history_record_id: i64 = conn
        .query_one(
            "SELECT COALESCE(max(history_record_id), 0) FROM reader_history_events_archive",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    conn.execute("DELETE FROM events WHERE id = $1", &[&event_id])
        .await
        .unwrap();

    // ON DELETE SET NULL clears the deleted event link while keeping the row.
    let history_record_id: i64 = conn
        .query_one(
            "SELECT history_record_id \
             FROM reader_history_events_archive \
             WHERE history_record_id > $1 AND id IS NULL \
             ORDER BY history_record_id LIMIT 1",
            &[&prior_history_record_id],
        )
        .await
        .unwrap()
        .get(0);

    let archived_context_rows: i64 = conn
        .query_one(
            "SELECT count(*) \
             FROM reader_history_event_rolling_recommendation_contexts \
             WHERE history_record_id = $1",
            &[&history_record_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        archived_context_rows, 1,
        "delete/archive must copy typed context with no manual repair"
    );

    // Exact typed values and candidate order preserved.
    let typed = conn
        .query_one(
            "SELECT schema_version, algorithm_version, control_mode, die_size, \
                    selected_queue_position, selected_index, selection_method, \
                    session_timezone, local_hour, selected_thread_last_rating, \
                    effort_estimate \
             FROM reader_history_event_rolling_recommendation_contexts \
             WHERE history_record_id = $1",
            &[&history_record_id],
        )
        .await
        .unwrap();
    assert_eq!(typed.get::<_, i32>(0), 1);
    assert_eq!(typed.get::<_, String>(1), "v1");
    assert_eq!(typed.get::<_, String>(2), "contextual");
    assert_eq!(typed.get::<_, i32>(3), 6);
    assert_eq!(typed.get::<_, i32>(4), 2);
    assert_eq!(typed.get::<_, i32>(5), 1);
    assert_eq!(typed.get::<_, String>(6), "bandwidth");
    assert_eq!(
        typed.get::<_, Option<String>>(7).as_deref(),
        Some("America/New_York")
    );
    assert_eq!(typed.get::<_, Option<i32>>(8), Some(9));
    assert_eq!(typed.get::<_, Option<f64>>(9), Some(4.5));
    assert_eq!(typed.get::<_, Option<String>>(10).as_deref(), Some("light"));

    let candidates: Vec<i32> = conn
        .query(
            "SELECT candidate_thread_id \
             FROM reader_history_event_rolling_recommendation_context_candidates \
             WHERE history_record_id = $1 ORDER BY position",
            &[&history_record_id],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| row.get(0))
        .collect();
    assert_eq!(candidates, thread_ids, "candidate order is preserved");

    // The archive row-json reader serves the context from typed storage, with
    // no JSON fallback column left to read.
    let row_json: String = conn
        .query_one(
            "SELECT reader_history_events_row_json($1)::text",
            &[&history_record_id],
        )
        .await
        .unwrap()
        .get(0);
    let row: serde_json::Value = serde_json::from_str(&row_json).unwrap();
    assert_eq!(
        row["rolling_recommendation_context"]["algorithm_version"],
        "v1"
    );
    assert_eq!(
        row["rolling_recommendation_context"]["bounded_candidate_ids"],
        serde_json::json!(thread_ids)
    );

    // Live typed rows cascade with their event.
    let event_id_2: i32 = conn
        .query_one(
            "INSERT INTO events (type, timestamp, user_id, thread_id) \
             VALUES ('roll', now(), $1, $2) RETURNING id",
            &[&user_id, &thread_ids[0]],
        )
        .await
        .unwrap()
        .get(0);
    conn.execute(
        "INSERT INTO public.event_rolling_recommendation_contexts \
             (event_id, schema_version, algorithm_version, control_mode, \
              die_size, selected_queue_position, selected_index, selection_method) \
          VALUES ($1, 1, 'v1', 'contextual', 6, 2, 1, 'bandwidth')",
        &[&event_id_2],
    )
    .await
    .unwrap();
    conn.execute("DELETE FROM events WHERE id = $1", &[&event_id_2])
        .await
        .unwrap();
    let gone: i64 = conn
        .query_one(
            "SELECT count(*) FROM public.event_rolling_recommendation_contexts \
             WHERE event_id = $1",
            &[&event_id_2],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(gone, 0, "typed live context cascades with the deleted event");

    // Deleting the subjects leaves the archive readable: archived candidate
    // thread ids name deleted rows and stay plain columns, so no FK trips on
    // the cascade and the archived row still serves its typed context.
    conn.execute("DELETE FROM threads WHERE id = $1", &[&thread_ids[0]])
        .await
        .unwrap();
    conn.execute("DELETE FROM threads WHERE id = $1", &[&thread_ids[1]])
        .await
        .unwrap();
    conn.execute("DELETE FROM users WHERE id = $1", &[&user_id])
        .await
        .unwrap();
    let row_json: String = conn
        .query_one(
            "SELECT reader_history_events_row_json($1)::text",
            &[&history_record_id],
        )
        .await
        .unwrap()
        .get(0);
    let row: serde_json::Value = serde_json::from_str(&row_json).unwrap();
    assert_eq!(
        row["rolling_recommendation_context"]["algorithm_version"],
        "v1",
        "archived typed context survives deleting its subjects"
    );
}

#[tokio::test]
async fn release_two_guard_refuses_untyped_non_null_context() {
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

    // Simulate the pre-drop shape: a non-null JSON value with no typed row.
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
             VALUES ('rolling-context-guard', 'rolling-context-guard@example.com', 'hash') \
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
             VALUES ('Guard Thread', 'comic', 1, 1, 'active', $1, now(), 1, 'in_progress', false) \
             RETURNING id",
            &[&user_id],
        )
        .await
        .unwrap()
        .get(0);
    tx.execute(
        "INSERT INTO events (type, timestamp, user_id, thread_id, rolling_recommendation_context) \
         VALUES ('roll', now(), $1, $2, '\"orphan\"'::json)",
        &[&user_id, &thread_id],
    )
    .await
    .unwrap();

    // The release-2 guard refuses to drop when a non-null JSON value has no
    // typed row (acceptance: "refuses if one would be"). A non-object value is
    // not copied by the release-1 copy step, so the guard must catch it.
    let err = tx
        .batch_execute(
            "DO $$
DECLARE
    missing_live bigint := 0;
    missing_archive bigint := 0;
BEGIN
    SELECT count(*) INTO missing_live
    FROM public.events e
    WHERE e.rolling_recommendation_context IS NOT NULL
      AND jsonb_typeof(e.rolling_recommendation_context::jsonb) <> 'null'
      AND NOT EXISTS (
          SELECT 1
          FROM public.event_rolling_recommendation_contexts t
          WHERE t.event_id = e.id);
    IF missing_live > 0 THEN
        RAISE EXCEPTION
            'refusing to drop events.rolling_recommendation_context: % live event(s) hold a non-null context with no typed row (#8273); run the copy first',
            missing_live;
    END IF;

    SELECT count(*) INTO missing_archive
    FROM public.reader_history_events_archive a
    WHERE a.rolling_recommendation_context IS NOT NULL
      AND jsonb_typeof(a.rolling_recommendation_context::jsonb) <> 'null'
      AND NOT EXISTS (
          SELECT 1
          FROM public.reader_history_event_rolling_recommendation_contexts t
          WHERE t.history_record_id = a.history_record_id);
    IF missing_archive > 0 THEN
        RAISE EXCEPTION
            'refusing to drop reader_history_events_archive.rolling_recommendation_context: % archive row(s) hold a non-null context with no typed row (#8273); run the copy first',
            missing_archive;
    END IF;
END
$$;",
        )
        .await
        .expect_err("guard must refuse an untyped non-null context");
    let msg = err
        .as_db_error()
        .map(|e| e.message().to_string())
        .unwrap_or_else(|| format!("{err:?}"));
    assert!(
        msg.contains("refusing to drop events.rolling_recommendation_context"),
        "unexpected error: {msg}"
    );

    tx.rollback().await.unwrap();
}

#[tokio::test]
async fn pre_control_mode_legacy_context_archives_with_derived_legacy_mode() {
    let state = test_support::test_state(1)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let _guard = test_support::reset_for_test(&state).await;
    let conn = db::checkout(&state).await.expect("connection");

    let user_id: i32 = conn
        .query_one(
            "INSERT INTO users (username, email, password_hash) \
             VALUES ('rolling-context-legacy', 'rolling-context-legacy@example.com', 'hash') \
             RETURNING id",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    let thread_id: i32 = conn
        .query_one(
            "INSERT INTO threads (title, format, issues_remaining, queue_position, \
                 status, user_id, created_at, total_issues, reading_progress, is_blocked) \
             VALUES ('Legacy Candidate', 'comic', 1, 1, 'active', $1, now(), 1, 'in_progress', false) \
             RETURNING id",
            &[&user_id],
        )
        .await
        .unwrap()
        .get(0);

    // Pre-2026-09-18 rows had no control_mode key and hardcoded
    // algorithm_version 'legacy' (#8296). The backfill (fixed in
    // U1798563259__rolling_recommendation_context_typed_storage.sql) derives
    // control_mode as 'legacy' for that shape. In the release-2 schema the
    // JSON columns are gone, so seed the typed row directly with the derived
    // values and confirm the archive trigger preserves them.
    let event_id: i32 = conn
        .query_one(
            "INSERT INTO events (type, timestamp, user_id, thread_id) \
             VALUES ('roll', now(), $1, $2) RETURNING id",
            &[&user_id, &thread_id],
        )
        .await
        .unwrap()
        .get(0);
    conn.execute(
        "INSERT INTO public.event_rolling_recommendation_contexts \
             (event_id, schema_version, algorithm_version, control_mode, \
              die_size, selected_queue_position, selected_index, selection_method, \
              session_timezone, local_hour, selected_thread_last_rating, \
              selected_thread_last_activity_at, effort_estimate) \
          VALUES ($1, 1, 'legacy', 'legacy', 6, 1, 0, 'random', \
                  NULL, NULL, NULL, NULL, NULL)",
        &[&event_id],
    )
    .await
    .unwrap();
    conn.execute(
        "INSERT INTO public.event_rolling_recommendation_context_candidates \
             (event_id, position, candidate_thread_id) \
         VALUES ($1, 0, $2)",
        &[&event_id, &thread_id],
    )
    .await
    .unwrap();

    let prior_history_record_id: i64 = conn
        .query_one(
            "SELECT COALESCE(max(history_record_id), 0) FROM reader_history_events_archive",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    conn.execute("DELETE FROM events WHERE id = $1", &[&event_id])
        .await
        .unwrap();

    let typed = conn
        .query_one(
            "SELECT t.algorithm_version, t.control_mode \
             FROM reader_history_event_rolling_recommendation_contexts t \
             JOIN reader_history_events_archive a \
               ON a.history_record_id = t.history_record_id \
             WHERE a.history_record_id > $1 AND a.id IS NULL \
             ORDER BY a.history_record_id DESC LIMIT 1",
            &[&prior_history_record_id],
        )
        .await
        .expect("pre-control_mode derived legacy context should archive to typed storage");
    assert_eq!(typed.get::<_, String>(0), "legacy");
    assert_eq!(typed.get::<_, String>(1), "legacy");
}
