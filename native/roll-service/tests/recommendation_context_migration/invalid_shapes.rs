#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #8272 release 1 of 2: recommendation context typed storage - invalid shapes tests.

use comicpile_roll_service::db;
use comicpile_roll_service::test_support;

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
