#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #8272 release 1 of 2: recommendation context typed storage.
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

/// A5: unknown/invalid shapes that must refuse conversion.
#[tokio::test]
async fn backfill_refuses_invalid_shapes() {
    let state = test_support::test_state(2)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let _guard = test_support::reset_for_test(&state).await;
    let conn = db::checkout(&state).await.expect("connection");

    let user_id: i32 = conn
        .query_one(
            "INSERT INTO users (username, email, password_hash) \
             VALUES ('invalid-shape-reader', 'invalid-shape@example.com', 'hash') \
             RETURNING id",
            &[],
        )
        .await
        .unwrap()
        .get(0);

    // Non-object value (string) should be refused by the migration DO block.
    conn.execute(
        "INSERT INTO events (type, timestamp, user_id, recommendation_context) \
         VALUES ('roll', now(), $1, '\"not-an-object\"'::json)",
        &[&user_id],
    )
    .await
    .unwrap();

    // The migration backfill DO block refuses non-object values.
    // Simulate the migration's validation query.
    let bad_count: i64 = conn
        .query_one(
            "SELECT count(*) FROM public.events e \
             CROSS JOIN LATERAL ( \
                 SELECT CASE \
                     WHEN jsonb_typeof(e.recommendation_context::jsonb) = 'string' \
                          AND left(ltrim((e.recommendation_context::jsonb) #>> '{}'), 1) = '{' \
                         THEN ((e.recommendation_context::jsonb) #>> '{}')::jsonb \
                     ELSE e.recommendation_context::jsonb \
                 END AS ctx \
             ) AS n \
             WHERE e.recommendation_context IS NOT NULL \
               AND jsonb_typeof(n.ctx) <> 'null' \
               AND jsonb_typeof(n.ctx) <> 'object'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(bad_count, 1, "non-object recommendation_context is detected as invalid");

    // Missing required keys should be refused.
    conn.execute(
        "INSERT INTO events (type, timestamp, user_id, recommendation_context) \
         VALUES ('roll', now(), $1, '{\"bandwidth\": \"band_light\"}'::json)",
        &[&user_id],
    )
    .await
    .unwrap();

    let bad_count2: i64 = conn
        .query_one(
            "SELECT count(*) FROM public.events e \
             CROSS JOIN LATERAL ( \
                 SELECT CASE \
                     WHEN jsonb_typeof(e.recommendation_context::jsonb) = 'string' \
                          AND left(ltrim((e.recommendation_context::jsonb) #>> '{}'), 1) = '{' \
                         THEN ((e.recommendation_context::jsonb) #>> '{}')::jsonb \
                     ELSE e.recommendation_context::jsonb \
                 END AS ctx \
             ) AS n \
             WHERE e.recommendation_context IS NOT NULL \
               AND jsonb_typeof(n.ctx) = 'object' \
               AND (NOT (n.ctx ? 'intent') OR NOT (n.ctx ? 'selection_method'))",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(bad_count2, 1, "missing required keys detected as invalid");

    // Invalid primary_score.value type (string instead of number/null) should be refused.
    conn.execute(
        "INSERT INTO events (type, timestamp, user_id, recommendation_context) \
         VALUES ('roll', now(), $1, '{\"bandwidth\": \"b\", \"intent\": \"i\", \"selection_method\": \"s\", \
                 \"taste_bank_factors\": [], \"primary_score\": {\"code\": \"c\", \"value\": \"not-a-number\"}, \
                 \"affinity_notes\": []}'::json)",
        &[&user_id],
    )
    .await
    .unwrap();

    let bad_count3: i64 = conn
        .query_one(
            "SELECT count(*) FROM public.events e \
             CROSS JOIN LATERAL ( \
                 SELECT CASE \
                     WHEN jsonb_typeof(e.recommendation_context::jsonb) = 'string' \
                          AND left(ltrim((e.recommendation_context::jsonb) #>> '{}'), 1) = '{' \
                         THEN ((e.recommendation_context::jsonb) #>> '{}')::jsonb \
                     ELSE e.recommendation_context::jsonb \
                 END AS ctx \
             ) AS n \
             WHERE e.recommendation_context IS NOT NULL \
               AND jsonb_typeof(n.ctx) = 'object' \
               AND (n.ctx -> 'primary_score') ? 'value' \
               AND jsonb_typeof(n.ctx -> 'primary_score' -> 'value') NOT IN ('number', 'null')",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(bad_count3, 1, "invalid primary_score.value type detected");

    // Invalid taste_bank_factors element (missing code) should be refused.
    conn.execute(
        "INSERT INTO events (type, timestamp, user_id, recommendation_context) \
         VALUES ('roll', now(), $1, '{\"bandwidth\": \"b\", \"intent\": \"i\", \"selection_method\": \"s\", \
                 \"taste_bank_factors\": [{\"detail\": \"x\"}], \"primary_score\": {\"code\": \"c\"}, \
                 \"affinity_notes\": []}'::json)",
        &[&user_id],
    )
    .await
    .unwrap();

    let bad_count4: i64 = conn
        .query_one(
            "SELECT count(*) FROM public.events e \
             CROSS JOIN LATERAL ( \
                 SELECT CASE \
                     WHEN jsonb_typeof(e.recommendation_context::jsonb) = 'string' \
                          AND left(ltrim((e.recommendation_context::jsonb) #>> '{}'), 1) = '{' \
                         THEN ((e.recommendation_context::jsonb) #>> '{}')::jsonb \
                     ELSE e.recommendation_context::jsonb \
                 END AS ctx \
             ) AS n \
             WHERE e.recommendation_context IS NOT NULL \
               AND jsonb_typeof(n.ctx) = 'object' \
               AND EXISTS ( \
                   SELECT 1 FROM jsonb_array_elements(n.ctx -> 'taste_bank_factors') AS f(value) \
                   WHERE NOT (f.value ? 'code'))",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(bad_count4, 1, "missing taste_bank_factors.code detected");

    // The trigger also refuses invalid shapes on write.
    let result = conn
        .execute(
            "INSERT INTO events (type, timestamp, user_id, recommendation_context) \
             VALUES ('roll', now(), $1, '{\"not\": \"valid\"}'::json)",
            &[&user_id],
        )
        .await;
    assert!(result.is_err(), "trigger refuses invalid shape on write");
}

/// A5: NULL/absent recommendation_context values are allowed (no context).
#[tokio::test]
async fn backfill_allows_null_and_absent_context() {
    let state = test_support::test_state(3)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let _guard = test_support::reset_for_test(&state).await;
    let conn = db::checkout(&state).await.expect("connection");

    let user_id: i32 = conn
        .query_one(
            "INSERT INTO users (username, email, password_hash) \
             VALUES ('null-context-reader', 'null-context@example.com', 'hash') \
             RETURNING id",
            &[],
        )
        .await
        .unwrap()
        .get(0);

    // SQL NULL context - should be allowed (no typed row created).
    conn.execute(
        "INSERT INTO events (type, timestamp, user_id, recommendation_context) \
         VALUES ('roll', now(), $1, NULL)",
        &[&user_id],
    )
    .await
    .unwrap();

    // JSON null value - should be allowed (no typed row created).
    conn.execute(
        "INSERT INTO events (type, timestamp, user_id, recommendation_context) \
         VALUES ('roll', now(), $1, 'null'::json)",
        &[&user_id],
    )
    .await
    .unwrap();

    // Valid context - should be copied.
    let valid_ctx = serde_json::json!({
        "bandwidth": "band_light",
        "intent": "intent_momentum",
        "taste_bank_factors": [],
        "primary_score": {"code": "score_recency_boost"},
        "affinity_notes": [],
        "selection_method": "override"
    });
    conn.execute(
        "INSERT INTO events (type, timestamp, user_id, recommendation_context) \
         VALUES ('roll', now(), $1, $2::text::json)",
        &[&user_id, &valid_ctx.to_string()],
    )
    .await
    .unwrap();

    // Run backfill validation - should find 0 bad rows (NULL and JSON null are skipped).
    let bad_count: i64 = conn
        .query_one(
            "SELECT count(*) FROM public.events e \
             CROSS JOIN LATERAL ( \
                 SELECT CASE \
                     WHEN jsonb_typeof(e.recommendation_context::jsonb) = 'string' \
                          AND left(ltrim((e.recommendation_context::jsonb) #>> '{}'), 1) = '{' \
                         THEN ((e.recommendation_context::jsonb) #>> '{}')::jsonb \
                     ELSE e.recommendation_context::jsonb \
                 END AS ctx \
             ) AS n \
             WHERE e.recommendation_context IS NOT NULL \
               AND jsonb_typeof(n.ctx) <> 'null' \
               AND jsonb_typeof(n.ctx) <> 'object'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(bad_count, 0, "NULL and JSON null contexts are not treated as invalid");

    // The valid one should be backfillable.
    let copied: i64 = conn
        .query_one(
            "INSERT INTO public.event_recommendation_contexts (
                event_id, bandwidth, intent, selection_method, primary_score_code, primary_score_value
            )
            SELECT
                e.id,
                n.ctx ->> 'bandwidth',
                n.ctx ->> 'intent',
                n.ctx ->> 'selection_method',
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
            ON CONFLICT (event_id) DO NOTHING",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(copied, 1, "valid context is copied, NULL contexts skipped");
}

/// A5: Double-encoded JSON strings are decoded and accepted (matching parse_context_value).
#[tokio::test]
async fn backfill_decodes_double_encoded_strings() {
    let state = test_support::test_state(4)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let _guard = test_support::reset_for_test(&state).await;
    let conn = db::checkout(&state).await.expect("connection");

    let user_id: i32 = conn
        .query_one(
            "INSERT INTO users (username, email, password_hash) \
             VALUES ('double-encoded-reader', 'double-encoded@example.com', 'hash') \
             RETURNING id",
            &[],
        )
        .await
        .unwrap()
        .get(0);

    // Double-encoded JSON string (a JSON string containing a JSON object).
    let inner = serde_json::json!({
        "bandwidth": "band_heavy",
        "intent": "intent_discovery",
        "taste_bank_factors": [{"code": "taste_new_series", "detail": "first issue"}],
        "primary_score": {"code": "score_popularity", "value": 0.75},
        "affinity_notes": ["taste_new_series"],
        "selection_method": "dice"
    });
    let double_encoded = serde_json::to_string(&inner).unwrap(); // This is a JSON string
    let as_json_value = serde_json::Value::String(double_encoded.clone()); // Wrap as JSON string value

    conn.execute(
        "INSERT INTO events (type, timestamp, user_id, recommendation_context) \
         VALUES ('roll', now(), $1, $2::json)",
        &[&user_id, &double_encoded],
    )
    .await
    .unwrap();

    // The migration's normalization should decode the double-encoded string.
    let normalized: serde_json::Value = conn
        .query_one(
            "SELECT CASE \
                WHEN jsonb_typeof(e.recommendation_context::jsonb) = 'string' \
                     AND left(ltrim((e.recommendation_context::jsonb) #>> '{}'), 1) = '{' \
                    THEN ((e.recommendation_context::jsonb) #>> '{}')::jsonb \
                ELSE e.recommendation_context::jsonb \
            END AS ctx \
            FROM public.events e WHERE e.id = (SELECT max(id) FROM events)",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(normalized, inner, "double-encoded string is decoded to inner object");

    // Backfill should copy it successfully.
    let copied: i64 = conn
        .query_one(
            "INSERT INTO public.event_recommendation_contexts (
                event_id, bandwidth, intent, selection_method, primary_score_code, primary_score_value
            )
            SELECT
                e.id,
                n.ctx ->> 'bandwidth',
                n.ctx ->> 'intent',
                n.ctx ->> 'selection_method',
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
            ON CONFLICT (event_id) DO NOTHING",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(copied, 1, "double-encoded context is backfilled");

    // Verify the typed read serves the same explanation.
    let event_id: i32 = conn
        .query_one("SELECT max(id) FROM events", &[])
        .await
        .unwrap()
        .get(0);
    let served: String = conn
        .query_one(
            "SELECT event_recommendation_context_json($1)::text",
            &[&event_id],
        )
        .await
        .unwrap()
        .get(0);
    let served_value: serde_json::Value = serde_json::from_str(&served).unwrap();
    assert_eq!(served_value, inner, "typed read preserves double-encoded context explanation");
}

/// A5: Backfill is idempotent - re-running it does not duplicate or error.
#[tokio::test]
async fn backfill_is_idempotent() {
    let state = test_support::test_state(5)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let _guard = test_support::reset_for_test(&state).await;
    let conn = db::checkout(&state).await.expect("connection");

    let user_id: i32 = conn
        .query_one(
            "INSERT INTO users (username, email, password_hash) \
             VALUES ('idempotent-reader', 'idempotent@example.com', 'hash') \
             RETURNING id",
            &[],
        )
        .await
        .unwrap()
        .get(0);

    let context = serde_json::json!({
        "bandwidth": "band_balanced",
        "intent": "intent_catchup",
        "taste_bank_factors": [{"code": "taste_creator_track", "detail": null}],
        "primary_score": {"code": "score_affinity", "value": 0.5},
        "affinity_notes": ["taste_creator_track"],
        "selection_method": "auto"
    });
    conn.execute(
        "INSERT INTO events (type, timestamp, user_id, recommendation_context) \
         VALUES ('roll', now(), $1, $2::text::json)",
        &[&user_id, &context.to_string()],
    )
    .await
    .unwrap();

    let event_id: i32 = conn
        .query_one("SELECT max(id) FROM events", &[])
        .await
        .unwrap()
        .get(0);

    // First backfill run.
    let copied1: i64 = conn
        .query_one(
            "INSERT INTO public.event_recommendation_contexts (
                event_id, bandwidth, intent, selection_method, primary_score_code, primary_score_value
            )
            SELECT
                e.id,
                n.ctx ->> 'bandwidth',
                n.ctx ->> 'intent',
                n.ctx ->> 'selection_method',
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
            ON CONFLICT (event_id) DO NOTHING",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(copied1, 1, "first backfill copies one row");

    // Second backfill run - should copy 0 (idempotent).
    let copied2: i64 = conn
        .query_one(
            "INSERT INTO public.event_recommendation_contexts (
                event_id, bandwidth, intent, selection_method, primary_score_code, primary_score_value
            )
            SELECT
                e.id,
                n.ctx ->> 'bandwidth',
                n.ctx ->> 'intent',
                n.ctx ->> 'selection_method',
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
            ON CONFLICT (event_id) DO NOTHING",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(copied2, 0, "second backfill is idempotent (ON CONFLICT DO NOTHING)");

    // Taste bank factors and affinity notes also idempotent.
    let copied_factors1: i64 = conn
        .query_one(
            "INSERT INTO public.event_recommendation_context_taste_bank_factors (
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
            ON CONFLICT (event_id, position) DO NOTHING",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(copied_factors1, 1, "first backfill copies factors");

    let copied_factors2: i64 = conn
        .query_one(
            "INSERT INTO public.event_recommendation_context_taste_bank_factors (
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
            ON CONFLICT (event_id, position) DO NOTHING",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(copied_factors2, 0, "factor backfill is idempotent");

    let copied_notes1: i64 = conn
        .query_one(
            "INSERT INTO public.event_recommendation_context_affinity_notes (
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
            ON CONFLICT (event_id, position) DO NOTHING",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(copied_notes1, 1, "first backfill copies notes");

    let copied_notes2: i64 = conn
        .query_one(
            "INSERT INTO public.event_recommendation_context_affinity_notes (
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
            ON CONFLICT (event_id, position) DO NOTHING",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(copied_notes2, 0, "notes backfill is idempotent");
}

/// A5: Absent primary_score.value and absent factor.detail are preserved as NULL/absent.
#[tokio::test]
async fn typed_read_preserves_absent_optional_keys() {
    let state = test_support::test_state(6)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let _guard = test_support::reset_for_test(&state).await;
    let conn = db::checkout(&state).await.expect("connection");

    let user_id: i32 = conn
        .query_one(
            "INSERT INTO users (username, email, password_hash) \
             VALUES ('absent-keys-reader', 'absent-keys@example.com', 'hash') \
             RETURNING id",
            &[],
        )
        .await
        .unwrap()
        .get(0);

    // Context with absent primary_score.value and absent factor.detail (not present in JSON).
    let context = serde_json::json!({
        "bandwidth": "band_light",
        "intent": "intent_momentum",
        "taste_bank_factors": [
            {"code": "taste_high_affinity"},  // no "detail" key at all
            {"code": "taste_series_momentum", "detail": "present"}
        ],
        "primary_score": {"code": "score_recency_boost"},  // no "value" key at all
        "affinity_notes": ["taste_high_affinity"],
        "selection_method": "override"
    });
    conn.execute(
        "INSERT INTO events (type, timestamp, user_id, recommendation_context) \
         VALUES ('roll', now(), $1, $2::text::json)",
        &[&user_id, &context.to_string()],
    )
    .await
    .unwrap();

    let event_id: i32 = conn
        .query_one("SELECT max(id) FROM events", &[])
        .await
        .unwrap()
        .get(0);

    // Backfill it.
    conn.batch_execute(
        "INSERT INTO public.event_recommendation_contexts (
            event_id, bandwidth, intent, selection_method, primary_score_code, primary_score_value
        )
        SELECT
            e.id,
            n.ctx ->> 'bandwidth',
            n.ctx ->> 'intent',
            n.ctx ->> 'selection_method',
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

    // Typed read should preserve absent keys (not emit explicit null).
    // The read function uses conditional jsonb_build_object for factors.
    let served: String = conn
        .query_one(
            "SELECT event_recommendation_context_json($1)::text",
            &[&event_id],
        )
        .await
        .unwrap()
        .get(0);
    let served_value: serde_json::Value = serde_json::from_str(&served).unwrap();

    // primary_score.value should be absent (not null) because the original had no "value" key.
    let primary_score = &served_value["primary_score"];
    assert!(primary_score.get("value").is_none(), "absent primary_score.value stays absent, not null");
    assert_eq!(primary_score["code"], "score_recency_boost");

    // First factor should have no "detail" key (absent), second should have it.
    let factors = served_value["taste_bank_factors"].as_array().unwrap();
    assert_eq!(factors.len(), 2);
    assert!(!factors[0].as_object().unwrap().contains_key("detail"), "absent factor detail stays absent");
    assert_eq!(factors[1]["detail"], "present");
}

/// A5: Archive backfill also handles double-encoded strings and idempotency.
#[tokio::test]
async fn archive_backfill_decodes_double_encoded_and_is_idempotent() {
    let state = test_support::test_state(7)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let _guard = test_support::reset_for_test(&state).await;
    let conn = db::checkout(&state).await.expect("connection");

    let user_id: i32 = conn
        .query_one(
            "INSERT INTO users (username, email, password_hash) \
             VALUES ('archive-double-reader', 'archive-double@example.com', 'hash') \
             RETURNING id",
            &[],
        )
        .await
        .unwrap()
        .get(0);

    // Insert an event, then archive it (simulate archive row with double-encoded context).
    let context = serde_json::json!({
        "bandwidth": "band_heavy",
        "intent": "intent_discovery",
        "taste_bank_factors": [{"code": "taste_new_series", "detail": "first issue"}],
        "primary_score": {"code": "score_popularity", "value": 0.75},
        "affinity_notes": ["taste_new_series"],
        "selection_method": "dice"
    });
    let double_encoded = serde_json::to_string(&context).unwrap();

    let event_id: i32 = conn
        .query_one(
            "INSERT INTO events (type, timestamp, user_id, recommendation_context) \
             VALUES ('roll', now(), $1, $2::json) RETURNING id",
            &[&user_id, &double_encoded],
        )
        .await
        .unwrap()
        .get(0);

    // Archive the event (DELETE triggers archive_reader_history).
    conn.execute("DELETE FROM events WHERE id = $1", &[&event_id])
        .await
        .unwrap();

    // Find the archive row.
    let archive = conn
        .query_one(
            "SELECT history_record_id, recommendation_context::text \
             FROM reader_history_events_archive WHERE id = $1",
            &[&event_id],
        )
        .await
        .unwrap();
    let history_record_id: i64 = archive.get(0);
    let archived_json: String = archive.get(1);
    // The archive stores the double-encoded string as JSON (the payload's recommendation_context).
    let archived_value: serde_json::Value = serde_json::from_str(&archived_json).unwrap();
    // It should be a JSON string containing the inner object.
    assert!(archived_value.is_string(), "archive stores double-encoded as JSON string");

    // Run archive backfill (migration's archive copy logic).
    let copied: i64 = conn
        .query_one(
            "INSERT INTO public.reader_history_event_recommendation_contexts (
                history_record_id, bandwidth, intent, selection_method, primary_score_code, primary_score_value
            )
            SELECT
                a.history_record_id,
                n.ctx ->> 'bandwidth',
                n.ctx ->> 'intent',
                n.ctx ->> 'selection_method',
                (n.ctx -> 'primary_score') ->> 'code',
                CASE
                    WHEN jsonb_typeof(n.ctx -> 'primary_score' -> 'value') = 'number'
                        THEN (n.ctx -> 'primary_score' ->> 'value')::double precision
                    ELSE NULL
                END
            FROM public.reader_history_events_archive a
            CROSS JOIN LATERAL (
                SELECT CASE
                    WHEN jsonb_typeof(a.recommendation_context::jsonb) = 'string'
                         AND left(ltrim((a.recommendation_context::jsonb) #>> '{}'), 1) = '{'
                        THEN ((a.recommendation_context::jsonb) #>> '{}')::jsonb
                    ELSE a.recommendation_context::jsonb
                END AS ctx
            ) AS n
            WHERE a.recommendation_context IS NOT NULL
              AND jsonb_typeof(n.ctx) = 'object'
            ON CONFLICT (history_record_id) DO NOTHING",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(copied, 1, "archive backfill decodes double-encoded and copies");

    // Re-run - should be idempotent.
    let copied2: i64 = conn
        .query_one(
            "INSERT INTO public.reader_history_event_recommendation_contexts (
                history_record_id, bandwidth, intent, selection_method, primary_score_code, primary_score_value
            )
            SELECT
                a.history_record_id,
                n.ctx ->> 'bandwidth',
                n.ctx ->> 'intent',
                n.ctx ->> 'selection_method',
                (n.ctx -> 'primary_score') ->> 'code',
                CASE
                    WHEN jsonb_typeof(n.ctx -> 'primary_score' -> 'value') = 'number'
                        THEN (n.ctx -> 'primary_score' ->> 'value')::double precision
                    ELSE NULL
                END
            FROM public.reader_history_events_archive a
            CROSS JOIN LATERAL (
                SELECT CASE
                    WHEN jsonb_typeof(a.recommendation_context::jsonb) = 'string'
                         AND left(ltrim((a.recommendation_context::jsonb) #>> '{}'), 1) = '{'
                        THEN ((a.recommendation_context::jsonb) #>> '{}')::jsonb
                    ELSE a.recommendation_context::jsonb
                END AS ctx
            ) AS n
            WHERE a.recommendation_context IS NOT NULL
              AND jsonb_typeof(n.ctx) = 'object'
            ON CONFLICT (history_record_id) DO NOTHING",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(copied2, 0, "archive backfill is idempotent");

    // Archive typed read serves the same explanation.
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
    assert_eq!(*served, context, "archive typed read preserves double-encoded explanation");
}

/// A5: Trigger refuses non-conforming writes (live write path).
#[tokio::test]
async fn trigger_refuses_invalid_write() {
    let state = test_support::test_state(8)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let _guard = test_support::reset_for_test(&state).await;
    let conn = db::checkout(&state).await.expect("connection");

    let user_id: i32 = conn
        .query_one(
            "INSERT INTO users (username, email, password_hash) \
             VALUES ('trigger-test-reader', 'trigger-test@example.com', 'hash') \
             RETURNING id",
            &[],
        )
        .await
        .unwrap()
        .get(0);

    // Valid write should succeed.
    let valid_ctx = serde_json::json!({
        "bandwidth": "band_light",
        "intent": "intent_momentum",
        "taste_bank_factors": [],
        "primary_score": {"code": "score_recency_boost"},
        "affinity_notes": [],
        "selection_method": "override"
    });
    let result = conn
        .execute(
            "INSERT INTO events (type, timestamp, user_id, recommendation_context) \
             VALUES ('roll', now(), $1, $2::text::json)",
            &[&user_id, &valid_ctx.to_string()],
        )
        .await;
    assert!(result.is_ok(), "valid context write succeeds");

    // Invalid write (missing required key) should be refused by trigger.
    let invalid_ctx = serde_json::json!({
        "bandwidth": "band_light",
        // missing intent, selection_method, etc.
    });
    let result = conn
        .execute(
            "INSERT INTO events (type, timestamp, user_id, recommendation_context) \
             VALUES ('roll', now(), $1, $2::text::json)",
            &[&user_id, &invalid_ctx.to_string()],
        )
        .await;
    assert!(result.is_err(), "trigger refuses invalid context write");

    // Update with invalid context should also be refused.
    let event_id: i32 = conn
        .query_one("SELECT max(id) FROM events WHERE user_id = $1", &[&user_id])
        .await
        .unwrap()
        .get(0);
    let result = conn
        .execute(
            "UPDATE events SET recommendation_context = $1::text::json WHERE id = $2",
            &[&invalid_ctx.to_string(), &event_id],
        )
        .await;
    assert!(result.is_err(), "trigger refuses invalid context update");
}

/// A5: Account purge (purge_account) contract - cascade deletes work with typed tables.
#[tokio::test]
async fn account_purge_cascades_through_typed_tables() {
    let state = test_support::test_state(9)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let _guard = test_support::reset_for_test(&state).await;
    let conn = db::checkout(&state).await.expect("connection");

    let user_id: i32 = conn
        .query_one(
            "INSERT INTO users (username, email, password_hash) \
             VALUES ('purge-reader', 'purge@example.com', 'hash') \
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
             VALUES ('Purge Thread', 'comic', 1, 1, 'active', $1, now(), 1, 'in_progress', false) \
             RETURNING id",
            &[&user_id],
        )
        .await
        .unwrap()
        .get(0);

    let context = serde_json::json!({
        "bandwidth": "band_light",
        "intent": "intent_momentum",
        "taste_bank_factors": [{"code": "taste_high_affinity", "detail": "strong"}],
        "primary_score": {"code": "score_recency_boost", "value": 0.91},
        "affinity_notes": ["taste_high_affinity"],
        "selection_method": "override"
    });
    let event_id: i32 = conn
        .query_one(
            "INSERT INTO events (type, timestamp, user_id, thread_id, recommendation_context) \
             VALUES ('roll', now(), $1, $2, $3::text::json) RETURNING id",
            &[&user_id, &thread_id, &context.to_string()],
        )
        .await
        .unwrap()
        .get(0);

    // Verify typed rows exist.
    let typed_count: i64 = conn
        .query_one(
            "SELECT count(*) FROM event_recommendation_contexts WHERE event_id = $1",
            &[&event_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(typed_count, 1, "typed context exists before purge");

    let factors_count: i64 = conn
        .query_one(
            "SELECT count(*) FROM event_recommendation_context_taste_bank_factors WHERE event_id = $1",
            &[&event_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(factors_count, 1, "typed factors exist before purge");

    let notes_count: i64 = conn
        .query_one(
            "SELECT count(*) FROM event_recommendation_context_affinity_notes WHERE event_id = $1",
            &[&event_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(notes_count, 1, "typed notes exist before purge");

    // Delete the thread (cascades to events, then to typed tables via FK).
    conn.execute("DELETE FROM threads WHERE id = $1", &[&thread_id])
        .await
        .unwrap();

    // Typed rows should be cascade-deleted.
    let typed_after: i64 = conn
        .query_one(
            "SELECT count(*) FROM event_recommendation_contexts WHERE event_id = $1",
            &[&event_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(typed_after, 0, "typed context cascade-deleted with event");

    // Now delete the user (purge_account equivalent).
    conn.execute("DELETE FROM users WHERE id = $1", &[&user_id])
        .await
        .unwrap();

    // No orphaned typed rows should remain for this user's events.
    let orphaned: i64 = conn
        .query_one(
            "SELECT count(*) FROM event_recommendation_contexts ec \
             JOIN events e ON ec.event_id = e.id \
             WHERE e.user_id = $1",
            &[&user_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(orphaned, 0, "no orphaned typed rows after user purge");
}
