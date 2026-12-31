#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #8272 release 1 of 2: recommendation context typed storage - basic backfill tests.
//!
//! Release 1 is additive only: typed tables exist, the legacy JSON columns
//! stay as the rollback copy, live writes dual-write typed rows, live/archive
//! reads prefer typed storage, and the backfill copies pre-existing JSON rows.
//! Dropping the JSON columns is release 2, after this is live.

use comicpile_roll_service::db;
use comicpile_roll_service::test_support;

#[tokio::test]
async fn release_one_backfills_live_rows_dual_writes_and_serves_same_explanation() {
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
               AND ((table_name = 'events' AND column_name = 'recommendation_context') \
                   OR (table_name = 'reader_history_events_archive' \
                       AND column_name = 'recommendation_context'))",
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
                 'event_recommendation_contexts', \
                 'event_recommendation_context_taste_bank_factors', \
                 'event_recommendation_context_affinity_notes', \
                 'reader_history_event_recommendation_contexts', \
                 'reader_history_event_recommendation_context_taste_bank_factors', \
                 'reader_history_event_recommendation_context_affinity_notes')",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(typed_tables, 6, "typed storage tables must exist");

    let user_id: i32 = conn
        .query_one(
            "INSERT INTO users (username, email, password_hash) \
             VALUES ('recommendation-context-reader', 'recommendation-context@example.com', 'hash') \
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
             VALUES ('Candidate Thread', 'comic', 3, 1, 'active', $1, now(), 3, 'in_progress', false) \
             RETURNING id",
            &[&user_id],
        )
        .await
        .unwrap()
        .get(0);

    let context = serde_json::json!({
        "bandwidth": "band_light",
        "intent": "intent_momentum",
        "taste_bank_factors": [
            {"code": "taste_high_affinity", "detail": "strong"},
            {"code": "taste_series_momentum", "detail": null}
        ],
        "primary_score": {"code": "score_recency_boost", "value": 0.91},
        "affinity_notes": ["taste_high_affinity", "taste_confirmed_creator"],
        "selection_method": "override"
    });
    let before = context.clone();

    // Simulate a pre-migration live row: JSON column populated, no typed copy.
    // Insert (trigger dual-writes), then remove typed rows to model a row that
    // existed before backfill/trigger.
    let legacy_event_id: i32 = conn
        .query_one(
            "INSERT INTO events (type, timestamp, user_id, thread_id, \
                 recommendation_context) \
             VALUES ('roll', now(), $1, $2, $3::text::json) RETURNING id",
            &[&user_id, &thread_id, &context.to_string()],
        )
        .await
        .unwrap()
        .get(0);
    conn.execute(
        "DELETE FROM event_recommendation_contexts WHERE event_id = $1",
        &[&legacy_event_id],
    )
    .await
    .unwrap();

    let missing_before_backfill: i64 = conn
        .query_one(
            "SELECT count(*) FROM events e \
             WHERE e.id = $1 \
               AND NOT EXISTS (SELECT 1 FROM event_recommendation_contexts t WHERE t.event_id = e.id)",
            &[&legacy_event_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        missing_before_backfill, 1,
        "pre-backfill simulation leaves a JSON-only live row"
    );

    // Run the same backfill the migration uses for live rows.
    conn.batch_execute(
        "INSERT INTO public.event_recommendation_contexts (
            event_id, bandwidth, intent, selection_method, primary_score_code, primary_score_value
        )
        SELECT
            e.id,
            (n.ctx ->> 'bandwidth'),
            (n.ctx ->> 'intent'),
            (n.ctx ->> 'selection_method'),
            (n.ctx -> 'primary_score') ->> 'code',
            CASE
                WHEN jsonb_typeof(n.ctx -> 'primary_score' -> 'value') = 'number'
                    THEN (n.ctx -> 'primary_score' ->> 'value')::double precision
                ELSE NULL
            END
        FROM public.events e
        CROSS JOIN LATERAL (
            SELECT CASE
                WHEN jsonb_typeof(e.recommendation_context::jsonb) = 'string'
                     AND left(ltrim((e.recommendation_context::jsonb) #>> '{}'), 1) = '{'
                    THEN ((e.recommendation_context::jsonb) #>> '{}')::jsonb
                ELSE e.recommendation_context::jsonb
            END AS ctx
        ) AS n
        WHERE e.recommendation_context IS NOT NULL
          AND jsonb_typeof(n.ctx) = 'object'
        ON CONFLICT (event_id) DO NOTHING;
        INSERT INTO public.event_recommendation_context_taste_bank_factors (
            event_id, position, code, detail
        )
        SELECT
            e.id,
            (cand.ordinality - 1)::integer,
            cand.value ->> 'code',
            cand.value ->> 'detail'
        FROM public.events e
        CROSS JOIN LATERAL (
            SELECT CASE
                WHEN jsonb_typeof(e.recommendation_context::jsonb) = 'string'
                     AND left(ltrim((e.recommendation_context::jsonb) #>> '{}'), 1) = '{'
                    THEN ((e.recommendation_context::jsonb) #>> '{}')::jsonb
                ELSE e.recommendation_context::jsonb
            END AS ctx
        ) AS n
        CROSS JOIN LATERAL jsonb_array_elements(n.ctx -> 'taste_bank_factors')
        WITH ORDINALITY AS cand(value, ordinality)
        WHERE e.recommendation_context IS NOT NULL
          AND jsonb_typeof(n.ctx) = 'object'
        ON CONFLICT (event_id, position) DO NOTHING;
        INSERT INTO public.event_recommendation_context_affinity_notes (
            event_id, position, note
        )
        SELECT
            e.id,
            (cand.ordinality - 1)::integer,
            cand.value #>> '{}'
        FROM public.events e
        CROSS JOIN LATERAL (
            SELECT CASE
                WHEN jsonb_typeof(e.recommendation_context::jsonb) = 'string'
                     AND left(ltrim((e.recommendation_context::jsonb) #>> '{}'), 1) = '{'
                    THEN ((e.recommendation_context::jsonb) #>> '{}')::jsonb
                ELSE e.recommendation_context::jsonb
            END AS ctx
        ) AS n
        CROSS JOIN LATERAL jsonb_array_elements(n.ctx -> 'affinity_notes')
        WITH ORDINALITY AS cand(value, ordinality)
        WHERE e.recommendation_context IS NOT NULL
          AND jsonb_typeof(n.ctx) = 'object'
          AND jsonb_typeof(cand.value) = 'string'
        ON CONFLICT (event_id, position) DO NOTHING;",
    )
    .await
    .unwrap();

    let backfilled: String = conn
        .query_one(
            "SELECT event_recommendation_context_json($1)::text",
            &[&legacy_event_id],
        )
        .await
        .unwrap()
        .get(0);
    let backfilled_value: serde_json::Value = serde_json::from_str(&backfilled).unwrap();
    assert_eq!(
        before, backfilled_value,
        "live backfill preserves the same explanation"
    );

    // Live write path: a new insert dual-writes typed rows via trigger.
    let live_event_id: i32 = conn
        .query_one(
            "INSERT INTO events (type, timestamp, user_id, thread_id, \
                 recommendation_context) \
             VALUES ('roll', now(), $1, $2, $3::text::json) RETURNING id",
            &[&user_id, &thread_id, &context.to_string()],
        )
        .await
        .unwrap()
        .get(0);

    let live_typed: i64 = conn
        .query_one(
            "SELECT count(*) FROM event_recommendation_contexts WHERE event_id = $1",
            &[&live_event_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(live_typed, 1, "live insert dual-writes typed context");

    let live_read: String = conn
        .query_one(
            "SELECT event_recommendation_context_json($1)::text",
            &[&live_event_id],
        )
        .await
        .unwrap()
        .get(0);
    let live_value: serde_json::Value = serde_json::from_str(&live_read).unwrap();
    assert_eq!(
        before, live_value,
        "live typed read preserves the same explanation"
    );

    // Archiving the event dual-writes the JSON copy and the typed copy.
    conn.execute("DELETE FROM events WHERE id = $1", &[&live_event_id])
        .await
        .unwrap();

    let archive = conn
        .query_one(
            "SELECT history_record_id, recommendation_context::text \
             FROM reader_history_events_archive WHERE id = $1",
            &[&live_event_id],
        )
        .await
        .unwrap();
    let history_record_id: i64 = archive.get(0);
    let archived_json: String = archive.get(1);
    let archived_context: serde_json::Value = serde_json::from_str(&archived_json).unwrap();
    assert_eq!(
        archived_context["bandwidth"], "band_light",
        "release 1 keeps the archived JSON copy populated"
    );

    let typed = conn
        .query_one(
            "SELECT bandwidth, intent, selection_method, primary_score_code, primary_score_value \
             FROM reader_history_event_recommendation_contexts \
             WHERE history_record_id = $1",
            &[&history_record_id],
        )
        .await
        .unwrap();
    assert_eq!(typed.get::<_, String>(0), "band_light");
    assert_eq!(typed.get::<_, String>(1), "intent_momentum");
    assert_eq!(typed.get::<_, String>(2), "override");
    assert_eq!(typed.get::<_, String>(3), "score_recency_boost");
    assert_eq!(typed.get::<_, Option<f64>>(4), Some(0.91));

    let factors: Vec<(String, Option<String>)> = conn
        .query(
            "SELECT code, detail \
             FROM reader_history_event_recommendation_context_taste_bank_factors \
             WHERE history_record_id = $1 ORDER BY position",
            &[&history_record_id],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| (row.get(0), row.get(1)))
        .collect();
    assert_eq!(
        factors,
        vec![
            ("taste_high_affinity".to_string(), Some("strong".to_string())),
            ("taste_series_momentum".to_string(), None),
        ],
        "taste bank factor order is preserved, absent detail stays NULL"
    );

    let notes: Vec<String> = conn
        .query(
            "SELECT note \
             FROM reader_history_event_recommendation_context_affinity_notes \
             WHERE history_record_id = $1 ORDER BY position",
            &[&history_record_id],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| row.get(0))
        .collect();
    assert_eq!(
        notes,
        vec![
            "taste_high_affinity".to_string(),
            "taste_confirmed_creator".to_string()
        ],
        "affinity note order is preserved"
    );

    let row_json: String = conn
        .query_one(
            "SELECT reader_history_events_row_json($1)::text",
            &[&history_record_id],
        )
        .await
        .unwrap()
        .get(0);
    let row: serde_json::Value = serde_json::from_str(&row_json).unwrap();
    let served = &row["recommendation_context"];
    assert_eq!(
        before, *served,
        "archive typed read preserves the same explanation"
    );

    // No stored value is without a typed copy (live + archive).
    let missing: i64 = conn
        .query_one(
            "SELECT \
               (SELECT count(*) FROM events e \
                WHERE e.recommendation_context IS NOT NULL \
                  AND jsonb_typeof(e.recommendation_context::jsonb) = 'object' \
                  AND NOT EXISTS (SELECT 1 FROM event_recommendation_contexts t \
                                  WHERE t.event_id = e.id)) \
              + (SELECT count(*) FROM reader_history_events_archive a \
                 WHERE a.recommendation_context IS NOT NULL \
                   AND jsonb_typeof(a.recommendation_context::jsonb) = 'object' \
                   AND NOT EXISTS ( \
                       SELECT 1 \
                       FROM reader_history_event_recommendation_contexts t \
                       WHERE t.history_record_id = a.history_record_id))",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(missing, 0, "every stored context has a typed copy");

    // Cascade deletes still archive cleanly: deleting the thread and then
    // the reader must not trip the journal writer's foreign keys.
    conn.execute("DELETE FROM threads WHERE id = $1", &[&thread_id])
        .await
        .unwrap();
    conn.execute("DELETE FROM users WHERE id = $1", &[&user_id])
        .await
        .unwrap();
}
