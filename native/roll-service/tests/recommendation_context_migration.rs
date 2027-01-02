#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #8272 release 1 of 2: additive typed storage for recommendation_context.
//!
//! Release 1 creates the typed tables, backfills stored JSON values into them,
//! and makes archiving dual-write/dual-read the typed copy while both legacy
//! `recommendation_context` JSON columns stay intact as the rollback copy. The
//! JSON-column drop is deferred to a separate release 2.

use comicpile_roll_service::db;
use comicpile_roll_service::recommendation_explanation::project_recommendation_context;
use comicpile_roll_service::test_support;

const RELEASE_ONE_SQL: &str = include_str!(
    "../../migrate/migrations/U1798775356__recommendation_context_typed_storage.sql"
);

/// Slice the shipped backfill DO block out of the migration so the test runs
/// the exact SQL deployed by release 1 rather than a copy of it.
fn backfill_sql() -> String {
    let start_marker = "DO $$\nDECLARE";
    let end_marker = "RAISE NOTICE 'recommendation_context backfill: copied live context rows, copied % archive candidate-weight rows', copied_archive;\nEND\n$$;";
    let start = RELEASE_ONE_SQL
        .find(start_marker)
        .expect("backfill DO block start in migration");
    let rest = &RELEASE_ONE_SQL[start..];
    let end = rest
        .find(end_marker)
        .expect("backfill DO block end in migration");
    rest[..end + end_marker.len()].to_string()
}

