#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #8272 release 1 of 2: recommendation context typed storage - NULL/absent tests.

use comicpile_roll_service::db;
use comicpile_roll_service::test_support;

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
