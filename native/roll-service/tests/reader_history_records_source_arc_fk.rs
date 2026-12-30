#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #8310 (part of #7598): the reader-history source exclusive arc.
//!
//! `reader_history_records.source_table`/`source_id` is the V24 append-only
//! archive identity. This suite proves the exclusive arc that replaces the
//! unconstrained polymorphic live link:
//!
//! * one real `ON DELETE SET NULL` foreign key per actual source table, so
//!   deleting a referenced subject keeps the audit row and nulls only the
//!   live-link column (the archived `source_table`/`source_id` identity is
//!   never rewritten or erased);
//! * the arc CHECK constraints reject a row that claims two parents or a
//!   parent its `source_table` does not name, and accept exactly one matching
//!   link.
//!
//! The canonical disposable PostgreSQL schema is built from every migration.
//! Hard-fails without `RUST_ROLL_TEST_DATABASE_URL`.

use comicpile_roll_service::test_support;
use std::sync::atomic::{AtomicU64, Ordering};
use tokio_postgres::NoTls;

/// Unique-per-test usernames; `users.username` is UNIQUE and tests in one
/// process share the process database.
static USER_SEQ: AtomicU64 = AtomicU64::new(0);

fn unique_username(prefix: &str) -> String {
    let seq = USER_SEQ.fetch_add(1, Ordering::SeqCst);
    format!("{prefix}-{}-{seq}", std::process::id())
}

/// Connect as the DML-only test role against this process's canonical schema.
async fn connect_database() -> tokio_postgres::Client {
    let url = test_support::database_url().await;
    let (client, connection) = tokio_postgres::connect(&url, NoTls)
        .await
        .unwrap_or_else(|error| panic!("connect to test database: {error}"));
    tokio::spawn(async move {
        let _ = connection.await;
    });
    client
}

async fn create_user(client: &tokio_postgres::Client, prefix: &str) -> i32 {
    client
        .query_one(
            "INSERT INTO users (username) VALUES ($1) RETURNING id",
            &[&unique_username(prefix)],
        )
        .await
        .unwrap()
        .get(0)
}

/// A thread, one issue under it, and one read event for that issue.
struct ArcFixture {
    thread_id: i32,
    issue_id: i32,
    event_id: i32,
}

async fn seed_arc_fixture(
    client: &tokio_postgres::Client,
    user_id: i32,
    title: &str,
) -> ArcFixture {
    let thread_id: i32 = client
        .query_one(
            "INSERT INTO threads (title, format, issues_remaining, queue_position, status, \
             user_id, created_at, total_issues, reading_progress, is_blocked) \
             VALUES ($1, 'comic', 1, 1, 'active', $2, NOW(), 1, 'not_started', false) \
             RETURNING id",
            &[&title, &user_id],
        )
        .await
        .unwrap()
        .get(0);
    let issue_id: i32 = client
        .query_one(
            "INSERT INTO issues (thread_id, issue_number, status, created_at, position) \
             VALUES ($1, '1', 'read', NOW(), 1) RETURNING id",
            &[&thread_id],
        )
        .await
        .unwrap()
        .get(0);
    let event_id: i32 = client
        .query_one(
            "INSERT INTO events (type, timestamp, user_id, thread_id, issue_id, issue_number, \
             issues_read) \
             VALUES ('issue_read', NOW(), $1, $2, $3, '1', 1) RETURNING id",
            &[&user_id, &thread_id, &issue_id],
        )
        .await
        .unwrap()
        .get(0);
    ArcFixture {
        thread_id,
        issue_id,
        event_id,
    }
}

/// Deleting the archived subject keeps the journal row and its
/// `source_table`/`source_id` identity, and nulls only the live-link column.
#[tokio::test]
async fn deleting_an_issue_nulls_its_source_arc_link_and_keeps_the_journal_row() {
    let client = connect_database().await;
    let user_id = create_user(&client, "arc-issue").await;
    let fx = seed_arc_fixture(&client, user_id, "Arc Issue Delete").await;
    let issue_id = fx.issue_id;
    let event_id = fx.event_id;

    // The BEFORE DELETE archive trigger writes the journal row while the issue
    // still exists (so the arc link is set), then the ON DELETE SET NULL
    // foreign keys nullify the links once the subject is gone.
    client
        .execute("DELETE FROM issues WHERE id = $1", &[&issue_id])
        .await
        .unwrap();

    let row = client
        .query_one(
            "SELECT source_table, source_id, operation, reason, source_issue_id, issue_id \
             FROM reader_history_records \
             WHERE source_table = 'issues' AND source_id = $1",
            &[&i64::from(issue_id)],
        )
        .await
        .unwrap();
    assert_eq!(row.get::<_, String>(0), "issues");
    assert_eq!(row.get::<_, i64>(1), i64::from(issue_id));
    assert_eq!(row.get::<_, String>(2), "delete");
    assert_eq!(row.get::<_, String>(3), "issue_deleted");
    assert!(
        row.get::<_, Option<i32>>(4).is_none(),
        "the source arc live link is nullified when the subject is deleted"
    );
    assert!(
        row.get::<_, Option<i32>>(5).is_none(),
        "the denormalized issue link is nullified too"
    );

    // The archived event is still live (only detached from the deleted issue),
    // so its own source arc link is preserved: the arc tracks subject
    // existence, not merely the archive write.
    let event_arc: Option<i32> = client
        .query_one(
            "SELECT source_event_id FROM reader_history_records \
             WHERE source_table = 'events' AND source_id = $1",
            &[&i64::from(event_id)],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        event_arc,
        Some(event_id),
        "a subject that still exists keeps its arc link"
    );
}

