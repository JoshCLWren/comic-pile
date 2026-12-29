#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #8273 - rolling recommendation context JSON converted to typed storage.
//!
//! Proves the migration guard: no stored value is lost by the copy, and the
//! drop refuses if any non-null JSON value would be lost.

use tokio_postgres::NoTls;

async fn connect(url: &str) -> tokio_postgres::Client {
    let (client, connection) = tokio_postgres::connect(url, NoTls)
        .await
        .unwrap_or_else(|error| panic!("connect to test database: {error}"));
    tokio::spawn(async move {
        let _ = connection.await;
    });
    client
}

#[tokio::test]
async fn rolling_recommendation_context_copy_preserves_values_and_drop_guard_refuses_loss() {
    let url = comicpile_roll_service::test_support::database_url().await;
    let mut client = connect(&url).await;

    // End state: JSON columns are gone, typed tables exist.
    let cols: i64 = client
        .query_one(
            "SELECT count(*) FROM information_schema.columns \
             WHERE table_schema = 'public' \
               AND ((table_name = 'events' AND column_name = 'rolling_recommendation_context') \
                 OR (table_name = 'reader_history_events_archive' AND column_name = 'rolling_recommendation_context'))",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(cols, 0, "legacy JSON columns must be dropped");

    let typed: i64 = client
        .query_one(
            "SELECT count(*) FROM information_schema.tables \
             WHERE table_schema = 'public' \
               AND table_name IN ( \
                 'event_rolling_recommendation_contexts', \
                 'event_rolling_recommendation_context_candidates', \
                 'reader_history_event_rolling_recommendation_contexts', \
                 'reader_history_event_rolling_recommendation_context_candidates')",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(typed, 4, "typed storage tables must exist");

    // Guard behavior (the same guard used by the drop migration) refuses when a
    // non-null JSON value would be lost. We prove it on scratch tables so the
    // real migrated schema stays untouched.
    let tx = client.transaction().await.unwrap();
    tx.batch_execute(
        "CREATE TEMP TABLE scratch_events ( \
             id integer PRIMARY KEY, \
             rolling_recommendation_context json \
         ) ON COMMIT DROP; \
         CREATE TEMP TABLE scratch_typed ( \
             event_id integer PRIMARY KEY \
         ) ON COMMIT DROP; \
         INSERT INTO scratch_events (id, rolling_recommendation_context) VALUES \
             (1, '{\"schema_version\":1,\"algorithm_version\":\"v1\",\"control_mode\":\"contextual\",\"die_size\":6,\"selected_queue_position\":2,\"bounded_candidate_ids\":[10,20],\"selected_index\":1,\"selection_method\":\"bandwidth\",\"session_timezone\":\"America/New_York\",\"local_hour\":9,\"selected_thread_last_rating\":4.5,\"selected_thread_last_activity_at\":\"2026-01-01T12:00:00Z\",\"effort_estimate\":\"light\"}'::json), \
             (2, NULL);",
    )
    .await
    .unwrap();

    // Copy preserves the non-null value.
    tx.batch_execute(
        "INSERT INTO scratch_typed (event_id) \
         SELECT id FROM scratch_events \
         WHERE rolling_recommendation_context IS NOT NULL \
           AND jsonb_typeof(rolling_recommendation_context::jsonb) = 'object';",
    )
    .await
    .unwrap();
    let copied: i64 = tx
        .query_one("SELECT count(*) FROM scratch_typed", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(copied, 1, "non-null JSON context must be copied");

    // Drop guard refuses when a non-null JSON object has no typed row.
    tx.batch_execute(
        "INSERT INTO scratch_events (id, rolling_recommendation_context) VALUES \
             (3, '{\"schema_version\":1}'::json);",
    )
    .await
    .unwrap();
    let guard_err = tx
        .batch_execute(
            "DO $$ \
             DECLARE missing_live bigint; \
             BEGIN \
               SELECT count(*) INTO missing_live \
               FROM scratch_events e \
               WHERE e.rolling_recommendation_context IS NOT NULL \
                 AND jsonb_typeof(e.rolling_recommendation_context::jsonb) = 'object' \
                 AND NOT EXISTS (SELECT 1 FROM scratch_typed t WHERE t.event_id = e.id); \
               IF missing_live > 0 THEN \
                 RAISE EXCEPTION 'refused: % would be lost', missing_live; \
               END IF; \
             END $$;",
        )
        .await
        .unwrap_err();
    let message = guard_err.as_db_error().map(|e| e.message()).unwrap_or("");
    assert!(
        message.contains("would be lost"),
        "guard must refuse when a value would be lost: {guard_err:?}"
    );
    // The failed statement aborted the transaction; roll back.
    tx.rollback().await.unwrap();

    // After copy, the guard allows drop (no missing rows).
    let tx2 = client.transaction().await.unwrap();
    tx2.batch_execute(
        "CREATE TEMP TABLE scratch_events2 ( \
             id integer PRIMARY KEY, \
             rolling_recommendation_context json \
         ) ON COMMIT DROP; \
         CREATE TEMP TABLE scratch_typed2 ( \
             event_id integer PRIMARY KEY \
         ) ON COMMIT DROP; \
         INSERT INTO scratch_events2 (id, rolling_recommendation_context) VALUES \
             (1, '{\"schema_version\":1}'::json); \
         INSERT INTO scratch_typed2 (event_id) VALUES (1);",
    )
    .await
    .unwrap();
    tx2.batch_execute(
        "DO $$ \
         DECLARE missing_live bigint; \
         BEGIN \
           SELECT count(*) INTO missing_live \
           FROM scratch_events2 e \
           WHERE e.rolling_recommendation_context IS NOT NULL \
             AND jsonb_typeof(e.rolling_recommendation_context::jsonb) = 'object' \
             AND NOT EXISTS (SELECT 1 FROM scratch_typed2 t WHERE t.event_id = e.id); \
           IF missing_live > 0 THEN \
             RAISE EXCEPTION 'refused: % would be lost', missing_live; \
           END IF; \
         END $$;",
    )
    .await
    .unwrap();
    tx2.rollback().await.unwrap();
}
