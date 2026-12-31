#![allow(clippy::unwrap_used, clippy::expect_used, dead_code)]
//! Exclusive-arc source links on reader_history_records (#8310).
//!
//! Proves reader_history_records.source_id/source_table is replaced by typed,
//! nullable arc columns with ON DELETE SET NULL: history rows survive source
//! subject deletion and every row keeps at most one source link.
//!
//! Hard-fails without `RUST_ROLL_TEST_DATABASE_URL`.

#[path = "support/reader_history.rs"]
mod reader_history;

use reader_history::setup;

/// One thread, one read issue, one rating event owned by the test user.
async fn seed_minimal(conn: &deadpool_postgres::Object, user_id: i32) -> (i32, i32, i32) {
    let thread_id: i32 = conn
        .query_one(
            "INSERT INTO threads (title, format, issues_remaining, queue_position, status, \
             user_id, created_at, total_issues, reading_progress, is_blocked) \
             VALUES ($1, 'comic', 1, 1, 'active', $2, NOW(), 1, 'in_progress', false) \
             RETURNING id",
            &[&"arc-seed", &user_id],
        )
        .await
        .unwrap()
        .get(0);
    let issue_id: i32 = conn
        .query_one(
            "INSERT INTO issues (thread_id, issue_number, status, read_at, created_at, position) \
             VALUES ($1, '1', 'read', NOW() - interval '30 days', NOW() - interval '60 days', 1) \
             RETURNING id",
            &[&thread_id],
        )
        .await
        .unwrap()
        .get(0);
    let event_id: i32 = conn
        .query_one(
            "INSERT INTO events (type, timestamp, user_id, thread_id, issue_id, issue_number, rating) \
             VALUES ('rate', NOW(), $1, $2, $3, '1', 4.0) RETURNING id",
            &[&user_id, &thread_id, &issue_id],
        )
        .await
        .unwrap()
        .get(0);
    (thread_id, issue_id, event_id)
}

fn arc_columns() -> &'static str {
    "source_events_id, source_issues_id, source_threads_id, \
     source_issue_external_identity_mappings_id, source_thread_external_series_mappings_id, \
     source_issue_metadata_corrections_id, source_issue_read_operation_items_id"
}

fn multi_link_rows_sql() -> String {
    format!(
        "SELECT count(*) FROM reader_history_records \
         WHERE num_nonnulls({}) > 1",
        arc_columns()
    )
}

