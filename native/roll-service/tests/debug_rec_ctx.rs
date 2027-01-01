#![allow(clippy::unwrap_used, clippy::expect_used)]

use comicpile_roll_service::db;
use comicpile_roll_service::test_support;

#[tokio::test]
async fn debug_rec_ctx() {
    let state = test_support::test_state(1)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let _guard = test_support::reset_for_test(&state).await;
    let conn = db::checkout(&state).await.expect("connection");

    let user_id: i32 = conn
        .query_one(
            "INSERT INTO users (username, email, password_hash) VALUES ('u1', 'u1@test.com', 'hash') RETURNING id",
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

    let event_id: i32 = conn
        .query_one(
            "INSERT INTO events (type, timestamp, user_id, thread_id) \
             VALUES ('roll', now(), $1, $2) RETURNING id",
            &[&user_id, &thread_ids[0]],
        )
        .await
        .unwrap()
        .get(0);
    println!("event_id={}", event_id);

    // Check if recommendation_context column still exists on events
    let has_col: bool = conn
        .query_one(
            "SELECT count(*) > 0 FROM information_schema.columns \
             WHERE table_name = 'events' AND column_name = 'recommendation_context'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    println!("events has recommendation_context column: {}", has_col);

    // Check triggers
    let triggers: Vec<String> = conn
        .query(
            "SELECT tgname FROM pg_trigger WHERE tgrelid = 'public.events'::regclass AND tgname LIKE '%reader_history%'",
            &[],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| row.get::<_, String>(0))
        .collect();
    println!("events reader_history triggers: {:?}", triggers);

    // Insert typed recommendation context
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
    println!("Inserted event_recommendation_contexts");

    // Insert candidate weights
    conn.execute(
        "INSERT INTO public.event_recommendation_context_candidate_weights \
             (event_id, position, candidate_id, weight, reasons, factors) \
         VALUES ($1, 0, $2, 0.72, ARRAY['bandwidth_light_favors_low_effort'], ARRAY['bandwidth_light_favors_low_effort'])",
        &[&event_id, &thread_ids[0]],
    )
    .await
    .unwrap();
    println!("Inserted candidate weights");

    // Delete
    let deleted: u64 = conn
        .execute("DELETE FROM events WHERE id = $1", &[&event_id])
        .await
        .unwrap();
    println!("Deleted rows: {}", deleted);

    // Check archive
    let archive_count: i64 = conn
        .query_one("SELECT count(*) FROM reader_history_events_archive WHERE id = $1", &[&event_id])
        .await
        .unwrap()
        .get(0);
    println!("Archive count: {}", archive_count);

    let history_count: i64 = conn
        .query_one("SELECT count(*) FROM reader_history_records", &[])
        .await
        .unwrap()
        .get(0);
    println!("History records: {}", history_count);

    let ctx_count: i64 = conn
        .query_one("SELECT count(*) FROM reader_history_event_recommendation_contexts", &[])
        .await
        .unwrap()
        .get(0);
    println!("Archive recommendation_contexts: {}", ctx_count);
}
