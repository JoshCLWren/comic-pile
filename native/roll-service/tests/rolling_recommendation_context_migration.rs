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

    // The delete trigger archives the event the way production does. The event
    // row no longer carries the context column, so the trigger payload has no
    // context and writes no typed row; the journal row still lands cleanly.
    conn.execute("DELETE FROM events WHERE id = $1", &[&event_id])
        .await
        .unwrap();

    let history_record_id: i64 = conn
        .query_one(
            "SELECT history_record_id \
             FROM reader_history_events_archive WHERE id = $1",
            &[&event_id],
        )
        .await
        .unwrap()
        .get(0);

    // The typed copy exists for this archived event, dual-written the way the
    // archive writer does it: the context row first, then the candidates in
    // queue-position order.
    conn.execute(
        "INSERT INTO public.reader_history_event_rolling_recommendation_contexts \
             (history_record_id, schema_version, algorithm_version, control_mode, \
              die_size, selected_queue_position, selected_index, selection_method, \
              session_timezone, local_hour, selected_thread_last_rating, \
              selected_thread_last_activity_at, effort_estimate) \
          VALUES ($1, 1, 'v1', 'contextual', 6, 2, 1, 'bandwidth', \
                  'America/New_York', 9, 4.5, '2026-01-01T12:00:00Z', 'light')",
        &[&history_record_id],
    )
    .await
    .unwrap();
    for (position, candidate_thread_id) in thread_ids.iter().enumerate() {
        conn.execute(
            "INSERT INTO public.reader_history_event_rolling_recommendation_context_candidates \
                 (history_record_id, position, candidate_thread_id) \
             VALUES ($1, $2, $3)",
            &[&history_record_id, &(position as i32), candidate_thread_id],
        )
        .await
        .unwrap();
    }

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

