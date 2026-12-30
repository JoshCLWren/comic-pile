#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #8305 deploy-fix: the pending release-2 migration (U1798590683) must
//! accept the legacy shapes release 1 accepted, reconcile the typed copy to
//! exact parity with the JSON, refuse values typed storage cannot represent,
//! and keep both JSON columns until release 1 is live in production.

use comicpile_roll_service::db;
use comicpile_roll_service::test_support;

const RELEASE_TWO_SQL: &str = include_str!(
    "../../migrate/migrations/U1798590683__drop_rolling_recommendation_context_json_columns.sql"
);

#[tokio::test]
async fn release_two_recopy_reconciles_pre_control_mode_legacy_context() {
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

    // The shape production had when the deploy failed (#8305): release 1
    // already copied the legacy rows into typed storage, and the JSON
    // columns still hold the pre-2026-09-18 shape with no control_mode key.
    // The columns are still present because the drop is deferred until
    // release 1 is live, so no shape needs recreating here.

    let user_id: i32 = tx
        .query_one(
            "INSERT INTO users (username, email, password_hash) \
             VALUES ('rolling-context-release-two', \
                     'rolling-context-release-two@example.com', 'hash') \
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
             VALUES ('Legacy Release Two Candidate', 'comic', 1, 1, 'active', $1, \
                     now(), 1, 'in_progress', false) \
             RETURNING id",
            &[&user_id],
        )
        .await
        .unwrap()
        .get(0);

    // Exact pre-control_mode shape: no control_mode key at all.
    let legacy_context = serde_json::json!({
        "schema_version": 1,
        "algorithm_version": "legacy",
        "die_size": 8,
        "selected_queue_position": 44,
        "bounded_candidate_ids": [thread_id],
        "selected_index": 3,
        "selection_method": "momentum",
        "session_timezone": "America/Chicago",
        "local_hour": 22,
        "selected_thread_last_rating": 3.5,
        "selected_thread_last_activity_at": "2026-08-27T12:55:57.371149+00:00",
        "effort_estimate": "light"
    });

    // Live row release 1 already copied (the production failure: the
    // release-2 re-copy re-inserts it, and ON CONFLICT DO NOTHING does not
    // save a NULL control_mode from the NOT NULL constraint). Its candidate
    // list also names a thread deleted after release 1 copied it, so the
    // candidate re-copy must skip that dangling id instead of tripping the
    // candidate FK the same way.
    let mut copied_context = legacy_context.clone();
    copied_context["bounded_candidate_ids"] = serde_json::json!([thread_id, 999999999]);
    let copied_event_id: i32 = tx
        .query_one(
            "INSERT INTO events (type, timestamp, user_id, thread_id, \
                                 rolling_recommendation_context) \
             VALUES ('roll', now(), $1, $2, $3) RETURNING id",
            &[&user_id, &thread_id, &copied_context],
        )
        .await
        .unwrap()
        .get(0);
    tx.execute(
        "INSERT INTO public.event_rolling_recommendation_contexts \
             (event_id, schema_version, algorithm_version, control_mode, \
              die_size, selected_queue_position, selected_index, selection_method) \
         VALUES ($1, 1, 'legacy', 'legacy', 8, 44, 3, 'momentum')",
        &[&copied_event_id],
    )
    .await
    .unwrap();
    tx.execute(
        "INSERT INTO public.event_rolling_recommendation_context_candidates \
             (event_id, position, candidate_thread_id) VALUES ($1, 0, $2)",
        &[&copied_event_id, &thread_id],
    )
    .await
    .unwrap();
    // A stray typed candidate the JSON does not name: reconciliation must
    // remove it, not leave the typed list disagreeing with the JSON.
    tx.execute(
        "INSERT INTO public.event_rolling_recommendation_context_candidates \
             (event_id, position, candidate_thread_id) VALUES ($1, 5, $2)",
        &[&copied_event_id, &thread_id],
    )
    .await
    .unwrap();

    // Live row with no typed copy yet: the re-copy must derive 'legacy'.
    let uncopied_event_id: i32 = tx
        .query_one(
            "INSERT INTO events (type, timestamp, user_id, thread_id, \
                                 rolling_recommendation_context) \
             VALUES ('roll', now(), $1, $2, $3) RETURNING id",
            &[&user_id, &thread_id, &legacy_context],
        )
        .await
        .unwrap()
        .get(0);

    // Double-encoded live row with no typed copy yet (the shape release 1
    // accepted in #8299): the re-copy must normalize and copy it, or the
    // parity guard refuses.
    let double_encoded = serde_json::Value::String(legacy_context.to_string());
    let double_encoded_event_id: i32 = tx
        .query_one(
            "INSERT INTO events (type, timestamp, user_id, thread_id, \
                                 rolling_recommendation_context) \
             VALUES ('roll', now(), $1, $2, $3) RETURNING id",
            &[&user_id, &thread_id, &double_encoded],
        )
        .await
        .unwrap()
        .get(0);

    // Archive row holding the same legacy shape with no typed copy yet.
    let archived_event_id: i32 = tx
        .query_one(
            "INSERT INTO events (type, timestamp, user_id, thread_id) \
             VALUES ('roll', now(), $1, $2) RETURNING id",
            &[&user_id, &thread_id],
        )
        .await
        .unwrap()
        .get(0);
    tx.execute("DELETE FROM events WHERE id = $1", &[&archived_event_id])
        .await
        .unwrap();
    let history_record_id: i64 = tx
        .query_one(
            "SELECT history_record_id FROM reader_history_events_archive \
             WHERE id = $1",
            &[&archived_event_id],
        )
        .await
        .unwrap()
        .get(0);
    tx.execute(
        "SELECT set_config('comic_pile.reader_history_maintenance', 'on', true)",
        &[],
    )
    .await
    .unwrap();
    tx.execute(
        "UPDATE reader_history_events_archive \
         SET rolling_recommendation_context = $1 \
         WHERE history_record_id = $2",
        &[&legacy_context, &history_record_id],
    )
    .await
    .unwrap();
    tx.execute(
        "SELECT set_config('comic_pile.reader_history_maintenance', '', true)",
        &[],
    )
    .await
    .unwrap();

    tx.batch_execute(RELEASE_TWO_SQL)
        .await
        .expect("release 2 must accept pre-control_mode legacy context rows");

    for event_id in [copied_event_id, uncopied_event_id, double_encoded_event_id] {
        let control_mode: String = tx
            .query_one(
                "SELECT control_mode FROM event_rolling_recommendation_contexts \
                 WHERE event_id = $1",
                &[&event_id],
            )
            .await
            .unwrap()
            .get(0);
        assert_eq!(control_mode, "legacy");
    }
    let copied_candidates: Vec<i32> = tx
        .query(
            "SELECT candidate_thread_id \
             FROM event_rolling_recommendation_context_candidates \
             WHERE event_id = $1 ORDER BY position",
            &[&copied_event_id],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| row.get(0))
        .collect();
    assert_eq!(
        copied_candidates,
        vec![thread_id],
        "dangling candidate ids are skipped, valid candidates preserved"
    );

    // The already-copied typed parent omitted every non-null historical
    // optional field present in the JSON; reconciliation must restore them,
    // not pass a mismatch through to the later drop.
    let reconciled = tx
        .query_one(
            "SELECT session_timezone, local_hour, selected_thread_last_rating, \
                    selected_thread_last_activity_at::text, effort_estimate \
             FROM event_rolling_recommendation_contexts WHERE event_id = $1",
            &[&copied_event_id],
        )
        .await
        .unwrap();
    assert_eq!(
        reconciled.get::<_, Option<String>>(0).as_deref(),
        Some("America/Chicago")
    );
    assert_eq!(reconciled.get::<_, Option<i32>>(1), Some(22));
    assert_eq!(reconciled.get::<_, Option<f64>>(2), Some(3.5));
    assert!(
        reconciled
            .get::<_, Option<String>>(3)
            .is_some_and(|v| v.starts_with("2026-08-27 12:55:57")),
        "activity timestamp reconciled from JSON"
    );
    assert_eq!(reconciled.get::<_, Option<String>>(4).as_deref(), Some("light"));

    let archive_control_mode: String = tx
        .query_one(
            "SELECT control_mode \
             FROM reader_history_event_rolling_recommendation_contexts \
             WHERE history_record_id = $1",
            &[&history_record_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(archive_control_mode, "legacy");

    let json_columns: i64 = tx
        .query_one(
            "SELECT count(*) FROM information_schema.columns \
             WHERE table_schema = 'public' \
               AND table_name IN ('events', 'reader_history_events_archive') \
               AND column_name = 'rolling_recommendation_context'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        json_columns, 2,
        "the drop is deferred until release 1 is live; both JSON columns stay"
    );

    tx.rollback().await.unwrap();
}

#[tokio::test]
async fn release_two_refuses_candidate_ids_typed_storage_cannot_represent() {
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

    // A non-number candidate element: release 1 refused these, and silently
    // skipping one here would lose it at the later drop.
    for (label, candidates) in [
        ("string-candidate", serde_json::json!(["not-a-thread"])),
        ("fractional-candidate", serde_json::json!([1.5])),
    ] {
        let tx = client.transaction().await.expect("tx");
        let user_id: i32 = tx
            .query_one(
                "INSERT INTO users (username, email, password_hash) \
                 VALUES ($1, $2, 'hash') RETURNING id",
                &[&label, &format!("{label}@example.com")],
            )
            .await
            .unwrap()
            .get(0);
        let thread_id: i32 = tx
            .query_one(
                "INSERT INTO threads (title, format, issues_remaining, queue_position, \
                     status, user_id, created_at, total_issues, reading_progress, is_blocked) \
                 VALUES ('Invalid Candidate', 'comic', 1, 1, 'active', $1, \
                         now(), 1, 'in_progress', false) RETURNING id",
                &[&user_id],
            )
            .await
            .unwrap()
            .get(0);
        let context = serde_json::json!({
            "schema_version": 1,
            "algorithm_version": "legacy",
            "die_size": 8,
            "selected_queue_position": 1,
            "bounded_candidate_ids": candidates,
            "selected_index": 0,
            "selection_method": "momentum"
        });
        tx.execute(
            "INSERT INTO events (type, timestamp, user_id, thread_id, \
                                 rolling_recommendation_context) \
             VALUES ('roll', now(), $1, $2, $3)",
            &[&user_id, &thread_id, &context],
        )
        .await
        .unwrap();
        let err = tx
            .batch_execute(RELEASE_TWO_SQL)
            .await
            .expect_err("an unrepresentable candidate id must refuse");
        let msg = err
            .as_db_error()
            .map(|e| e.message().to_string())
            .unwrap_or_else(|| format!("{err:?}"));
        assert!(
            msg.contains("candidate id is not an integer"),
            "{label}: unexpected error: {msg}"
        );
        tx.rollback().await.unwrap();
    }
}
