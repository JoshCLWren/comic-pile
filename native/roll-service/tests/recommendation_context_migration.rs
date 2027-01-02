#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #8272 release 2 of 2: drop the recommendation context JSON columns.
//!
//! Release 1 (#8363, U1798775356) added the typed tables, copied every stored
//! JSON value into them, and made archiving dual-write/dual-read the typed copy
//! while both legacy `recommendation_context` JSON columns stayed intact as the
//! rollback copy. Release 2 (U1798881364) re-ran the copy, refuses to drop
//! while any non-null JSON value lacks a typed row or fails reconstruction,
//! drops both JSON columns, and makes the archive row-json reader typed-only.

use comicpile_roll_service::db;
use comicpile_roll_service::recommendation_explanation::project_recommendation_context;
use comicpile_roll_service::test_support;

const RELEASE_TWO_SQL: &str = include_str!(
    "../../migrate/migrations/U1798881364__drop_recommendation_context_json_columns.sql"
);

/// Slice the shipped guard DO block out of the release-2 migration so the test
/// runs the exact SQL deployed by release 2 rather than a copy of it.
fn guard_sql() -> String {
    let start = RELEASE_TWO_SQL
        .find("DO $$\nDECLARE\n    missing_live")
        .expect("guard DO block start in migration");
    let rest = &RELEASE_TWO_SQL[start..];
    let end_marker = "END\n$$;";
    let end = rest.find(end_marker).expect("guard DO block end in migration");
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
    assert_eq!(typed_tables, 4, "typed recommendation_context tables must exist");

    let (user_id, thread_ids) = seed_reader(&conn, "rec-ctx-release-two").await;
    let original = context_json(&thread_ids);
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

    // Release 1 wrote typed rows; the delete trigger must archive them via the
    // fallback path (the JSON payload no longer exists).
    conn.execute(
        "INSERT INTO public.event_recommendation_contexts \
             (event_id, context_version, \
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
         VALUES ($1, 2, \
                 $2, NULL, true, '1', \
                 true, 11.25, true, 'light', \
                 true, 'observed_thread', true, 0.8, \
                 true, 5, \
                 true, false, \
                 true, 0.72, \
                 true, 'light', \
                 true, 'default', \
                 true, 0.0, \
                 true, false, \
                 true, false, \
                 true, 'v1-contextual', \
                 true, 'contextual')",
        &[&event_id, &thread_ids[0]],
    )
    .await
    .unwrap();
    for (position, candidate) in [
        (0i32, (thread_ids[0], 0.72f64, "bandwidth_light_favors_low_effort")),
        (1i32, (thread_ids[1], 0.28f64, "effort_unknown_neutral")),
    ] {
        conn.execute(
            "INSERT INTO public.event_recommendation_context_candidate_weights \
                 (event_id, position, candidate_id, weight, reasons, factors) \
             VALUES ($1, $2, $3, $4, ARRAY[$5], ARRAY[$5])",
            &[&event_id, &position, &candidate.0, &candidate.1, &candidate.2],
        )
        .await
        .unwrap();
    }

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

    // Live typed rows cascade with their event.
    let live_typed: i64 = conn
        .query_one(
            "SELECT count(*) FROM public.event_recommendation_contexts WHERE event_id = $1",
            &[&event_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(live_typed, 0, "typed live context cascades with the deleted event");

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

    // Same explanation before and after (acceptance), including order.
    let after = project_recommendation_context(reconstructed.as_ref(), Some("bandwidth"));
    assert_eq!(
        before, after,
        "recommendation explanation must be identical before and after the release-2 drop"
    );

    // The typed reconstruction is semantically identical to the original JSON,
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

    // Deleting the subjects leaves the archive readable: archived candidate
    // ids and selected-candidate ids are foreign keys, so only the dead links
    // are nulled.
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
    let after = project_recommendation_context(row.get("recommendation_context"), Some("bandwidth"));
    assert_eq!(
        before, after,
        "archived typed context survives deleting its subjects"
    );
}

#[tokio::test]
async fn release_two_guard_refuses_untyped_or_mismatched_json() {
    let state = test_support::test_state(1)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let _guard = test_support::reset_for_test(&state).await;
    let db_name: String = db::checkout(&state)
        .await
        .expect("connection")
        .query_one("SELECT current_database()", &[])
        .await
        .unwrap()
        .get(0);

    let base_url = std::env::var("RUST_ROLL_TEST_DATABASE_URL")
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let base = base_url
        .rsplit_once('/')
        .map(|(prefix, _)| prefix.to_string())
        .unwrap_or(base_url);
    let admin_url = format!("{base}/{db_name}");

    // Case 1: a non-null JSON value with no typed row is refused. A non-object
    // value cannot be copied by the release-1 copy step, so the guard must
    // catch it.
    {
        let (mut client, connection) =
            tokio_postgres::connect(&admin_url, tokio_postgres::NoTls)
                .await
                .expect("connect admin");
        tokio::spawn(async move {
            let _ = connection.await;
        });
        let tx = client.transaction().await.expect("tx");
        tx.execute(
            "ALTER TABLE public.events ADD COLUMN IF NOT EXISTS recommendation_context json",
            &[],
        )
        .await
        .unwrap();
        tx.execute(
            "ALTER TABLE public.reader_history_events_archive ADD COLUMN IF NOT EXISTS recommendation_context json",
            &[],
        )
        .await
        .unwrap();
        let user_id: i32 = tx
            .query_one(
                "INSERT INTO users (username, email, password_hash) \
                 VALUES ('rec-ctx-guard-a', 'rec-ctx-guard-a@example.com', 'hash') \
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
        let err = tx
            .batch_execute(&guard_sql())
            .await
            .expect_err("guard must refuse an untyped non-null context");
        let msg = err
            .as_db_error()
            .map(|e| e.message().to_string())
            .unwrap_or_else(|| format!("{err:?}"));
        assert!(
            msg.contains("no typed row"),
            "unexpected error: {msg}"
        );
        tx.rollback().await.unwrap();
    }

    // Case 2: a JSON value whose typed row holds different data is refused as
    // a mismatch, never silently accepted.
    {
        let (mut client, connection) =
            tokio_postgres::connect(&admin_url, tokio_postgres::NoTls)
                .await
                .expect("connect admin");
        tokio::spawn(async move {
            let _ = connection.await;
        });
        let tx = client.transaction().await.expect("tx");
        tx.execute(
            "ALTER TABLE public.events ADD COLUMN IF NOT EXISTS recommendation_context json",
            &[],
        )
        .await
        .unwrap();
        tx.execute(
            "ALTER TABLE public.reader_history_events_archive ADD COLUMN IF NOT EXISTS recommendation_context json",
            &[],
        )
        .await
        .unwrap();
        let user_id: i32 = tx
            .query_one(
                "INSERT INTO users (username, email, password_hash) \
                 VALUES ('rec-ctx-guard-b', 'rec-ctx-guard-b@example.com', 'hash') \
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
                 VALUES ('Mismatch Thread', 'comic', 1, 1, 'active', $1, now(), 1, 'in_progress', false) \
                 RETURNING id",
                &[&user_id],
            )
            .await
            .unwrap()
            .get(0);
        let context = serde_json::json!({
            "context_version": 2,
            "selected_candidate": {
                "thread_id": thread_id,
                "issue_id": null,
                "issue_number": null,
                "effort_minutes": null,
                "effort_band": null,
                "effort_source": null,
                "effort_confidence": null,
                "effort_sample_count": null
            },
            "bandwidth": "light"
        });
        let event_id: i32 = tx
            .query_one(
                "INSERT INTO events (type, timestamp, user_id, thread_id, recommendation_context) \
                 VALUES ('roll', now(), $1, $2, $3) RETURNING id",
                &[&user_id, &thread_id, &context],
            )
            .await
            .unwrap()
            .get(0);
        tx.execute(
            "INSERT INTO public.event_recommendation_contexts \
                 (event_id, context_version, sc_thread_id, has_bandwidth, bandwidth) \
             VALUES ($1, 2, $2, true, 'heavy')",
            &[&event_id, &thread_id],
        )
        .await
        .unwrap();
        let err = tx
            .batch_execute(&guard_sql())
            .await
            .expect_err("guard must refuse a JSON/typed mismatch");
        let msg = err
            .as_db_error()
            .map(|e| e.message().to_string())
            .unwrap_or_else(|| format!("{err:?}"));
        assert!(
            msg.contains("does not match its typed row"),
            "unexpected error: {msg}"
        );
        tx.rollback().await.unwrap();
    }

    // Case 3: an archive JSON value with no typed archive row is refused.
    {
        let (mut client, connection) =
            tokio_postgres::connect(&admin_url, tokio_postgres::NoTls)
                .await
                .expect("connect admin");
        tokio::spawn(async move {
            let _ = connection.await;
        });
        let tx = client.transaction().await.expect("tx");
        tx.execute(
            "ALTER TABLE public.events ADD COLUMN IF NOT EXISTS recommendation_context json",
            &[],
        )
        .await
        .unwrap();
        tx.execute(
            "ALTER TABLE public.reader_history_events_archive ADD COLUMN IF NOT EXISTS recommendation_context json",
            &[],
        )
        .await
        .unwrap();
        let user_id: i32 = tx
            .query_one(
                "INSERT INTO users (username, email, password_hash) \
                 VALUES ('rec-ctx-guard-c', 'rec-ctx-guard-c@example.com', 'hash') \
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
                 VALUES ('Archive Guard Thread', 'comic', 1, 1, 'active', $1, now(), 1, 'in_progress', false) \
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
        let bad_history_id: i64 = tx
            .query_one(
                "INSERT INTO reader_history_records (operation, reason) \
                 VALUES ('delete', 'rec-ctx-guard-c') RETURNING id",
                &[],
            )
            .await
            .unwrap()
            .get(0);
        tx.batch_execute("SET comic_pile.reader_history_maintenance = 'on'")
            .await
            .unwrap();
        tx.execute(
            "INSERT INTO reader_history_events_archive \
                 (history_record_id, reason, archived_at, id, type, timestamp, recommendation_context) \
             VALUES ($1, 'rec-ctx-guard-c', now(), $2, 'roll', now(), '\"orphan\"'::json)",
            &[&bad_history_id, &event_id],
        )
        .await
        .unwrap();
        let err = tx
            .batch_execute(&guard_sql())
            .await
            .expect_err("guard must refuse an untyped non-null archive context");
        let msg = err
            .as_db_error()
            .map(|e| e.message().to_string())
            .unwrap_or_else(|| format!("{err:?}"));
        assert!(
            msg.contains("archive row(s) hold a non-null context with no typed row"),
            "unexpected error: {msg}"
        );
        tx.rollback().await.unwrap();
    }
}
