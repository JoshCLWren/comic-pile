#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #8272: recommendation_context JSON moved to typed storage.
//!
//! Acceptance: a DB test shows the same explanation before and after, and a
//! copy check that refuses the drop if any value is missing.

use comicpile_roll_service::db;
use comicpile_roll_service::recommendation_explanation::project_recommendation_context;
use comicpile_roll_service::test_support;

#[tokio::test]
async fn recommendation_context_typed_storage_preserves_explanation_and_guards_drop() {
    let state = test_support::test_state(1)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let _guard = test_support::reset_for_test(&state).await;
    let conn = db::checkout(&state).await.expect("connection");

    // Release 2 drops both legacy JSON columns; typed tables remain.
    let json_columns: i64 = conn
        .query_one(
            "SELECT count(*) FROM information_schema.columns \
             WHERE table_schema = 'public' \
               AND table_name IN ('events', 'reader_history_events_archive') \
               AND column_name = 'recommendation_context'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(json_columns, 0, "release 2 drops both recommendation_context JSON columns");

    let typed_tables: i64 = conn
        .query_one(
            "SELECT count(*) FROM information_schema.tables \
             WHERE table_schema = 'public' \
               AND table_name IN ( \
                 'event_recommendation_contexts', \
                 'event_recommendation_context_candidate_weights', \
                 'reader_history_event_recommendation_contexts', \
                 'reader_history_event_recommendation_context_candidate_weights')",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(typed_tables, 4, "typed recommendation_context tables must exist");

    let user_id: i32 = conn
        .query_one(
            "INSERT INTO users (username, email, password_hash) \
             VALUES ('rec-ctx-user', 'rec-ctx@example.com', 'hash') RETURNING id",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    let mut thread_ids = Vec::new();
    for (position, title) in [(1, "Thread A"), (2, "Thread B")] {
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

    // Realistic v2 recommendation_context shape (as built by reading_effort).
    let original = serde_json::json!({
        "context_version": 2,
        "selected_candidate": {
            "thread_id": thread_ids[0],
            "issue_id": null,
            "issue_number": "1",
            "effort_minutes": 11.25,
            "effort_band": "light",
            "effort_source": "observed_thread",
            "effort_confidence": 0.8,
            "effort_sample_count": 5
        },
        "candidate_weights": [
            {"candidate_id": thread_ids[0], "weight": 0.72, "reasons": ["bandwidth_light_favors_low_effort"], "factors": ["bandwidth_light_favors_low_effort"]},
            {"candidate_id": thread_ids[1], "weight": 0.28, "reasons": ["effort_unknown_neutral"], "factors": ["effort_unknown_neutral"]}
        ],
        "selected_weight": 0.72,
        "bandwidth": "light",
        "bandwidth_source": "default",
        "bandwidth_confidence": 0.0,
        "random_bypass": false,
        "balanced_neutrality": false,
        "algorithm_version": "v1-contextual",
        "control_mode": "contextual"
    });

    // Explanation before (from the original JSON).
    let before = project_recommendation_context(Some(&original), Some("bandwidth"));

    let event_id: i32 = conn
        .query_one(
            "INSERT INTO events (type, timestamp, user_id, thread_id) \
             VALUES ('roll', now(), $1, $2) RETURNING id",
            &[&user_id, &thread_ids[0]],
        )
        .await
        .unwrap()
        .get(0);

    // Store typed context (release 2 schema: no JSON column).
    conn.execute(
        "INSERT INTO public.event_recommendation_contexts ( \
             event_id, context_version, \
             sc_thread_id, sc_issue_id, sc_has_issue_number, sc_issue_number, \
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
         VALUES ($1, 2, $2, NULL, true, '1', true, 11.25, true, 'light', \
                 true, 'observed_thread', true, 0.8, true, 5, \
                 true, false, true, 0.72, true, 'light', true, 'default', true, 0.0, \
                 true, false, true, false, true, 'v1-contextual', true, 'contextual')",
        &[&event_id, &thread_ids[0]],
    )
    .await
    .unwrap();
    conn.execute(
        "INSERT INTO public.event_recommendation_context_candidate_weights \
             (event_id, position, candidate_id, weight, reasons, factors) \
         VALUES ($1, 0, $2, 0.72, ARRAY['bandwidth_light_favors_low_effort'], ARRAY['bandwidth_light_favors_low_effort'])",
        &[&event_id, &thread_ids[0]],
    )
    .await
    .unwrap();
    conn.execute(
        "INSERT INTO public.event_recommendation_context_candidate_weights \
             (event_id, position, candidate_id, weight, reasons, factors) \
         VALUES ($1, 1, $2, 0.28, ARRAY['effort_unknown_neutral'], ARRAY['effort_unknown_neutral'])",
        &[&event_id, &thread_ids[1]],
    )
    .await
    .unwrap();

    // Archive via delete trigger (production path) - must preserve typed context.
    conn.execute("DELETE FROM events WHERE id = $1", &[&event_id])
        .await
        .unwrap();

    let history_record_id: i64 = conn
        .query_one(
            "SELECT history_record_id FROM reader_history_events_archive WHERE history_record_id = $1",
            &[&event_id],
        )
        .await
        .unwrap()
        .get(0);

    let row_json: String = conn
        .query_one(
            "SELECT reader_history_events_row_json($1)::text",
            &[&history_record_id],
        )
        .await
        .unwrap()
        .get(0);
    let row: serde_json::Value = serde_json::from_str(&row_json).unwrap();
    let reconstructed = row.get("recommendation_context").cloned();

    // Same explanation before and after (acceptance).
    let after = project_recommendation_context(reconstructed.as_ref(), Some("bandwidth"));
    assert_eq!(before, after, "recommendation explanation must be identical after typed round-trip");

    // The reconstructed JSON is semantically identical to the original.
    assert_eq!(reconstructed.as_ref(), Some(&original), "typed storage must round-trip the full context");

    // Deleting the subject threads must not break the archived row (archive
    // candidate ids are plain columns, not FKs).
    conn.execute("DELETE FROM threads WHERE id = $1", &[&thread_ids[0]]).await.unwrap();
    conn.execute("DELETE FROM threads WHERE id = $1", &[&thread_ids[1]]).await.unwrap();
    conn.execute("DELETE FROM users WHERE id = $1", &[&user_id]).await.unwrap();
    let row_json2: String = conn
        .query_one(
            "SELECT reader_history_events_row_json($1)::text",
            &[&history_record_id],
        )
        .await
        .unwrap()
        .get(0);
    let row2: serde_json::Value = serde_json::from_str(&row_json2).unwrap();
    assert_eq!(row2.get("recommendation_context"), Some(&original));

    // Copy check: refuses the drop if any value is missing.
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
    tx.execute("ALTER TABLE public.events ADD COLUMN recommendation_context json", &[]).await.unwrap();
    tx.execute(
        "ALTER TABLE public.reader_history_events_archive ADD COLUMN recommendation_context json",
        &[],
    )
    .await
    .unwrap();
    let guard_user: i32 = tx
        .query_one(
            "INSERT INTO users (username, email, password_hash) VALUES ('rec-guard', 'rec-guard@example.com', 'hash') RETURNING id",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    let guard_thread: i32 = tx
        .query_one(
            "INSERT INTO threads (title, format, issues_remaining, queue_position, status, user_id, created_at, total_issues, reading_progress, is_blocked) \
             VALUES ('Guard Thread', 'comic', 1, 1, 'active', $1, now(), 1, 'in_progress', false) RETURNING id",
            &[&guard_user],
        )
        .await
        .unwrap()
        .get(0);
    tx.execute(
        "INSERT INTO events (type, timestamp, user_id, thread_id, recommendation_context) \
         VALUES ('roll', now(), $1, $2, '{\"context_version\":2,\"selected_candidate\":{\"thread_id\":1,\"issue_id\":null,\"issue_number\":null,\"effort_minutes\":null,\"effort_band\":\"unknown\",\"effort_source\":\"unknown\",\"effort_confidence\":0.0,\"effort_sample_count\":0}}'::json)",
        &[&guard_user, &guard_thread],
    )
    .await
    .unwrap();

    let err = tx
        .batch_execute(
            "DO $$
DECLARE
    missing_live bigint := 0;
    missing_archive bigint := 0;
BEGIN
    SELECT count(*) INTO missing_live
    FROM public.events e
    WHERE e.recommendation_context IS NOT NULL
      AND jsonb_typeof(e.recommendation_context::jsonb) <> 'null'
      AND NOT EXISTS (SELECT 1 FROM public.event_recommendation_contexts t WHERE t.event_id = e.id);
    IF missing_live > 0 THEN
        RAISE EXCEPTION
            'refusing to drop events.recommendation_context: % live event(s) hold a non-null context with no typed row (#8272); run the copy first',
            missing_live;
    END IF;
    SELECT count(*) INTO missing_archive
    FROM public.reader_history_events_archive a
    WHERE a.recommendation_context IS NOT NULL
      AND jsonb_typeof(a.recommendation_context::jsonb) <> 'null'
      AND NOT EXISTS (SELECT 1 FROM public.reader_history_event_recommendation_contexts t WHERE t.history_record_id = a.history_record_id);
    IF missing_archive > 0 THEN
        RAISE EXCEPTION
            'refusing to drop reader_history_events_archive.recommendation_context: % archive row(s) hold a non-null context with no typed row (#8272); run the copy first',
            missing_archive;
    END IF;
END
$$;",
        )
        .await
        .expect_err("guard must refuse an untyped non-null recommendation_context");
    let msg = err
        .as_db_error()
        .map(|e| e.message().to_string())
        .unwrap_or_else(|| format!("{err:?}"));
    assert!(
        msg.contains("refusing to drop events.recommendation_context"),
        "unexpected error: {msg}"
    );

    tx.rollback().await.unwrap();
}
