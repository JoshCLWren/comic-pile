#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #8272 release 2 of 2: drop the recommendation_context JSON columns.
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
    "../../migrate/migrations/U1798793454__drop_recommendation_context_json_columns.sql"
);

/// Slice the shipped release-2 DO block (the guard + copy + drop) so the test
/// runs the exact SQL deployed by release 2 rather than a copy of it.
fn release_two_do_block() -> String {
    let start_marker = "DO $$\nDECLARE";
    let end_marker = "END\n$$;";
    let start = RELEASE_TWO_SQL
        .find(start_marker)
        .expect("release-2 DO block start in migration");
    let rest = &RELEASE_TWO_SQL[start..];
    let end = rest
        .find(end_marker)
        .expect("release-2 DO block end in migration");
    rest[..end + end_marker.len()].to_string()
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

#[tokio::test]
async fn release_two_drops_json_columns_and_serves_typed_context() {
    let state = test_support::test_state(1)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let _guard = test_support::reset_for_test(&state).await;
    let conn = db::checkout(&state).await.expect("connection");

    // Apply release 1 first (which keeps JSON columns)
    conn.batch_execute(
        include_str!("../../migrate/migrations/U1798775356__recommendation_context_typed_storage.sql")
    )
    .await
    .unwrap();

    // Run release 1 backfill to populate typed tables
    let backfill_sql = {
        let start_marker = "DO $$\nDECLARE";
        let end_marker = "RAISE NOTICE 'recommendation_context backfill: copied live context rows, copied % archive candidate-weight rows', copied_archive;\nEND\n$$;";
        let sql = include_str!("../../migrate/migrations/U1798775356__recommendation_context_typed_storage.sql");
        let start = sql.find(start_marker).expect("backfill DO block start");
        let rest = &sql[start..];
        let end = rest.find(end_marker).expect("backfill DO block end");
        rest[..end + end_marker.len()].to_string()
    };
    conn.batch_execute(&backfill_sql).await.unwrap();

    // Now apply release 2
    conn.batch_execute(&release_two_do_block()).await.unwrap();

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

    let (user_id, thread_ids) = seed_reader(&conn, "rec-ctx-user-r2").await;
    let original = context_json(&thread_ids);
    let before = project_recommendation_context(Some(&original), Some("bandwidth"));

    // Create a typed row directly (no JSON column exists in release 2)
    let event_id: i32 = conn
        .query_one(
            "INSERT INTO events (type, timestamp, user_id, thread_id) \
             VALUES ('roll', now(), $1, $2) RETURNING id",
            &[&user_id, &thread_ids[0]],
        )
        .await
        .unwrap()
        .get(0);

    conn.execute(
        "INSERT INTO public.event_recommendation_contexts \
             (event_id, context_version, sc_thread_id, sc_issue_id, sc_has_issue_number, \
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
              has_control_mode, control_mode) \
         VALUES ($1, 2, $2, NULL, true, '1', true, 11.25, true, 'light', \
                 true, 'observed_thread', true, 0.8, true, 5, \
                 true, false, true, 0.72, true, 'light', true, 'default', \
                 true, 0.0, true, false, true, false, true, 'v1-contextual', \
                 true, 'contextual')",
        &[&event_id, &thread_ids[0]],
    )
    .await
    .unwrap();
    for (position, candidate_thread_id) in thread_ids.iter().enumerate() {
        conn.execute(
            "INSERT INTO public.event_recommendation_context_candidate_weights \
                 (event_id, position, candidate_id, weight, reasons, factors) \
             VALUES ($1, $2, $3, 0.72, ARRAY['bandwidth_light_favors_low_effort'], ARRAY['bandwidth_light_favors_low_effort'])",
            &[&event_id, &(position as i32), candidate_thread_id],
        )
        .await
        .unwrap();
    }

    // The delete trigger archives the event the way production does. It must
    // preserve the typed context without manual repair.
    conn.execute("DELETE FROM events WHERE id = $1", &[&event_id])
        .await
        .unwrap();

    let history_record_id: i64 = conn
        .query_one(
            "SELECT history_record_id \
             FROM reader_history_events_archive WHERE id = $1",
            &[&event_id],
        )
        .await
        .unwrap()
        .get(0);

    let archived_context_rows: i64 = conn
        .query_one(
            "SELECT count(*) \
             FROM reader_history_event_recommendation_contexts \
             WHERE history_record_id = $1",
            &[&history_record_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        archived_context_rows, 1,
        "delete/archive must copy typed context with no manual repair"
    );

    // Exact typed values and candidate order preserved.
    let typed = conn
        .query_one(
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
             FROM reader_history_event_recommendation_contexts \
             WHERE history_record_id = $1",
            &[&history_record_id],
        )
        .await
        .unwrap();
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
             FROM public.reader_history_event_recommendation_context_candidate_weights \
             WHERE history_record_id = $1 ORDER BY position",
            &[&history_record_id],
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

    // The archive row-json reader serves the context from typed storage, with
    // no JSON fallback column left to read.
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

    // Live typed rows cascade with their event.
    let event_id_2: i32 = conn
        .query_one(
            "INSERT INTO events (type, timestamp, user_id, thread_id) \
             VALUES ('roll', now(), $1, $2) RETURNING id",
            &[&user_id, &thread_ids[1]],
        )
        .await
        .unwrap()
        .get(0);
    conn.execute(
        "INSERT INTO public.event_recommendation_contexts \
             (event_id, context_version, sc_thread_id, sc_issue_id, sc_has_issue_number, \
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
              has_control_mode, control_mode) \
         VALUES ($1, 2, $2, NULL, true, '1', true, 11.25, true, 'light', \
                 true, 'observed_thread', true, 0.8, true, 5, \
                 true, false, true, 0.72, true, 'light', true, 'default', \
                 true, 0.0, true, false, true, false, true, 'v1-contextual', \
                 true, 'contextual')",
        &[&event_id_2, &thread_ids[1]],
    )
    .await
    .unwrap();
    conn.execute("DELETE FROM events WHERE id = $1", &[&event_id_2])
        .await
        .unwrap();
    let gone: i64 = conn
        .query_one(
            "SELECT count(*) FROM public.event_recommendation_contexts \
             WHERE event_id = $1",
            &[&event_id_2],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(gone, 0, "typed live context cascades with the deleted event");

    // Deleting the subjects leaves the archive readable: archived candidate
    // thread ids name deleted rows and stay plain columns, so no FK trips on
    // the cascade and the archived row still serves its typed context.
    conn.execute("DELETE FROM threads WHERE id = $1", &[&thread_ids[0]])
        .await
        .unwrap();
    conn.execute("DELETE FROM threads WHERE id = $1", &[&thread_ids[1]])
        .await
        .unwrap();
    conn.execute("DELETE FROM users WHERE id = $1", &[&user_id])
        .await
        .unwrap();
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
        row["recommendation_context"]["algorithm_version"],
        "v1-contextual",
        "archived typed context survives deleting its subjects"
    );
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

    // Apply release 1 first
    tx.batch_execute(
        include_str!("../../migrate/migrations/U1798775356__recommendation_context_typed_storage.sql")
    )
    .await
    .unwrap();

    // Simulate the pre-drop shape: a non-null JSON value with no typed row.
    tx.execute(
        "ALTER TABLE public.events ADD COLUMN recommendation_context json",
        &[],
    )
    .await
    .unwrap();
    tx.execute(
        "ALTER TABLE public.reader_history_events_archive ADD COLUMN recommendation_context json",
        &[],
    )
    .await
    .unwrap();

    let user_id: i32 = tx
        .query_one(
            "INSERT INTO users (username, email, password_hash) \
             VALUES ('rec-ctx-guard', 'rec-ctx-guard@example.com', 'hash') \
             RETURNING id",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    let thread_id: i32 = tx
        .query_one(
            "INSERT INTO threads (title, format, issues_remaining, queue_position, \
                 status, user_id, created_at, total_issues, reading_progress, is_blocked) \
             VALUES ('Guard Thread', 'comic', 1, 1, 'active', $1, now(), 1, 'in_progress', false) \
             RETURNING id",
            &[&user_id],
        )
        .await
        .unwrap()
        .get(0);
    tx.execute(
        "INSERT INTO events (type, timestamp, user_id, thread_id, recommendation_context) \
         VALUES ('roll', now(), $1, $2, '\"orphan\"'::json)",
        &[&user_id, &thread_id],
    )
    .await
    .unwrap();

    // The release-2 guard refuses to drop when a non-null JSON value has no
    // typed row (acceptance: "refuses if one would be"). A non-object value is
    // not copied by the release-1 copy step, so the guard must catch it.
    let err = tx
        .batch_execute(&release_two_do_block())
        .await
        .expect_err("guard must refuse an untyped non-null context");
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

#[tokio::test]
async fn release_two_archive_refuses_when_archive_has_orphan_json() {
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

    // Apply release 1 first
    tx.batch_execute(
        include_str!("../../migrate/migrations/U1798775356__recommendation_context_typed_storage.sql")
    )
    .await
    .unwrap();

    // Simulate the pre-drop shape in archive: a non-null JSON value with no typed row.
    tx.execute(
        "ALTER TABLE public.events ADD COLUMN recommendation_context json",
        &[],
    )
    .await
    .unwrap();
    tx.execute(
        "ALTER TABLE public.reader_history_events_archive ADD COLUMN recommendation_context json",
        &[],
    )
    .await
    .unwrap();

    let user_id: i32 = tx
        .query_one(
            "INSERT INTO users (username, email, password_hash) \
             VALUES ('rec-ctx-guard-archive', 'rec-ctx-guard-archive@example.com', 'hash') \
             RETURNING id",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    let thread_id: i32 = tx
        .query_one(
            "INSERT INTO threads (title, format, issues_remaining, queue_position, \
                 status, user_id, created_at, total_issues, reading_progress, is_blocked) \
             VALUES ('Guard Archive Thread', 'comic', 1, 1, 'active', $1, now(), 1, 'in_progress', false) \
             RETURNING id",
            &[&user_id],
        )
        .await
        .unwrap()
        .get(0);
    let event_id: i32 = tx
        .query_one(
            "INSERT INTO events (type, timestamp, user_id, thread_id) \
             VALUES ('roll', now(), $1, $2) RETURNING id",
            &[&user_id, &thread_id],
        )
        .await
        .unwrap()
        .get(0);

    // Delete the event so it goes to archive, then manually insert an orphan
    // JSON context in the archive row with no typed copy.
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
        "UPDATE reader_history_events_archive SET recommendation_context = '{\"orphan\":true}'::json WHERE history_record_id = $1",
        &[&history_record_id],
    )
    .await
    .unwrap();

    // The release-2 guard must refuse to drop the archive column.
    let err = tx
        .batch_execute(&release_two_do_block())
        .await
        .expect_err("guard must refuse an untyped non-null archive context");
    let msg = err
        .as_db_error()
        .map(|e| e.message().to_string())
        .unwrap_or_else(|| format!("{err:?}"));
    assert!(
        msg.contains("refusing to drop reader_history_events_archive.recommendation_context"),
        "unexpected error: {msg}"
    );

    tx.rollback().await.unwrap();
}