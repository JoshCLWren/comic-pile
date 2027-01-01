#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #8272 release 2 of 2: drop the recommendation context JSON columns.
//!
//! Release 1 added the typed tables, copied every stored JSON value into them,
//! and made archiving and the archive row-json reader dual-write and
//! dual-read the typed copy while the JSON columns stayed as the rollback
//! copy. Release 2 re-runs the copy, refuses to drop while any non-null JSON
//! value lacks a typed row, drops both JSON columns, and makes the archive
//! writer and the archive row-json reader typed-only.

use comicpile_roll_service::db;
use comicpile_roll_service::recommendation_explanation::project_recommendation_context;
use comicpile_roll_service::test_support;

const RELEASE_TWO_SQL: &str = include_str!(
    "../../migrate/migrations/U1798798672__drop_recommendation_context_json_columns.sql"
);

/// Slice the shipped re-copy DO block out of the migration so the test runs
/// the exact SQL deployed by release 2 rather than a copy of it.
fn recopy_sql() -> String {
    let start_marker = "DO $$\nDECLARE";
    let end_marker = "END\n$$;";
    let start = RELEASE_TWO_SQL
        .find(start_marker)
        .expect("re-copy DO block start in migration");
    let rest = &RELEASE_TWO_SQL[start..];
    let end = rest
        .find(end_marker)
        .expect("re-copy DO block end in migration");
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

async fn archived_typed_context_row(
    conn: &deadpool_postgres::Object,
    history_record_id: i64,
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
         FROM public.reader_history_event_recommendation_contexts WHERE history_record_id = $1",
        &[&history_record_id],
    )
    .await
    .unwrap()
}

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
               AND column_name = 'recommendation_context'",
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
                 'event_recommendation_contexts', \
                 'event_recommendation_context_candidate_weights', \
                 'reader_history_event_recommendation_contexts', \
                 'reader_history_event_recommendation_context_candidate_weights')",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(typed_tables, 4, "typed storage tables must exist");

    let (user_id, thread_ids) = seed_reader(&conn, "rec-ctx-user").await;
    let original = context_json(&thread_ids);
    let before = project_recommendation_context(Some(&original), Some("bandwidth"));

    // Pre-release row shape: only the legacy JSON column holds the context.
    // But since we're testing after release 2, we need to simulate the pre-drop
    // state by running the release 1 migration first.
    // However, the test framework applies all migrations up to the current one,
    // so we need to insert JSON directly to test the re-copy.
    
    // Add the JSON columns back temporarily for testing the re-copy
    conn.batch_execute("ALTER TABLE public.events ADD COLUMN recommendation_context json")
        .await
        .unwrap();
    conn.batch_execute("ALTER TABLE public.reader_history_events_archive ADD COLUMN recommendation_context json")
        .await
        .unwrap();

    let event_id: i32 = conn
        .query_one(
            "INSERT INTO events (type, timestamp, user_id, thread_id, recommendation_context) \
             VALUES ('roll', now(), $1, $2, $3) RETURNING id",
            &[&user_id, &thread_ids[0], &original],
        )
        .await
        .unwrap()
        .get(0);

    // Re-run the release-2 re-copy against the legacy JSON row
    conn.batch_execute(&recopy_sql()).await.unwrap();

    // Verify the typed row exists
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

    // Re-running the re-copy is idempotent (no duplicate typed rows).
    conn.batch_execute(&recopy_sql()).await.unwrap();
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

    // Archive via delete trigger (production path) - must preserve typed context.
    conn.execute("DELETE FROM events WHERE id = $1", &[&event_id])
        .await
        .unwrap();
    let history_record_id: i64 = conn
        .query_one(
            "SELECT history_record_id FROM reader_history_events_archive WHERE id = $1",
            &[&event_id],
        )
        .await
        .unwrap()
        .get(0);

    // The backfill also restores typed archive rows from an existing JSON row.
    conn.execute(
        "DELETE FROM public.reader_history_event_recommendation_contexts \
         WHERE history_record_id = $1",
        &[&history_record_id],
    )
    .await
    .unwrap();
    conn.batch_execute(&recopy_sql()).await.unwrap();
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

    // The archive row-json reader serves the context from typed storage only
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

    // Deleting the subject threads must not break the archived row (archive
    // candidate ids are plain columns, not FKs).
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
    assert_eq!(row2.get("recommendation_context"), Some(&original));

    // Clean up - drop the temporary JSON columns
    conn.batch_execute("ALTER TABLE public.events DROP COLUMN recommendation_context")
        .await
        .unwrap();
    conn.batch_execute("ALTER TABLE public.reader_history_events_archive DROP COLUMN recommendation_context")
        .await
        .unwrap();
}