async fn seed_reader(conn: &deadpool_postgres::Object, name: &str) -> (i32, Vec<i32>) {
    let email = format!("{name}@example.com");
    let user_id: i32 = conn
        .query_one(
            "INSERT INTO users (username, email, password_hash) \
             VALUES ($1, $2, 'hash') RETURNING id",
            &[&name, &email],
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
    (user_id, thread_ids)
}

/// Realistic v2 recommendation_context shape (as built by reading_effort),
/// including a double that must not be serialized as an integer (`0.0`).
fn context_json(thread_ids: &[i32]) -> serde_json::Value {
    serde_json::json!({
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
    })
}

async fn typed_context_row(
    conn: &deadpool_postgres::Object,
    event_id: i32,
) -> tokio_postgres::Row {
    conn.query_one(
        "SELECT context_version, sc_thread_id, sc_issue_id, sc_has_issue_number, \
                sc_issue_number, sc_has_effort_minutes, sc_effort_minutes, \
                sc_has_effort_band, sc_effort_band, sc_has_effort_source, \
                sc_effort_source, sc_has_effort_confidence, sc_effort_confidence, \
                sc_has_effort_sample_count, sc_effort_sample_count, \
                has_candidate_weights, candidate_weights_is_null, \
                has_selected_weight, selected_weight, has_bandwidth, bandwidth, \
                has_bandwidth_source, bandwidth_source, has_bandwidth_confidence, \
                bandwidth_confidence, has_random_bypass, random_bypass, \
                has_balanced_neutrality, balanced_neutrality, \
                has_algorithm_version, algorithm_version, \
                has_control_mode, control_mode \
         FROM public.event_recommendation_contexts WHERE event_id = $1",
        &[&event_id],
    )
    .await
    .unwrap()
}

#[tokio::test]
async fn release_one_backfills_and_round_trips_typed_context() {
    let state = test_support::test_state(1)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let _guard = test_support::reset_for_test(&state).await;
    let conn = db::checkout(&state).await.expect("connection");

    // Release 1 is additive: both legacy JSON columns stay and typed tables exist.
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
    assert_eq!(
        json_columns, 2,
        "release 1 retains both recommendation_context JSON columns"
    );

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

    let (user_id, thread_ids) = seed_reader(&conn, "rec-ctx-user").await;
    let original = context_json(&thread_ids);
    let before = project_recommendation_context(Some(&original), Some("bandwidth"));

    // Pre-release row shape: only the legacy JSON column holds the context.
    let event_id: i32 = conn
        .query_one(
            "INSERT INTO events (type, timestamp, user_id, thread_id, recommendation_context) \
             VALUES ('roll', now(), $1, $2, $3) RETURNING id",
            &[&user_id, &thread_ids[0], &original],
        )
        .await
        .unwrap()
        .get(0);

    let live_json_before: String = conn
        .query_one(
            "SELECT recommendation_context::text FROM events WHERE id = $1",
            &[&event_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&live_json_before).unwrap(),
        original
    );

    // Re-run the shipped release-1 backfill against the legacy JSON row.
    conn.batch_execute(&backfill_sql()).await.unwrap();
    let typed = typed_context_row(&conn, event_id).await;
    assert_eq!(typed.get::<_, i32>(0), 2);
    assert_eq!(typed.get::<_, i32>(1), thread_ids[0]);
    assert_eq!(typed.get::<_, Option<i32>>(2), None);
    assert!(typed.get::<_, bool>(3));
    assert_eq!(typed.get::<_, Option<String>>(4).as_deref(), Some("1"));
    assert!(typed.get::<_, bool>(5));
    assert_eq!(typed.get::<_, Option<f64>>(6), Some(11.25));
    assert!(typed.get::<_, bool>(7));
    assert_eq!(typed.get::<_, Option<String>>(8).as_deref(), Some("light"));
    assert!(typed.get::<_, bool>(9));
    assert_eq!(
        typed.get::<_, Option<String>>(10).as_deref(),
        Some("observed_thread")
    );
    assert!(typed.get::<_, bool>(11));
    assert_eq!(typed.get::<_, Option<f64>>(12), Some(0.8));
    assert!(typed.get::<_, bool>(13));
    assert_eq!(typed.get::<_, Option<i32>>(14), Some(5));
    assert!(typed.get::<_, bool>(15));
    assert!(!typed.get::<_, bool>(16));
    assert!(typed.get::<_, bool>(17));
    assert_eq!(typed.get::<_, Option<f64>>(18), Some(0.72));
    assert!(typed.get::<_, bool>(19));
    assert_eq!(typed.get::<_, Option<String>>(20).as_deref(), Some("light"));
    assert!(typed.get::<_, bool>(21));
    assert_eq!(
        typed.get::<_, Option<String>>(22).as_deref(),
        Some("default")
    );
    assert!(typed.get::<_, bool>(23));
    assert_eq!(typed.get::<_, Option<f64>>(24), Some(0.0));
    assert!(typed.get::<_, bool>(25));
    assert_eq!(typed.get::<_, Option<bool>>(26), Some(false));
    assert!(typed.get::<_, bool>(27));
    assert_eq!(typed.get::<_, Option<bool>>(28), Some(false));
    assert!(typed.get::<_, bool>(29));
    assert_eq!(
        typed.get::<_, Option<String>>(30).as_deref(),
        Some("v1-contextual")
    );
    assert!(typed.get::<_, bool>(31));
    assert_eq!(
        typed.get::<_, Option<String>>(32).as_deref(),
        Some("contextual")
    );

    let weights = conn
        .query(
            "SELECT position, candidate_id, weight, reasons, factors \
             FROM public.event_recommendation_context_candidate_weights \
             WHERE event_id = $1 ORDER BY position",
            &[&event_id],
        )
        .await
        .unwrap();
    assert_eq!(weights.len(), 2);
    assert_eq!(weights[0].get::<_, i32>(0), 0);
    assert_eq!(weights[0].get::<_, i32>(1), thread_ids[0]);
    assert_eq!(weights[0].get::<_, f64>(2), 0.72);
    assert_eq!(
        weights[0].get::<_, Vec<String>>(3),
        vec!["bandwidth_light_favors_low_effort".to_string()]
    );
    assert_eq!(
        weights[0].get::<_, Vec<String>>(4),
        vec!["bandwidth_light_favors_low_effort".to_string()]
    );
    assert_eq!(weights[1].get::<_, i32>(0), 1);
    assert_eq!(weights[1].get::<_, i32>(1), thread_ids[1]);
    assert_eq!(weights[1].get::<_, f64>(2), 0.28);
    assert_eq!(
        weights[1].get::<_, Vec<String>>(3),
        vec!["effort_unknown_neutral".to_string()]
    );

    // Re-running the backfill is idempotent (no duplicate typed rows).
    conn.batch_execute(&backfill_sql()).await.unwrap();
    let counts = conn
        .query_one(
            "SELECT (SELECT count(*) FROM public.event_recommendation_contexts WHERE event_id = $1), \
                    (SELECT count(*) FROM public.event_recommendation_context_candidate_weights WHERE event_id = $1)",
            &[&event_id],
        )
        .await
        .unwrap();
    assert_eq!(counts.get::<_, i64>(0), 1);
    assert_eq!(counts.get::<_, i64>(1), 2);

    // The legacy live JSON column stays intact throughout release 1.
    let live_json_after: String = conn
        .query_one(
            "SELECT recommendation_context::text FROM events WHERE id = $1",
            &[&event_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&live_json_after).unwrap(),
        original,
        "release 1 keeps the live legacy JSON column intact"
    );

    // Archive via delete trigger (production path) - must preserve typed context.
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
            "SELECT history_record_id FROM reader_history_events_archive \
             WHERE history_record_id > $1 AND id IS NULL \
             ORDER BY history_record_id LIMIT 1",
            &[&prior_history_record_id],
        )
        .await
        .unwrap()
        .get(0);

    // The legacy archive JSON column also stays intact as the rollback copy.
    let archive_json: String = conn
        .query_one(
            "SELECT recommendation_context::text FROM reader_history_events_archive \
             WHERE history_record_id = $1",
            &[&history_record_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&archive_json).unwrap(),
        original,
        "release 1 keeps the archive legacy JSON column intact"
    );

    // The backfill also restores typed archive rows from an existing JSON row.
    conn.execute(
        "DELETE FROM public.reader_history_event_recommendation_contexts \
         WHERE history_record_id = $1",
        &[&history_record_id],
    )
    .await
    .unwrap();
    conn.batch_execute(&backfill_sql()).await.unwrap();
    let archived_counts = conn
        .query_one(
            "SELECT (SELECT count(*) FROM public.reader_history_event_recommendation_contexts \
                      WHERE history_record_id = $1), \
                    (SELECT count(*) FROM public.reader_history_event_recommendation_context_candidate_weights \
                      WHERE history_record_id = $1)",
            &[&history_record_id],
        )
        .await
        .unwrap();
    assert_eq!(archived_counts.get::<_, i64>(0), 1);
    assert_eq!(archived_counts.get::<_, i64>(1), 2);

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
    assert_eq!(
        before, after,
        "recommendation explanation must be identical after typed round-trip"
    );

    // The reconstructed JSON is semantically identical to the original,
    // including doubles that must stay JSON floats (`0.0`, not `0`).
    assert_eq!(
        reconstructed.as_ref(),
        Some(&original),
        "typed storage must round-trip the full context"
    );
    let rebuilt = reconstructed.as_ref().unwrap();
    assert!(
        rebuilt["bandwidth_confidence"].is_f64(),
        "bandwidth_confidence 0.0 must stay a JSON float: {}",
        rebuilt["bandwidth_confidence"]
    );
    assert_eq!(rebuilt["bandwidth_confidence"], serde_json::json!(0.0));
    assert!(rebuilt["selected_weight"].is_f64());
    assert!(rebuilt["selected_candidate"]["effort_minutes"].is_f64());
    assert!(rebuilt["selected_candidate"]["effort_confidence"].is_f64());

    // Deleting the subject threads must not break the archived row. Archived
    // candidate ids (#8401) and selected-candidate ids (#8400) are foreign keys,
    // so only the dead links are nulled.
    conn.execute("DELETE FROM threads WHERE id = $1", &[&thread_ids[0]])
        .await
        .unwrap();
    conn.execute("DELETE FROM threads WHERE id = $1", &[&thread_ids[1]])
        .await
        .unwrap();
    conn.execute("DELETE FROM users WHERE id = $1", &[&user_id])
        .await
        .unwrap();
    let row_json2: String = conn
        .query_one(
            "SELECT reader_history_events_row_json($1)::text",
            &[&history_record_id],
        )
        .await
        .unwrap()
        .get(0);
    let row2: serde_json::Value = serde_json::from_str(&row_json2).unwrap();
    let mut unlinked = original.clone();
    unlinked["selected_candidate"]["thread_id"] = serde_json::Value::Null;
    for weight in unlinked["candidate_weights"]
        .as_array_mut()
        .expect("candidate weights")
    {
        weight["candidate_id"] = serde_json::Value::Null;
    }
    assert_eq!(row2.get("recommendation_context"), Some(&unlinked));
}
