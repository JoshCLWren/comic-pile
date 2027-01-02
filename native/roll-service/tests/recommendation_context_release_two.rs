#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #8272 release 2 of 2: drop the `recommendation_context` JSON columns.
//!
//! The shipped migration refuses to drop while any stored value lacks a faithful
//! typed copy. Once it drops, archiving an event still carries the same context.

use comicpile_roll_service::db;
use comicpile_roll_service::recommendation_explanation::project_recommendation_context;
use serde_json::{json, Value};

#[path = "support/pre_release_two.rs"]
mod pre_release_two;

const RELEASE_ONE_SQL: &str = include_str!(
    "../../migrate/migrations/U1798775356__recommendation_context_typed_storage.sql"
);

fn backfill_sql() -> String {
    let start = RELEASE_ONE_SQL
        .find("DO $$\nDECLARE")
        .expect("backfill DO block start");
    let end_marker = "copied_archive;\nEND\n$$;";
    let rest = &RELEASE_ONE_SQL[start..];
    let end = rest.find(end_marker).expect("backfill DO block end");
    rest[..end + end_marker.len()].to_string()
}

async fn seed_reader(conn: &tokio_postgres::Client, name: &str) -> (i32, i32, i32) {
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
    let mut threads = Vec::new();
    for (position, title) in [(1, "Kept"), (2, "Deleted later")] {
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
        threads.push(thread_id);
    }
    (user_id, threads[0], threads[1])
}

fn context(selected: i32, candidates: &[i32]) -> Value {
    let weights: Vec<Value> = candidates
        .iter()
        .map(|id| json!({"candidate_id": id, "weight": 0.5, "reasons": ["a"], "factors": []}))
        .collect();
    json!({
        "context_version": 2,
        "selected_candidate": {
            "thread_id": selected,
            "issue_id": null,
            "issue_number": "1",
            "effort_minutes": 11.25,
            "effort_band": "light",
            "effort_source": "observed_thread",
            "effort_confidence": 0.1,
            "effort_sample_count": 5
        },
        "candidate_weights": weights,
        "selected_weight": 0.30000000000000004,
        "bandwidth": "light",
        "bandwidth_source": "default",
        "bandwidth_confidence": 0.0,
        "random_bypass": false,
        "algorithm_version": "v1-contextual",
        "control_mode": null
    })
}

async fn add_event(conn: &tokio_postgres::Client, user: i32, thread: i32, ctx: &Value) -> i32 {
    conn.query_one(
        "INSERT INTO events (type, timestamp, user_id, thread_id, recommendation_context) \
         VALUES ('roll', now(), $1, $2, $3) RETURNING id",
        &[&user, &thread, ctx],
    )
    .await
    .unwrap()
    .get(0)
}

async fn archive_event(conn: &tokio_postgres::Client, event_id: i32) -> i64 {
    conn.execute("DELETE FROM events WHERE id = $1", &[&event_id])
        .await
        .unwrap();
    conn.query_one(
        "SELECT max(history_record_id) FROM reader_history_events_archive",
        &[],
    )
    .await
    .unwrap()
    .get(0)
}

async fn archived_context(conn: &tokio_postgres::Client, history_record_id: i64) -> Value {
    let text: String = conn
        .query_one(
            "SELECT reader_history_events_row_json($1)::text",
            &[&history_record_id],
        )
        .await
        .unwrap()
        .get(0);
    serde_json::from_str::<Value>(&text).unwrap()["recommendation_context"].clone()
}

async fn json_columns(conn: &tokio_postgres::Client) -> i64 {
    conn.query_one(
        "SELECT count(*) FROM information_schema.columns \
         WHERE table_schema = 'public' AND column_name = 'recommendation_context'",
        &[],
    )
    .await
    .unwrap()
    .get(0)
}

async fn assert_refused(owner: &tokio_postgres::Client, named: &str) {
    let error = owner
        .batch_execute(pre_release_two::RELEASE_TWO_SQL)
        .await
        .expect_err("release 2 must refuse to drop");
    let message = error
        .as_db_error()
        .map(|db_error| db_error.message().to_string())
        .unwrap_or_else(|| format!("{error:?}"));
    assert!(message.contains("drop refused"), "unexpected error: {message}");
    assert!(message.contains(named), "must name {named}: {message}");
    assert_eq!(json_columns(owner).await, 2, "a refusal drops nothing");
}

