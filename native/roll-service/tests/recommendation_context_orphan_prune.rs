#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #8372 deploy-fix: pre-backfill prune removes orphan candidate weights that would
//! block U1798775356__recommendation_context_typed_storage.sql.

use comicpile_roll_service::db;
use comicpile_roll_service::test_support;

const PRUNE_SQL: &str = include_str!(
    "../../migrate/migrations/U1798794383__prune_orphan_recommendation_context_candidates.sql"
);

#[tokio::test]
async fn prune_removes_orphan_candidate_weights_and_preserves_valid_candidates() {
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

    let user_id: i32 = tx
        .query_one(
            "INSERT INTO users (username, email, password_hash) \
             VALUES ('rec-ctx-orphan-prune', 'rec-ctx-orphan-prune@example.com', 'hash') \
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
        "context_version": 2,
        "selected_candidate": {
            "thread_id": live_thread,
            "issue_id": null,
            "issue_number": "1",
            "effort_minutes": 11.25,
            "effort_band": "light",
            "effort_source": "observed_thread",
            "effort_confidence": 0.8,
            "effort_sample_count": 5
        },
        "candidate_weights": [
            {"candidate_id": deleted_thread, "weight": 0.3, "reasons": ["reason_a"], "factors": ["factor_a"]},
            {"candidate_id": live_thread, "weight": 0.7, "reasons": ["reason_b"], "factors": ["factor_b"]},
            {"candidate_id": 999999999, "weight": 0.5, "reasons": ["reason_c"], "factors": ["factor_c"]}
        ],
        "selected_weight": 0.7,
        "bandwidth": "light",
        "bandwidth_source": "default",
        "bandwidth_confidence": 0.0,
        "random_bypass": false,
        "balanced_neutrality": false,
        "algorithm_version": "v1-contextual",
        "control_mode": "contextual"
    });
    let event_id: i32 = tx
        .query_one(
            "INSERT INTO events (type, timestamp, user_id, thread_id, recommendation_context) \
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
            "SELECT recommendation_context::text FROM events WHERE id = $1",
            &[&event_id],
        )
        .await
        .unwrap()
        .get(0);
    let stored_json: serde_json::Value = serde_json::from_str(&stored).unwrap();
    assert_eq!(
        stored_json["candidate_weights"],
        serde_json::json!([
            {"candidate_id": live_thread, "weight": 0.7, "reasons": ["reason_b"], "factors": ["factor_b"]}
        ]),
        "orphan candidate weights must be pruned; live candidates preserved in order"
    );
    assert_eq!(stored_json["algorithm_version"], "v1-contextual");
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
    // No recommendation_context column present (post-release-2 shape).
    tx.batch_execute(PRUNE_SQL)
        .await
        .expect("prune must no-op when source column is absent");
    tx.rollback().await.unwrap();
}