#[tokio::test]
async fn release_two_guard_refuses_untyped_non_null_context() {
    let state = test_support::test_state(1)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let _guard = test_support::reset_for_test(&state).await;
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

    // Simulate the pre-drop shape: a non-null JSON value with no typed row.
    tx.execute(
        "ALTER TABLE public.events ADD COLUMN recommendation_context json",
        &[],
    )
    .await
    .expect("add json column to events");
    tx.execute(
        "ALTER TABLE public.reader_history_events_archive ADD COLUMN recommendation_context json",
        &[],
    )
    .await
    .expect("add json column to archive");

    let user_id: i32 = tx
        .query_one(
            "INSERT INTO users (username, email, password_hash) \
             VALUES ('guard-reader', 'guard@example.com', 'hash') RETURNING id",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    let thread_id: i32 = tx
        .query_one(
            "INSERT INTO threads (title, format, issues_remaining, queue_position, \
                 status, user_id, created_at, total_issues, reading_progress, is_blocked) \
             VALUES ('Thread', 'comic', 3, 1, 'active', $1, now(), 3, 'in_progress', false) \
             RETURNING id",
            &[&user_id],
        )
        .await
        .unwrap()
        .get(0);

    // Insert a row with a non-null JSON context that has NO typed row
    let bad_json = serde_json::json!({
        "context_version": 2,
        "selected_candidate": {
            "thread_id": thread_id,
            "issue_id": null,
            "issue_number": "1",
            "effort_minutes": 10.0,
            "effort_band": "light",
            "effort_source": "observed_thread",
            "effort_confidence": 0.9,
            "effort_sample_count": 3
        }
    });

    let event_id: i32 = tx
        .query_one(
            "INSERT INTO events (type, timestamp, user_id, thread_id, recommendation_context) \
             VALUES ('roll', now(), $1, $2, $3) RETURNING id",
            &[&user_id, &thread_id, &bad_json],
        )
        .await
        .unwrap()
        .get(0);

    // Re-run the re-copy DO block; it must refuse because no typed row exists
    let err = tx.batch_execute(&recopy_sql()).await.unwrap_err();
    let msg = err.to_string();
    assert!(
        msg.contains("refusing to drop events.recommendation_context"),
        "expected guard message, got: {msg}"
    );
    assert!(
        msg.contains("#8272"),
        "error message must reference issue #8272: {msg}"
    );

    // Also test archive guard
    tx.execute(
        "DELETE FROM public.event_recommendation_contexts WHERE event_id = $1",
        &[&event_id],
    )
    .await
    .unwrap();

    // Archive the event so it has a non-null JSON with no typed archive row
    tx.execute("DELETE FROM events WHERE id = $1", &[&event_id])
        .await
        .unwrap();

    let history_record_id: i64 = tx
        .query_one(
            "SELECT history_record_id FROM reader_history_events_archive WHERE id = $1",
            &[&event_id],
        )
        .await
        .unwrap()
        .get(0);

    tx.execute(
        "DELETE FROM public.reader_history_event_recommendation_contexts WHERE history_record_id = $1",
        &[&history_record_id],
    )
    .await
    .unwrap();

    let err = tx.batch_execute(&recopy_sql()).await.unwrap_err();
    let msg = err.to_string();
    assert!(
        msg.contains("refusing to drop reader_history_events_archive.recommendation_context"),
        "expected archive guard message, got: {msg}"
    );
    assert!(
        msg.contains("#8272"),
        "error message must reference issue #8272: {msg}"
    );

    tx.rollback().await.unwrap();
}