#[tokio::test]
async fn issue_deletion_keeps_history_and_nulls_the_source_link() {
    let ctx = setup("arc-issue").await;
    let conn = ctx.state.pool.get().await.unwrap();
    let (_thread_id, issue_id, event_id) = seed_minimal(&conn, ctx.user_id).await;

    let empty: i64 = conn
        .query_one("SELECT count(*) FROM reader_history_records", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(empty, 0, "nothing is archived before a mutation");

    // Touching a live event archives its prior state while the event still exists.
    conn.execute(
        "UPDATE events SET rating = 2.0 WHERE id = $1",
        &[&event_id],
    )
    .await
    .unwrap();
    let after_event_touch: i64 = conn
        .query_one("SELECT count(*) FROM reader_history_records", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(after_event_touch, 1, "the live-event archive row exists");
    let links_to_event: i64 = conn
        .query_one(
            "SELECT count(*) FROM reader_history_records WHERE source_events_id = $1",
            &[&event_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(links_to_event, 1, "the live event carries exactly one link");

    // Deleting the issue must not touch the journal: the issue row itself is
    // archived (its link is nulled by ON DELETE SET NULL) and the event's
    // denormalized issue_id move archives the event again.
    conn.execute("DELETE FROM issues WHERE id = $1", &[&issue_id])
        .await
        .unwrap();

    let issue_gone: i64 = conn
        .query_one("SELECT count(*) FROM issues WHERE id = $1", &[&issue_id])
        .await
        .unwrap()
        .get(0);
    assert_eq!(issue_gone, 0, "the issue is really deleted");

    let event_kept: i64 = conn
        .query_one(
            "SELECT count(*) FROM events WHERE id = $1 AND issue_id IS NULL",
            &[&event_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(event_kept, 1, "the event survives with its issue link dropped");

    let history: i64 = conn
        .query_one("SELECT count(*) FROM reader_history_records", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(history, 3, "no history row is removed by the source deletion");

    let issue_archived: i64 = conn
        .query_one(
            "SELECT count(*) FROM reader_history_records \
             WHERE reason = 'issue_deleted' AND source_issues_id IS NULL \
             AND issue_number = '1'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        issue_archived, 1,
        "the archived issue row survives with its dangling link nulled"
    );

    let archived_number: String = conn
        .query_one(
            "SELECT issue_number FROM reader_history_records \
             WHERE reason = 'issue_deleted' AND source_issues_id IS NULL \
             AND issue_number = '1'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(archived_number, "1", "the archived identity outlives the issue");

    let multi: i64 = conn
        .query_one(&multi_link_rows_sql(), &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(multi, 0, "every row keeps at most one source link");

    let links_to_event_now: i64 = conn
        .query_one(
            "SELECT count(*) FROM reader_history_records WHERE source_events_id = $1",
            &[&event_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        links_to_event_now, 2,
        "both event archive rows still link to the surviving event"
    );
}

#[tokio::test]
async fn event_deletion_keeps_the_audit_row_under_set_null() {
    let ctx = setup("arc-event").await;
    let conn = ctx.state.pool.get().await.unwrap();
    let (_thread_id, issue_id, event_id) = seed_minimal(&conn, ctx.user_id).await;

    conn.execute("DELETE FROM events WHERE id = $1", &[&event_id])
        .await
        .unwrap();

    let event_gone: i64 = conn
        .query_one("SELECT count(*) FROM events WHERE id = $1", &[&event_id])
        .await
        .unwrap()
        .get(0);
    assert_eq!(event_gone, 0, "the event is really deleted");

    let history: i64 = conn
        .query_one("SELECT count(*) FROM reader_history_records", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(history, 1, "the history row survives the source deletion");

    let (reason, link, rating, archived_issue): (String, Option<i32>, f64, i32) = {
        let row = conn
            .query_one(
                "SELECT reason, source_events_id, rating, issue_id FROM reader_history_records",
                &[],
            )
            .await
            .unwrap();
        (row.get(0), row.get(1), row.get(2), row.get(3))
    };
    assert_eq!(reason, "event_deleted");
    assert!(link.is_none(), "ON DELETE SET NULL drops only the dangling link");
    assert_eq!(rating, 4.0, "the archived rating outlives the event");
    assert_eq!(archived_issue, issue_id, "the archived issue association outlives the event");

    let multi: i64 = conn
        .query_one(&multi_link_rows_sql(), &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(multi, 0, "every row keeps at most one source link");
}

#[tokio::test]
async fn every_archive_row_keeps_at_most_one_source_link() {
    let ctx = setup("arc-shape").await;
    let conn = ctx.state.pool.get().await.unwrap();
    let (_thread_id, issue_id, event_id) = seed_minimal(&conn, ctx.user_id).await;

    conn.execute("UPDATE events SET rating = 2.0 WHERE id = $1", &[&event_id])
        .await
        .unwrap();
    conn.execute("DELETE FROM issues WHERE id = $1", &[&issue_id])
        .await
        .unwrap();

    let multi: i64 = conn
        .query_one(&multi_link_rows_sql(), &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(multi, 0, "the exclusive arc holds across update and delete archives");

    let exclusive_rows: i64 = conn
        .query_one(
            format!(
                "SELECT count(*) FROM reader_history_records \
                 WHERE num_nonnulls({}) <= 1",
                arc_columns()
            )
            .as_str(),
            &[],
        )
        .await
        .unwrap()
        .get(0);
    let total: i64 = conn
        .query_one("SELECT count(*) FROM reader_history_records", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(exclusive_rows, total, "every archived row keeps at most one source link");
}
