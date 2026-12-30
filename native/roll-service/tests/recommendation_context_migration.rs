#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #8272 release 1 of 2: recommendation context typed storage.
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
        "taste_bank_factors": [{"code": "taste_high_affinity", "detail": "strong"}, {"code": "taste_series_momentum"}],
        "primary_score": {"code": "score_recency_boost", "value": 0.91},
        "affinity_notes": ["taste_high_affinity", "taste_confirmed_creator"],
        "selection_method": "override"
    });
    let event_id: i32 = conn
        .query_one(
            "INSERT INTO events (type, timestamp, user_id, thread_id, \
                 recommendation_context) \
             VALUES ('roll', now(), $1, $2, $3::text::json) RETURNING id",
            &[&user_id, &thread_id, &context.to_string()],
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
            "SELECT history_record_id, recommendation_context::text \
             FROM reader_history_events_archive WHERE id = $1",
            &[&event_id],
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
        "taste bank factor order is preserved"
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
        vec!["taste_high_affinity".to_string(), "taste_confirmed_creator".to_string()],
        "affinity note order is preserved"
    );

    // The archive reader serves the context from typed storage, matching the
    // stored explanation (bandwidth, intent, score, notes, factors, method).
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
    assert_eq!(served["bandwidth"], "band_light");
    assert_eq!(served["intent"], "intent_momentum");
    assert_eq!(served["selection_method"], "override");
    assert_eq!(served["primary_score"]["code"], "score_recency_boost");
    assert_eq!(
        served["affinity_notes"],
        serde_json::json!(["taste_high_affinity", "taste_confirmed_creator"])
    );
    let factor_codes: Vec<&str> = served["taste_bank_factors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["code"].as_str().unwrap())
        .collect();
    assert_eq!(
        factor_codes,
        vec!["taste_high_affinity", "taste_series_momentum"],
        "served taste bank factors match the stored explanation order"
    );

    // No stored value is without a typed copy: the invariant release 2's
    // drop guard will refuse on.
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
