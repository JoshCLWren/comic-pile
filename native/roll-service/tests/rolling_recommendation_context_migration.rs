#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #8273 release 1 of 2: rolling recommendation context typed storage.
//!
//! Release 1 is additive only: typed tables exist, the legacy JSON columns
//! stay as the rollback copy, archiving an event dual-writes both copies,
//! and the archive row-json reader prefers the typed copy. Dropping the
//! JSON columns is release 2, after this is live.

use comicpile_roll_service::db;
use comicpile_roll_service::test_support;

#[tokio::test]
async fn release_one_keeps_json_columns_and_dual_writes_typed_archive_context() {
    let state = test_support::test_state(1)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let _guard = test_support::reset_for_test(&state).await;
    let conn = db::checkout(&state).await.expect("connection");

    // Release 1 must not drop the legacy JSON columns.
    let json_columns: i64 = conn
        .query_one(
            "SELECT count(*) FROM information_schema.columns \
             WHERE table_schema = 'public' \
               AND ((table_name = 'events' AND column_name = 'rolling_recommendation_context') \
                 OR (table_name = 'reader_history_events_archive' \
                     AND column_name = 'rolling_recommendation_context'))",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(json_columns, 2, "release 1 keeps both JSON columns");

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

    let context = serde_json::json!({
        "schema_version": 1,
        "algorithm_version": "v1",
        "control_mode": "contextual",
        "die_size": 6,
        "selected_queue_position": 2,
        "bounded_candidate_ids": thread_ids,
        "selected_index": 1,
        "selection_method": "bandwidth",
        "session_timezone": "America/New_York",
        "local_hour": 9,
        "selected_thread_last_rating": 4.5,
        "selected_thread_last_activity_at": "2026-01-01T12:00:00Z",
        "effort_estimate": "light"
    });
    let event_id: i32 = conn
        .query_one(
            "INSERT INTO events (type, timestamp, user_id, thread_id, \
                 rolling_recommendation_context) \
             VALUES ('roll', now(), $1, $2, $3::text::json) RETURNING id",
            &[&user_id, &thread_ids[1], &context.to_string()],
        )
        .await
        .unwrap()
        .get(0);

    // Archiving the event dual-writes the JSON copy and the typed copy.
    conn.execute("DELETE FROM events WHERE id = $1", &[&event_id])
        .await
        .unwrap();

    let archive = conn
        .query_one(
            "SELECT history_record_id, rolling_recommendation_context::text \
             FROM reader_history_events_archive WHERE id = $1",
            &[&event_id],
        )
        .await
        .unwrap();
    let history_record_id: i64 = archive.get(0);
    let archived_json: String = archive.get(1);
    let archived_context: serde_json::Value = serde_json::from_str(&archived_json).unwrap();
    assert_eq!(
        archived_context["algorithm_version"], "v1",
        "release 1 keeps the archived JSON copy populated"
    );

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

    // The archive reader serves the context from typed storage.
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

    // No stored value is without a typed copy: the invariant release 2's
    // drop guard will refuse on.
    let missing: i64 = conn
        .query_one(
            "SELECT \
               (SELECT count(*) FROM events e \
                WHERE e.rolling_recommendation_context IS NOT NULL \
                  AND jsonb_typeof(e.rolling_recommendation_context::jsonb) = 'object' \
                  AND NOT EXISTS (SELECT 1 FROM event_rolling_recommendation_contexts t \
                                  WHERE t.event_id = e.id)) \
             + (SELECT count(*) FROM reader_history_events_archive a \
                WHERE a.rolling_recommendation_context IS NOT NULL \
                  AND jsonb_typeof(a.rolling_recommendation_context::jsonb) = 'object' \
                  AND NOT EXISTS ( \
                      SELECT 1 \
                      FROM reader_history_event_rolling_recommendation_contexts t \
                      WHERE t.history_record_id = a.history_record_id))",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(missing, 0, "every stored context has a typed copy");

    // Cascade deletes still archive cleanly: deleting the thread and then
    // the reader must not trip the journal writer's foreign keys.
    conn.execute(
        "INSERT INTO issues (thread_id, issue_number, status, created_at, position) \
         VALUES ($1, '1', 'unread', now(), 1)",
        &[&thread_ids[0]],
    )
    .await
    .unwrap();
    conn.execute(
        "INSERT INTO events (type, timestamp, user_id, thread_id) \
         VALUES ('issue_read', now(), $1, $2)",
        &[&user_id, &thread_ids[0]],
    )
    .await
    .unwrap();
    conn.execute("DELETE FROM threads WHERE id = $1", &[&thread_ids[0]])
        .await
        .unwrap();
    conn.execute("DELETE FROM threads WHERE id = $1", &[&thread_ids[1]])
        .await
        .unwrap();
    conn.execute("DELETE FROM users WHERE id = $1", &[&user_id])
        .await
        .unwrap();
}

#[tokio::test]
async fn release_one_backfill_accepts_double_encoded_live_context() {
    let state = test_support::test_state(1)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let _guard = test_support::reset_for_test(&state).await;
    let conn = db::checkout(&state).await.expect("connection");

    let user_id: i32 = conn
        .query_one(
            "INSERT INTO users (username, email, password_hash) \
             VALUES ('rolling-context-double', 'rolling-context-double@example.com', 'hash') \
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
             VALUES ('Double Encoded', 'comic', 1, 1, 'active', $1, now(), 1, 'in_progress', false) \
             RETURNING id",
            &[&user_id],
        )
        .await
        .unwrap()
        .get(0);

    let context = serde_json::json!({
        "schema_version": 1,
        "algorithm_version": "v1",
        "control_mode": "contextual",
        "die_size": 6,
        "selected_queue_position": 1,
        "bounded_candidate_ids": [thread_id],
        "selected_index": 0,
        "selection_method": "bandwidth",
        "session_timezone": "UTC",
        "local_hour": 12,
        "selected_thread_last_rating": null,
        "selected_thread_last_activity_at": null,
        "effort_estimate": null
    });
    // Historical writers sometimes stored the JSON object as a JSON string
    // value (double-encoded). The migration must accept and preserve it.
    let double_encoded = serde_json::to_string(&context.to_string()).unwrap();
    let event_id: i32 = conn
        .query_one(
            "INSERT INTO events (type, timestamp, user_id, thread_id, \
                 rolling_recommendation_context) \
             VALUES ('roll', now(), $1, $2, $3::text::json) RETURNING id",
            &[&user_id, &thread_id, &double_encoded],
        )
        .await
        .unwrap()
        .get(0);

    // Run the fixed backfill normalization+copy (same pattern as the migration)
    // for this row. The migration is idempotent and already applied; this proves
    // the normalization accepts the double-encoded shape it previously rejected.
    conn.batch_execute(
        "INSERT INTO public.event_rolling_recommendation_contexts ( \
            event_id, schema_version, algorithm_version, control_mode, die_size, \
            selected_queue_position, selected_index, selection_method, \
            session_timezone, local_hour, selected_thread_last_rating, \
            selected_thread_last_activity_at, effort_estimate \
         ) \
         SELECT e.id, (n.ctx ->> 'schema_version')::integer, n.ctx ->> 'algorithm_version', \
                n.ctx ->> 'control_mode', (n.ctx ->> 'die_size')::integer, \
                (n.ctx ->> 'selected_queue_position')::integer, (n.ctx ->> 'selected_index')::integer, \
                n.ctx ->> 'selection_method', NULLIF(n.ctx ->> 'session_timezone', ''), \
                CASE WHEN (n.ctx ? 'local_hour') AND jsonb_typeof(n.ctx -> 'local_hour') = 'number' \
                     THEN (n.ctx ->> 'local_hour')::integer ELSE NULL END, \
                CASE WHEN (n.ctx ? 'selected_thread_last_rating') AND jsonb_typeof(n.ctx -> 'selected_thread_last_rating') = 'number' \
                     THEN (n.ctx ->> 'selected_thread_last_rating')::double precision ELSE NULL END, \
                CASE WHEN (n.ctx ? 'selected_thread_last_activity_at') AND jsonb_typeof(n.ctx -> 'selected_thread_last_activity_at') = 'string' \
                     AND (n.ctx ->> 'selected_thread_last_activity_at') <> '' \
                     THEN (n.ctx ->> 'selected_thread_last_activity_at')::timestamptz ELSE NULL END, \
                CASE WHEN (n.ctx ? 'effort_estimate') AND jsonb_typeof(n.ctx -> 'effort_estimate') = 'string' \
                     THEN n.ctx ->> 'effort_estimate' ELSE NULL END \
         FROM public.events e \
         CROSS JOIN LATERAL ( \
             SELECT CASE \
                 WHEN jsonb_typeof(e.rolling_recommendation_context::jsonb) = 'string' \
                      AND left(ltrim((e.rolling_recommendation_context::jsonb) #>> '{}'), 1) = '{' \
                   THEN ((e.rolling_recommendation_context::jsonb) #>> '{}')::jsonb \
                 ELSE e.rolling_recommendation_context::jsonb \
             END AS ctx \
         ) AS n \
         WHERE e.id = $id AND e.rolling_recommendation_context IS NOT NULL AND jsonb_typeof(n.ctx) = 'object' \
         ON CONFLICT (event_id) DO NOTHING; \
         INSERT INTO public.event_rolling_recommendation_context_candidates (event_id, position, candidate_thread_id) \
         SELECT e.id, (cand.ordinality - 1)::integer, (cand.value #>> '{}')::integer \
         FROM public.events e \
         CROSS JOIN LATERAL ( \
             SELECT CASE \
                 WHEN jsonb_typeof(e.rolling_recommendation_context::jsonb) = 'string' \
                      AND left(ltrim((e.rolling_recommendation_context::jsonb) #>> '{}'), 1) = '{' \
                   THEN ((e.rolling_recommendation_context::jsonb) #>> '{}')::jsonb \
                 ELSE e.rolling_recommendation_context::jsonb \
             END AS ctx \
         ) AS n \
         CROSS JOIN LATERAL jsonb_array_elements( \
             CASE WHEN jsonb_typeof(n.ctx -> 'bounded_candidate_ids') = 'array' THEN n.ctx -> 'bounded_candidate_ids' ELSE '[]'::jsonb END \
         ) WITH ORDINALITY AS cand(value, ordinality) \
         WHERE e.id = $id AND e.rolling_recommendation_context IS NOT NULL AND jsonb_typeof(n.ctx) = 'object' \
         ON CONFLICT (event_id, position) DO NOTHING;"
            .replace("$id", &event_id.to_string())
            .as_str(),
    )
    .await
    .expect("normalized backfill should copy double-encoded context");

    let typed = conn
        .query_one(
            "SELECT algorithm_version, control_mode, selected_queue_position \
             FROM event_rolling_recommendation_contexts WHERE event_id = $1",
            &[&event_id],
        )
        .await
        .expect("double-encoded row should be copied to typed storage");
    assert_eq!(typed.get::<_, String>(0), "v1");
    assert_eq!(typed.get::<_, String>(1), "contextual");
    assert_eq!(typed.get::<_, i32>(2), 1);

    let candidate: i32 = conn
        .query_one(
            "SELECT candidate_thread_id \
             FROM event_rolling_recommendation_context_candidates WHERE event_id = $1",
            &[&event_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(candidate, thread_id);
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

    // Exact shape the retired writer stored before 2026-09-18: no
    // control_mode key, algorithm_version hardcoded to 'legacy'. The
    // production backfill refused 145 such live rows (#8296).
    let context = serde_json::json!({
        "schema_version": 1,
        "algorithm_version": "legacy",
        "die_size": 6,
        "selected_queue_position": 1,
        "bounded_candidate_ids": [thread_id],
        "selected_index": 0,
        "selection_method": "random",
        "session_timezone": null,
        "local_hour": null,
        "selected_thread_last_rating": null,
        "selected_thread_last_activity_at": null,
        "effort_estimate": null
    });
    let event_id: i32 = conn
        .query_one(
            "INSERT INTO events (type, timestamp, user_id, thread_id, \
                 rolling_recommendation_context) \
             VALUES ('roll', now(), $1, $2, $3::text::json) RETURNING id",
            &[&user_id, &thread_id, &context.to_string()],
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
             WHERE a.id = $1",
            &[&event_id],
        )
        .await
        .expect("pre-control_mode context should dual-write to typed storage");
    assert_eq!(typed.get::<_, String>(0), "legacy");
    assert_eq!(typed.get::<_, String>(1), "legacy");
}