/// A thread deletion cascades to its issues; every archived subject keeps its
/// journal row while each source arc live link is nullified.
#[tokio::test]
async fn deleting_a_thread_cascades_and_nulls_the_source_arc_links() {
    let client = connect_database().await;
    let user_id = create_user(&client, "arc-thread").await;
    let fx = seed_arc_fixture(&client, user_id, "Arc Thread Delete").await;
    let (thread_id, issue_id) = (fx.thread_id, fx.issue_id);

    client
        .execute("DELETE FROM threads WHERE id = $1", &[&thread_id])
        .await
        .unwrap();

    let thread_arc: Option<i32> = client
        .query_one(
            "SELECT source_thread_id FROM reader_history_records \
             WHERE source_table = 'threads' AND source_id = $1",
            &[&i64::from(thread_id)],
        )
        .await
        .unwrap()
        .get(0);
    assert!(
        thread_arc.is_none(),
        "the deleted thread's arc link is nullified; the journal row survives"
    );

    let issue_arc: Option<i32> = client
        .query_one(
            "SELECT source_issue_id FROM reader_history_records \
             WHERE source_table = 'issues' AND source_id = $1",
            &[&i64::from(issue_id)],
        )
        .await
        .unwrap()
        .get(0);
    assert!(
        issue_arc.is_none(),
        "the cascaded issue's arc link is nullified; its journal row survives"
    );
}

/// The arc is exclusive: a row may not claim two source parents at once.
#[tokio::test]
async fn the_source_arc_rejects_a_row_with_two_live_links() {
    let client = connect_database().await;
    let user_id = create_user(&client, "arc-two").await;
    let fx = seed_arc_fixture(&client, user_id, "Arc Two Links").await;

    let err = client
        .execute(
            "INSERT INTO reader_history_records \
             (source_table, source_id, operation, reason, source_issue_id, source_thread_id) \
             VALUES ('issues', $1, 'delete', 'two links', $2, $3)",
            &[&i64::from(fx.issue_id), &fx.issue_id, &fx.thread_id],
        )
        .await
        .unwrap_err();
    assert_eq!(
        err.as_db_error().unwrap().code(),
        &tokio_postgres::error::SqlState::from_code("23514"),
        "a second live link violates the source arc CHECK"
    );
}

/// The arc pins each link to the table its `source_table` names, so a row can
/// never claim a parent it does not name.
#[tokio::test]
async fn the_source_arc_rejects_a_link_that_disagrees_with_its_source_table() {
    let client = connect_database().await;
    let user_id = create_user(&client, "arc-mismatch").await;
    let fx = seed_arc_fixture(&client, user_id, "Arc Mismatch").await;

    let err = client
        .execute(
            "INSERT INTO reader_history_records \
             (source_table, source_id, operation, reason, source_issue_id) \
             VALUES ('threads', $1, 'delete', 'mismatch', $2)",
            &[&i64::from(fx.thread_id), &fx.issue_id],
        )
        .await
        .unwrap_err();
    let db_err = err.as_db_error().unwrap();
    assert_eq!(
        db_err.code(),
        &tokio_postgres::error::SqlState::from_code("23514"),
        "a link that disagrees with source_table violates the source arc CHECK"
    );
    assert!(
        db_err.message().contains("source_arc"),
        "the failure names the source arc constraint: {}",
        db_err.message()
    );
}

/// Exactly one link matching `source_table` is the accepted shape.
#[tokio::test]
async fn the_source_arc_accepts_a_row_with_one_matching_link() {
    let client = connect_database().await;
    let user_id = create_user(&client, "arc-valid").await;
    let fx = seed_arc_fixture(&client, user_id, "Arc Valid").await;

    client
        .execute(
            "INSERT INTO reader_history_records \
             (source_table, source_id, operation, reason, source_issue_id) \
             VALUES ('issues', $1, 'delete', 'valid', $2)",
            &[&i64::from(fx.issue_id), &fx.issue_id],
        )
        .await
        .expect("one link matching source_table is accepted");

    let count: i64 = client
        .query_one(
            "SELECT count(*) FROM reader_history_records \
             WHERE source_table = 'issues' AND source_issue_id = $1",
            &[&fx.issue_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(count, 1, "the accepted row is stored with its arc link");
}
