#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #8272 release 1 of 2: additive typed storage for recommendation_context.
//!
//! Release 1 is additive: typed tables + backfill + dual-read/dual-write
//! archive functions; the legacy JSON columns stayed intact for release 2,
//! which dropped them (U1798881364). These tests exercise the shipped
//! release-1 backfill against a simulated pre-release-2 state: the legacy
//! columns are re-added inside a transaction that is rolled back, so the
//! migrated schema is never disturbed.

use comicpile_roll_service::db;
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

async fn seed_reader(
    conn: &impl tokio_postgres::GenericClient,
    name: &str,
) -> (i32, Vec<i32>) {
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

/// Run the shipped backfill inside a savepoint so its expected refusal does not
/// abort the surrounding transaction; returns the error message.
async fn backfill_refusal(
    conn: &tokio_postgres::Transaction<'_>,
    sql: &str,
) -> String {
    conn.batch_execute("SAVEPOINT backfill_refusal").await.unwrap();
    let err = conn
        .batch_execute(sql)
        .await
        .expect_err("backfill must refuse");
    conn.batch_execute("ROLLBACK TO SAVEPOINT backfill_refusal")
        .await
        .unwrap();
    err.as_db_error()
        .map(|e| e.message().to_string())
        .unwrap_or_else(|| format!("{err:?}"))
}

#[tokio::test]
async fn release_one_backfill_refuses_bad_shapes_and_preserves_existing_typed_rows() {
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
    let conn = &tx;
    let (user_id, thread_ids) = seed_reader(conn, "rec-ctx-guards").await;

    // Guard: a malformed live shape is refused and nothing is copied.
    let mut bad = context_json(&thread_ids);
    bad["unexpected_key"] = serde_json::json!(true);
    let bad_event: i32 = conn
        .query_one(
            "INSERT INTO events (type, timestamp, user_id, thread_id, recommendation_context) \
             VALUES ('roll', now(), $1, $2, $3) RETURNING id",
            &[&user_id, &thread_ids[0], &bad],
        )
        .await
        .unwrap()
        .get(0);
    let msg = backfill_refusal(conn, &backfill_sql()).await;
    assert!(
        msg.contains("does not match the pinned shape"),
        "unexpected error: {msg}"
    );
    let copied: i64 = conn
        .query_one(
            "SELECT count(*) FROM public.event_recommendation_contexts WHERE event_id = $1",
            &[&bad_event],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(copied, 0, "guard must copy nothing when it refuses");

    // Guard: a live candidate weight naming a missing thread is refused.
    let missing_thread = serde_json::json!({
        "context_version": 2,
        "selected_candidate": {
            "thread_id": thread_ids[0],
            "issue_id": null,
            "issue_number": null,
            "effort_minutes": null,
            "effort_band": "unknown",
            "effort_source": "unknown",
            "effort_confidence": 0.0,
            "effort_sample_count": 0
        },
        "candidate_weights": [
            {"candidate_id": 2_000_000_000i64, "weight": 1.0, "reasons": [], "factors": []}
        ]
    });
    conn.execute(
        "UPDATE events SET recommendation_context = $2 WHERE id = $1",
        &[&bad_event, &missing_thread],
    )
    .await
    .unwrap();
    let msg = backfill_refusal(conn, &backfill_sql()).await;
    assert!(
        msg.contains("references a missing thread"),
        "unexpected error: {msg}"
    );
    let copied: i64 = conn
        .query_one(
            "SELECT count(*) FROM public.event_recommendation_contexts WHERE event_id = $1",
            &[&bad_event],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(copied, 0, "missing-thread guard must copy nothing");
    conn.execute(
        "UPDATE events SET recommendation_context = NULL WHERE id = $1",
        &[&bad_event],
    )
    .await
    .unwrap();

    // Guard: a malformed archive shape is refused and nothing is copied.
    let bad_history_id: i64 = conn
        .query_one(
            "INSERT INTO reader_history_records (operation, reason) \
             VALUES ('delete', 'rec-ctx-bad-archive') RETURNING id",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    conn.batch_execute("SET comic_pile.reader_history_maintenance = 'on'")
        .await
        .unwrap();
    // Reference a live event so the archive FK holds while the archive shape is malformed.
    conn.execute(
        "INSERT INTO reader_history_events_archive \
             (history_record_id, reason, archived_at, id, type, timestamp, recommendation_context) \
         VALUES ($1, 'rec-ctx-bad-archive', now(), $3, 'roll', now(), $2)",
        &[&bad_history_id, &bad, &bad_event],
    )
    .await
    .unwrap();
    let msg = backfill_refusal(conn, &backfill_sql()).await;
    assert!(
        msg.contains("archive rows hold a non-null value that does not match the pinned shape"),
        "unexpected error: {msg}"
    );
    let copied: i64 = conn
        .query_one(
            "SELECT count(*) FROM public.reader_history_event_recommendation_contexts \
             WHERE history_record_id = $1",
            &[&bad_history_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(copied, 0, "archive guard must copy nothing");
    conn.execute(
        "DELETE FROM reader_history_records WHERE id = $1",
        &[&bad_history_id],
    )
    .await
    .unwrap();

    // Historical null and absent values: a JSON null context copies as nothing
    // and is not an error; a v1 context (context_version + selected_candidate
    // only) copies completely.
    let null_event: i32 = conn
        .query_one(
            "INSERT INTO events (type, timestamp, user_id, thread_id, recommendation_context) \
             VALUES ('roll', now(), $1, $2, 'null'::json) RETURNING id",
            &[&user_id, &thread_ids[0]],
        )
        .await
        .unwrap()
        .get(0);
    let v1_context = serde_json::json!({
        "context_version": 1,
        "selected_candidate": {
            "thread_id": thread_ids[0],
            "issue_id": null,
            "issue_number": null,
            "effort_minutes": null,
            "effort_band": null,
            "effort_source": null,
            "effort_confidence": null,
            "effort_sample_count": null
        }
    });
    let v1_event: i32 = conn
        .query_one(
            "INSERT INTO events (type, timestamp, user_id, thread_id, recommendation_context) \
             VALUES ('roll', now(), $1, $2, $3) RETURNING id",
            &[&user_id, &thread_ids[0], &v1_context],
        )
        .await
        .unwrap()
        .get(0);
    conn.batch_execute(&backfill_sql()).await.unwrap();
    let null_copied: i64 = conn
        .query_one(
            "SELECT count(*) FROM public.event_recommendation_contexts WHERE event_id = $1",
            &[&null_event],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(null_copied, 0, "a JSON null context copies as nothing");
    let v1_row = conn
        .query_one(
            "SELECT context_version, has_bandwidth, has_candidate_weights, \
                    has_selected_weight, has_algorithm_version \
             FROM public.event_recommendation_contexts WHERE event_id = $1",
            &[&v1_event],
        )
        .await
        .unwrap();
    assert_eq!(v1_row.get::<_, i32>(0), 1);
    assert!(!v1_row.get::<_, bool>(1));
    assert!(!v1_row.get::<_, bool>(2));
    assert!(!v1_row.get::<_, bool>(3));
    assert!(!v1_row.get::<_, bool>(4));
    let v1_weights: i64 = conn
        .query_one(
            "SELECT count(*) FROM public.event_recommendation_context_candidate_weights \
             WHERE event_id = $1",
            &[&v1_event],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(v1_weights, 0, "a v1 context carries no candidate weights");

    // Duplicate preservation + idempotency: re-running the backfill never
    // overwrites or duplicates already-migrated typed rows.
    let original = context_json(&thread_ids);
    let event_id: i32 = conn
        .query_one(
            "INSERT INTO events (type, timestamp, user_id, thread_id, recommendation_context) \
             VALUES ('roll', now(), $1, $2, $3) RETURNING id",
            &[&user_id, &thread_ids[0], &original],
        )
        .await
        .unwrap()
        .get(0);
    conn.batch_execute(&backfill_sql()).await.unwrap();
    conn.execute(
        "UPDATE public.event_recommendation_contexts \
         SET bandwidth = 'kept-existing', selected_weight = 0.5 WHERE event_id = $1",
        &[&event_id],
    )
    .await
    .unwrap();
    conn.execute(
        "UPDATE public.event_recommendation_context_candidate_weights \
         SET reasons = ARRAY['kept-reason'] WHERE event_id = $1 AND position = 0",
        &[&event_id],
    )
    .await
    .unwrap();
    conn.batch_execute(&backfill_sql()).await.unwrap();
    let preserved = conn
        .query_one(
            "SELECT bandwidth, selected_weight FROM public.event_recommendation_contexts \
             WHERE event_id = $1",
            &[&event_id],
        )
        .await
        .unwrap();
    assert_eq!(
        preserved.get::<_, Option<String>>(0).as_deref(),
        Some("kept-existing")
    );
    assert_eq!(preserved.get::<_, Option<f64>>(1), Some(0.5));
    let reasons: Vec<String> = conn
        .query_one(
            "SELECT reasons FROM public.event_recommendation_context_candidate_weights \
             WHERE event_id = $1 AND position = 0",
            &[&event_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(reasons, vec!["kept-reason".to_string()]);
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
    tx.rollback().await.unwrap();
}
