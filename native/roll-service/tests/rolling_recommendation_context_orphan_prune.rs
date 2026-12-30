#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #8305 deploy-fix: pre-backfill prune removes orphan candidate ids that would
//! block U1798563259__rolling_recommendation_context_typed_storage.sql.

use comicpile_roll_service::db;
use comicpile_roll_service::test_support;

const PRUNE_SQL: &str = include_str!(
    "../../migrate/migrations/U1798563258__prune_orphan_rolling_recommendation_candidates.sql"
);

#[tokio::test]
async fn prune_removes_orphan_candidate_ids_and_preserves_valid_candidates() {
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

    // The JSON column is still present (the drop is deferred, #8305); the
    // prune reads it exactly as it did before release 1.
    tx.execute(
        "ALTER TABLE public.events ADD COLUMN IF NOT EXISTS rolling_recommendation_context json",
        &[],
    )
    .await
    .unwrap();

    let user_id: i32 = tx
        .query_one(
            "INSERT INTO users (username, email, password_hash) \
             VALUES ('rolling-orphan-prune', 'rolling-orphan-prune@example.com', 'hash') \
             RETURNING id",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    let live_thread: i32 = tx
        .query_one(
            "INSERT INTO threads (title, format, issues_remaining, queue_position, \
                 status, user_id, created_at, total_issues, reading_progress, is_blocked) \
             VALUES ('Live Candidate', 'comic', 1, 1, 'active', $1, now(), 1, 'in_progress', false) \
             RETURNING id",
            &[&user_id],
        )
        .await
        .unwrap()
        .get(0);
    let deleted_thread: i32 = tx
        .query_one(
            "INSERT INTO threads (title, format, issues_remaining, queue_position, \
                 status, user_id, created_at, total_issues, reading_progress, is_blocked) \
             VALUES ('Deleted Candidate', 'comic', 1, 2, 'active', $1, now(), 1, 'in_progress', false) \
             RETURNING id",
            &[&user_id],
        )
        .await
        .unwrap()
        .get(0);

    let context = serde_json::json!({
        "schema_version": 1,
        "algorithm_version": "v1",
        "control_mode": "contextual",
        "die_size": 6,
        "selected_queue_position": 1,
        "selected_index": 0,
        "selection_method": "bandwidth",
        "bounded_candidate_ids": [deleted_thread, live_thread, 999999999]
    });
    let event_id: i32 = tx
        .query_one(
            "INSERT INTO events (type, timestamp, user_id, thread_id, rolling_recommendation_context) \
             VALUES ('roll', now(), $1, $2, $3) RETURNING id",
            &[&user_id, &live_thread, &context],
        )
        .await
        .unwrap()
        .get(0);

    // Delete the thread after the context was written (historical orphan case).
    tx.execute("DELETE FROM threads WHERE id = $1", &[&deleted_thread])
        .await
        .unwrap();

    tx.batch_execute(PRUNE_SQL).await.unwrap();

    let stored: String = tx
        .query_one(
            "SELECT rolling_recommendation_context::text FROM events WHERE id = $1",
            &[&event_id],
        )
        .await
        .unwrap()
        .get(0);
    let stored_json: serde_json::Value = serde_json::from_str(&stored).unwrap();
    assert_eq!(
        stored_json["bounded_candidate_ids"],
        serde_json::json!([live_thread]),
        "orphan candidate ids must be pruned; live candidates preserved in order"
    );
    assert_eq!(stored_json["algorithm_version"], "v1");
    assert_eq!(stored_json["control_mode"], "contextual");

    tx.rollback().await.unwrap();
}

#[tokio::test]
async fn prune_noops_when_source_column_is_absent() {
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
    // Simulate the eventual post-drop shape: no source column present.
    tx.execute(
        "ALTER TABLE public.events DROP COLUMN rolling_recommendation_context",
        &[],
    )
    .await
    .unwrap();
    tx.batch_execute(PRUNE_SQL)
        .await
        .expect("prune must no-op when source column is absent");
    tx.rollback().await.unwrap();
}