#[tokio::test]
async fn release_two_refuses_to_drop_without_a_faithful_typed_copy() {
    let (state, _guard) = pre_release_two::release_one_database().await;
    let conn = db::checkout(&state).await.expect("connection");
    let owner = pre_release_two::owner().await;
    let (user, kept, other) = seed_reader(&conn, "release-two-refusal").await;
    let original = context(kept, &[kept, other]);
    let event = add_event(&conn, user, kept, &original).await;
    let name = format!("events:{event}");

    // No typed row at all.
    assert_refused(&owner, &name).await;
    conn.batch_execute(&backfill_sql()).await.unwrap();

    // A typed value that differs.
    let set_bandwidth = "UPDATE event_recommendation_contexts SET bandwidth = $1";
    conn.execute(set_bandwidth, &[&"heavy"]).await.unwrap();
    assert_refused(&owner, &name).await;
    conn.execute(set_bandwidth, &[&"light"]).await.unwrap();

    // A candidate weight that was never copied.
    conn.execute(
        "DELETE FROM event_recommendation_context_candidate_weights WHERE position = 1",
        &[],
    )
    .await
    .unwrap();
    assert_refused(&owner, &name).await;
    conn.execute("DELETE FROM event_recommendation_contexts", &[])
        .await
        .unwrap();
    conn.batch_execute(&backfill_sql()).await.unwrap();

    // A key the typed tables cannot hold.
    let set_context = "UPDATE events SET recommendation_context = $2 WHERE id = $1";
    let mut extra = original.clone();
    extra["unexpected_key"] = json!(true);
    conn.execute(set_context, &[&event, &extra]).await.unwrap();
    assert_refused(&owner, &name).await;
    conn.execute(set_context, &[&event, &original]).await.unwrap();

    // An archived value without its typed copy.
    let history = archive_event(&conn, event).await;
    conn.execute(
        "DELETE FROM reader_history_event_recommendation_contexts WHERE history_record_id = $1",
        &[&history],
    )
    .await
    .unwrap();
    assert_refused(&owner, &format!("archive:{history}")).await;

    pre_release_two::return_to_current_shape().await;
}

#[tokio::test]
async fn release_two_drops_the_columns_and_keeps_every_explanation() {
    let (state, _guard) = pre_release_two::release_one_database().await;
    let conn = db::checkout(&state).await.expect("connection");
    let owner = pre_release_two::owner().await;
    let (user, kept, deleted) = seed_reader(&conn, "release-two-drop").await;

    let first = context(kept, &[kept, deleted]);
    let second = context(deleted, &[deleted, kept]);
    let wrapped = Value::String(serde_json::to_string(&second).unwrap());
    let archived_before = add_event(&conn, user, kept, &first).await;
    let archived_after = add_event(&conn, user, kept, &wrapped).await;
    add_event(&conn, user, kept, &Value::Null).await;
    conn.batch_execute(&backfill_sql()).await.unwrap();

    let early_history = archive_event(&conn, archived_before).await;
    let before = project_recommendation_context(
        Some(&archived_context(&conn, early_history).await),
        Some("bandwidth"),
    );
    // Typed foreign keys clear links to the deleted thread; that is not a loss.
    conn.execute("DELETE FROM threads WHERE id = $1", &[&deleted])
        .await
        .unwrap();

    owner
        .batch_execute(pre_release_two::RELEASE_TWO_SQL)
        .await
        .expect("release 2 drops once every value has a typed copy");
    assert_eq!(json_columns(&conn).await, 0);

    // A row archived before the drop: the dead candidate stays, unlinked.
    let mut early = first.clone();
    early["candidate_weights"][1]["candidate_id"] = Value::Null;
    let early_rebuilt = archived_context(&conn, early_history).await;
    assert_eq!(early_rebuilt, early);
    assert_eq!(
        project_recommendation_context(Some(&early_rebuilt), Some("bandwidth")),
        before
    );

    // A row archived after the drop is copied from the live typed rows.
    let late_history = archive_event(&conn, archived_after).await;
    let mut late = second.clone();
    late["selected_candidate"]["thread_id"] = Value::Null;
    late["candidate_weights"] = json!([late["candidate_weights"][1].clone()]);
    assert_eq!(archived_context(&conn, late_history).await, late);
}
