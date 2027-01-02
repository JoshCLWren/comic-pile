#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #8372 deploy-fix: pre-backfill repair removes orphan candidate weights that
//! would block U1798775356__recommendation_context_typed_storage.sql.
//!
//! The legacy `recommendation_context` columns were dropped by release 2
//! (U1798881364). These tests exercise the shipped repair and release-1
//! backfill against a simulated pre-release-2 state: the legacy columns are
//! re-added inside a transaction that is rolled back, so the migrated schema
//! is never disturbed.

use comicpile_roll_service::db;
use comicpile_roll_service::test_support;

const REPAIR_SQL: &str = include_str!(
    "../../migrate/migrations/U1798775355__repair_recommendation_context_orphan_candidate_weights.sql"
);
const RELEASE_ONE_SQL: &str = include_str!(
    "../../migrate/migrations/U1798775356__recommendation_context_typed_storage.sql"
);

/// Slice the shipped backfill DO block out of the release-1 migration so the
/// test runs the exact SQL deployed by release 1 rather than a copy of it.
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
    for (position, title) in [
        (1, "Thread A"),
        (2, "Thread B"),
        (3, "Deleted Candidate"),
    ] {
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

fn candidate(
    candidate_id: i32,
    weight: f64,
    reason: &str,
    factor: &str,
) -> serde_json::Value {
    serde_json::json!({
        "candidate_id": candidate_id,
        "weight": weight,
        "reasons": [reason],
        "factors": [factor]
    })
}

fn context_with_weights(
    selected_thread: i32,
    candidate_weights: Vec<serde_json::Value>,
) -> serde_json::Value {
    serde_json::json!({
        "context_version": 2,
        "selected_candidate": {
            "thread_id": selected_thread,
            "issue_id": null,
            "issue_number": "1",
            "effort_minutes": 11.25,
            "effort_band": "light",
            "effort_source": "observed_thread",
            "effort_confidence": 0.8,
            "effort_sample_count": 5
        },
        "candidate_weights": candidate_weights,
        "selected_weight": 0.6,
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
async fn repair_removes_orphans_and_typed_backfill_succeeds_and_replays() {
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
    let (user_id, threads) = seed_reader(conn, "rec-ctx-orphan-repair").await;
    let (thread_a, thread_b, deleted_thread) = (threads[0], threads[1], threads[2]);

    let valid_a = candidate(thread_a, 0.6, "reason_a", "factor_a");
    let valid_b = candidate(thread_b, 0.3, "reason_b", "factor_b");
    let orphan = candidate(deleted_thread, 0.1, "orphan_reason", "orphan_factor");

    // Object-stored context with the orphan in the middle.
    let original_a = context_with_weights(
        thread_a,
        vec![orphan.clone(), valid_a.clone(), valid_b.clone()],
    );
    let expected_a = context_with_weights(thread_a, vec![valid_a.clone(), valid_b.clone()]);

    // JSON-string-encoded-object context with the orphan between valid entries.
    let original_b = context_with_weights(
        thread_b,
        vec![valid_b.clone(), orphan.clone(), valid_a.clone()],
    );
    let expected_b = context_with_weights(thread_b, vec![valid_b.clone(), valid_a.clone()]);
    let encoded_b = serde_json::Value::String(serde_json::to_string(&original_b).unwrap());

    let event_a: i32 = conn
        .query_one(
            "INSERT INTO events (type, timestamp, user_id, thread_id, recommendation_context) \
             VALUES ('roll', now(), $1, $2, $3) RETURNING id",
            &[&user_id, &thread_a, &original_a],
        )
        .await
        .unwrap()
        .get(0);
    let event_b: i32 = conn
        .query_one(
            "INSERT INTO events (type, timestamp, user_id, thread_id, recommendation_context) \
             VALUES ('roll', now(), $1, $2, $3) RETURNING id",
            &[&user_id, &thread_b, &encoded_b],
        )
        .await
        .unwrap()
        .get(0);
    let event_without_context: i32 = conn
        .query_one(
            "INSERT INTO events (type, timestamp, user_id, thread_id) \
             VALUES ('roll', now(), $1, $2) RETURNING id",
            &[&user_id, &thread_a],
        )
        .await
        .unwrap()
        .get(0);

    // Delete the candidate thread after the contexts were recorded.
    conn.execute("DELETE FROM threads WHERE id = $1", &[&deleted_thread])
        .await
        .unwrap();

    // Production refusal reproduced before repair.
    let err = conn
        .batch_execute(&backfill_sql())
        .await
        .expect_err("orphan candidate weight must block the typed backfill");
    let msg = err
        .as_db_error()
        .map(|e| e.message().to_string())
        .unwrap_or_else(|| format!("{err:?}"));
    assert!(
        msg.contains("references a missing thread"),
        "unexpected error: {msg}"
    );

    conn.batch_execute(REPAIR_SQL).await.unwrap();

    let stored_a_text: String = conn
        .query_one(
            "SELECT recommendation_context::text FROM events WHERE id = $1",
            &[&event_a],
        )
        .await
        .unwrap()
        .get(0);
    let stored_a: serde_json::Value = serde_json::from_str(&stored_a_text).unwrap();
    assert_eq!(
        stored_a, expected_a,
        "object context must keep valid candidates in order and every other field"
    );

    let stored_b_row = conn
        .query_one(
            "SELECT jsonb_typeof(recommendation_context::jsonb)::text, \
                    recommendation_context::text \
             FROM events WHERE id = $1",
            &[&event_b],
        )
        .await
        .unwrap();
    assert_eq!(
        stored_b_row.get::<_, String>(0),
        "string",
        "string-encoded context must keep its stored shape"
    );
    let outer_b: serde_json::Value =
        serde_json::from_str(&stored_b_row.get::<_, String>(1)).unwrap();
    let inner_b = outer_b
        .as_str()
        .expect("string-encoded context remains a JSON string");
    let stored_b: serde_json::Value = serde_json::from_str(inner_b).unwrap();
    assert_eq!(
        stored_b, expected_b,
        "string-encoded context must keep valid candidates in order and every other field"
    );

    let rows = conn
        .query_one(
            "SELECT (SELECT count(*) FROM events WHERE id IN ($1, $2, $3)), \
                    (SELECT count(*) FROM events WHERE id = $3 AND recommendation_context IS NULL)",
            &[&event_a, &event_b, &event_without_context],
        )
        .await
        .unwrap();
    assert_eq!(rows.get::<_, i64>(0), 3, "every event row is preserved");
    assert_eq!(
        rows.get::<_, i64>(1),
        1,
        "null context stays null and row stays present"
    );

    // The repaired rows now pass the shipped release-1 backfill.
    conn.batch_execute(&backfill_sql()).await.unwrap();

    let context_a = conn
        .query_one(
            "SELECT context_version, sc_thread_id, sc_issue_number, bandwidth \
             FROM public.event_recommendation_contexts WHERE event_id = $1",
            &[&event_a],
        )
        .await
        .unwrap();
    assert_eq!(context_a.get::<_, i32>(0), 2);
    assert_eq!(context_a.get::<_, i32>(1), thread_a);
    assert_eq!(
        context_a.get::<_, Option<String>>(2).as_deref(),
        Some("1")
    );
    assert_eq!(
        context_a.get::<_, Option<String>>(3).as_deref(),
        Some("light")
    );

    let context_b = conn
        .query_one(
            "SELECT context_version, sc_thread_id \
             FROM public.event_recommendation_contexts WHERE event_id = $1",
            &[&event_b],
        )
        .await
        .unwrap();
    assert_eq!(context_b.get::<_, i32>(0), 2);
    assert_eq!(context_b.get::<_, i32>(1), thread_b);

    let weights_a = conn
        .query(
            "SELECT position, candidate_id, weight, reasons, factors \
             FROM public.event_recommendation_context_candidate_weights \
             WHERE event_id = $1 ORDER BY position",
            &[&event_a],
        )
        .await
        .unwrap();
    assert_eq!(weights_a.len(), 2);
    assert_eq!(weights_a[0].get::<_, i32>(0), 0);
    assert_eq!(weights_a[0].get::<_, i32>(1), thread_a);
    assert_eq!(weights_a[0].get::<_, f64>(2), 0.6);
    assert_eq!(
        weights_a[0].get::<_, Vec<String>>(3),
        vec!["reason_a".to_string()]
    );
    assert_eq!(
        weights_a[0].get::<_, Vec<String>>(4),
        vec!["factor_a".to_string()]
    );
    assert_eq!(weights_a[1].get::<_, i32>(0), 1);
    assert_eq!(weights_a[1].get::<_, i32>(1), thread_b);
    assert_eq!(weights_a[1].get::<_, f64>(2), 0.3);

    let weights_b = conn
        .query(
            "SELECT position, candidate_id \
             FROM public.event_recommendation_context_candidate_weights \
             WHERE event_id = $1 ORDER BY position",
            &[&event_b],
        )
        .await
        .unwrap();
    assert_eq!(weights_b.len(), 2);
    assert_eq!(weights_b[0].get::<_, i32>(0), 0);
    assert_eq!(weights_b[0].get::<_, i32>(1), thread_b);
    assert_eq!(weights_b[1].get::<_, i32>(0), 1);
    assert_eq!(weights_b[1].get::<_, i32>(1), thread_a);

    // Repair and release-1 backfill replay idempotently.
    conn.batch_execute(REPAIR_SQL).await.unwrap();
    conn.batch_execute(&backfill_sql()).await.unwrap();
    let replay_counts = conn
        .query_one(
            "SELECT (SELECT count(*) FROM public.event_recommendation_contexts \
                      WHERE event_id IN ($1, $2)), \
                    (SELECT count(*) FROM public.event_recommendation_context_candidate_weights \
                      WHERE event_id IN ($1, $2))",
            &[&event_a, &event_b],
        )
        .await
        .unwrap();
    assert_eq!(replay_counts.get::<_, i64>(0), 2);
    assert_eq!(replay_counts.get::<_, i64>(1), 4);
    let stored_a_replay: String = conn
        .query_one(
            "SELECT recommendation_context::text FROM events WHERE id = $1",
            &[&event_a],
        )
        .await
        .unwrap()
        .get(0);
    let stored_a_replay: serde_json::Value = serde_json::from_str(&stored_a_replay).unwrap();
    assert_eq!(stored_a_replay, expected_a);
    tx.rollback().await.unwrap();
}

#[tokio::test]
async fn repair_preserves_malformed_shapes_so_backfill_guards_still_refuse() {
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
    let (user_id, threads) = seed_reader(conn, "rec-ctx-orphan-malformed").await;
    let (thread_a, deleted_thread) = (threads[0], threads[2]);

    let valid_a = candidate(thread_a, 0.6, "reason_a", "factor_a");
    let orphan = candidate(deleted_thread, 0.1, "orphan_reason", "orphan_factor");

    // Unknown top-level key: repair may drop the orphan weight but must keep
    // the unknown key so the shape guard still refuses the row.
    let mut bad_top_level = context_with_weights(thread_a, vec![orphan.clone(), valid_a.clone()]);
    bad_top_level["unexpected_key"] = serde_json::json!(true);
    let bad_top_event: i32 = conn
        .query_one(
            "INSERT INTO events (type, timestamp, user_id, thread_id, recommendation_context) \
             VALUES ('roll', now(), $1, $2, $3) RETURNING id",
            &[&user_id, &thread_a, &bad_top_level],
        )
        .await
        .unwrap()
        .get(0);

    // Unknown key inside an otherwise candidate-shaped entry that also names a
    // missing thread: it is malformed, so repair must not silently drop it.
    let malformed_candidate = serde_json::json!({
        "candidate_id": deleted_thread,
        "weight": 0.1,
        "reasons": ["orphan_reason"],
        "factors": ["orphan_factor"],
        "unexpected_candidate_key": true
    });
    let bad_candidate_context = context_with_weights(
        thread_a,
        vec![malformed_candidate.clone(), valid_a.clone()],
    );
    let bad_candidate_event: i32 = conn
        .query_one(
            "INSERT INTO events (type, timestamp, user_id, thread_id, recommendation_context) \
             VALUES ('roll', now(), $1, $2, $3) RETURNING id",
            &[&user_id, &thread_a, &bad_candidate_context],
        )
        .await
        .unwrap()
        .get(0);

    conn.execute("DELETE FROM threads WHERE id = $1", &[&deleted_thread])
        .await
        .unwrap();

    conn.batch_execute(REPAIR_SQL).await.unwrap();

    let top_text: String = conn
        .query_one(
            "SELECT recommendation_context::text FROM events WHERE id = $1",
            &[&bad_top_event],
        )
        .await
        .unwrap()
        .get(0);
    let top: serde_json::Value = serde_json::from_str(&top_text).unwrap();
    assert_eq!(top["unexpected_key"], serde_json::json!(true));
    assert_eq!(
        top["candidate_weights"],
        serde_json::json!([valid_a.clone()]),
        "the well-formed orphan weight is removed while the unknown key stays"
    );

    let candidate_text: String = conn
        .query_one(
            "SELECT recommendation_context::text FROM events WHERE id = $1",
            &[&bad_candidate_event],
        )
        .await
        .unwrap()
        .get(0);
    let candidate_ctx: serde_json::Value = serde_json::from_str(&candidate_text).unwrap();
    assert_eq!(
        candidate_ctx["candidate_weights"],
        serde_json::json!([malformed_candidate.clone(), valid_a.clone()]),
        "malformed candidate entry must be preserved untouched"
    );

    let err = conn
        .batch_execute(&backfill_sql())
        .await
        .expect_err("truly malformed shapes must still be refused after repair");
    let msg = err
        .as_db_error()
        .map(|e| e.message().to_string())
        .unwrap_or_else(|| format!("{err:?}"));
    assert!(
        msg.contains("does not match the pinned shape"),
        "unexpected error: {msg}"
    );
    let copied = conn
        .query_one(
            "SELECT (SELECT count(*) FROM public.event_recommendation_contexts), \
                    (SELECT count(*) FROM public.event_recommendation_context_candidate_weights)",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(
        copied.get::<_, i64>(0),
        0,
        "guard must copy no typed contexts when it refuses"
    );
    assert_eq!(
        copied.get::<_, i64>(1),
        0,
        "guard must copy no typed candidate weights when it refuses"
    );
    tx.rollback().await.unwrap();
}

#[tokio::test]
async fn repair_noops_when_source_column_is_absent() {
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
    tx.batch_execute(REPAIR_SQL)
        .await
        .expect("repair must no-op when the released schema has dropped the source column");
    tx.rollback().await.unwrap();
}
