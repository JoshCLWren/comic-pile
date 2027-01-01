#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Durable reader-history protection across real mutation paths (#6743).
//!
//! The canonical disposable PostgreSQL schema is built from every migration.
//! These regressions prove that normal application mutations still update
//! current state while the append-only journal keeps the exact prior issue
//! association, rating and identity, and that the journal itself cannot be
//! rewritten without the documented maintenance boundary.
//!
//! Hard-fails without `RUST_ROLL_TEST_DATABASE_URL`.

#[path = "support/reader_history.rs"]
mod reader_history;
#[path = "support/reader_history_seed.rs"]
mod reader_history_seed;

use axum::http::StatusCode;
use reader_history::{authed, register_user, send, setup};
use reader_history_seed::{seed_series, SeededSeries};
use serde_json::json;

#[tokio::test]
async fn thread_removal_archives_exact_events_issues_and_thread() {
    let ctx = setup("hist-thread").await;
    let conn = ctx.state.pool.get().await.unwrap();
    let seeded = seed_series(&conn, ctx.user_id, "Ultimate Black Panther").await;
    let expected_issue_numbers: Vec<String> = (1..=12).map(|n| n.to_string()).collect();
    let archived_before: i64 = conn
        .query_one("SELECT count(*) FROM reader_history_records", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        archived_before, 0,
        "no history is archived before a mutation"
    );

    // #6742/#6774 retired the HTTP thread-delete route: it is unregistered,
    // so the router answers 405 before any writer runs and nothing changes.
    // The DB-layer journal in this PR protects the deletion paths that
    // remain inside the application (undo restore deletes post-snapshot
    // threads in `undo_apply.rs`; cascades delete issues/events below it).
    let (status, body) = send(
        &ctx.state,
        authed(
            "DELETE",
            &format!("/api/v2/threads/{}", seeded.thread_id),
            &ctx.token,
            &ctx.csrf,
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED, "{body:?}");
    let (events_after_405, archived_after_405) = history_counts(&conn, seeded.thread_id).await;
    assert_eq!(
        (events_after_405, archived_after_405),
        (24, 0),
        "the retired route changes nothing"
    );

    // Mirror the surviving application deletion (`DELETE FROM threads WHERE
    // id = ANY($1) AND user_id = $2` in undo restore) against the real
    // schema: the cascade removes issues and events under the thread.
    conn.execute(
        "DELETE FROM threads WHERE id = ANY($1::int[]) AND user_id = $2",
        &[&vec![seeded.thread_id], &ctx.user_id],
    )
    .await
    .unwrap();

    let conn = ctx.state.pool.get().await.unwrap();
    let current_events: i64 = conn
        .query_one(
            "SELECT count(*) FROM events WHERE thread_id = $1",
            &[&seeded.thread_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(current_events, 0, "the removal still clears live rows");

    let (archived_events, cleared_event_links): (i64, i64) = {
        let row = conn
            .query_one(
                "SELECT count(*), count(*) FILTER (WHERE event_id IS NULL \
                         AND thread_id IS NULL AND issue_id IS NULL) \
                 FROM reader_history_events WHERE reason = 'event_deleted'",
                &[],
            )
            .await
            .unwrap();
        (row.get(0), row.get(1))
    };
    assert_eq!(
        archived_events, 24,
        "every read and rating event is retained"
    );
    assert_eq!(
        cleared_event_links, 24,
        "deleted subject links are cleared without dropping archive rows"
    );

    let archived_ratings: i64 = conn
        .query_one(
            "SELECT count(*) FROM reader_history_events \
             WHERE reason = 'event_deleted' AND event_type = 'rate' \
               AND rating IS NOT NULL",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(archived_ratings, 12, "every original rating is retained");

    let archived_issue_numbers: Vec<String> = conn
        .query(
            "SELECT issue_number FROM ( \
                 SELECT DISTINCT issue_number FROM reader_history_events \
                 WHERE reason = 'event_deleted' AND event_type = 'rate' \
             ) AS archived_rate_events \
             ORDER BY issue_number::int",
            &[],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| row.get(0))
        .collect();
    assert_eq!(
        archived_issue_numbers, expected_issue_numbers,
        "issue numbers survive the cascade while deleted issue links are cleared"
    );

    let (archived_read, archived_unread): (i64, i64) = {
        let row = conn
            .query_one(
                "SELECT count(*) FILTER (WHERE status = 'read'), \
                        count(*) FILTER (WHERE status = 'unread') \
                 FROM reader_history_issues",
                &[],
            )
            .await
            .unwrap();
        (row.get(0), row.get(1))
    };
    assert_eq!(
        (archived_read, archived_unread),
        (12, 12),
        "mixed read/unread identity is retained exactly"
    );

    let archived_title: String = conn
        .query_one(
            "SELECT t.title FROM reader_history_threads t \
                 WHERE t.reason = 'thread_deleted' ORDER BY t.history_record_id DESC LIMIT 1",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(archived_title, "Ultimate Black Panther");
}

#[tokio::test]
async fn direct_event_rewrite_and_delete_keep_the_original_fact() {
    let ctx = setup("hist-direct").await;
    let conn = ctx.state.pool.get().await.unwrap();
    let seeded = seed_series(&conn, ctx.user_id, "Direct Mutation").await;
    let event_id = seeded.rating_event_ids[0];
    let original: (i32, f64) = {
        let row = conn
            .query_one(
                "SELECT issue_id, rating FROM events WHERE id = $1",
                &[&event_id],
            )
            .await
            .unwrap();
        (row.get(0), row.get(1))
    };

    // Simulate the SET NULL detached by an issue delete, directly at the DB.
    conn.execute(
        "UPDATE events SET issue_id = NULL, rating = NULL WHERE id = $1",
        &[&event_id],
    )
    .await
    .unwrap();
    let archived: (i64, Option<i32>, Option<f64>, String) = {
        let row = conn
            .query_one(
                "SELECT id, issue_id, rating, reason FROM reader_history_records \
                 WHERE source_events_id = $1::int ORDER BY id DESC LIMIT 1",
                &[&event_id],
            )
            .await
            .unwrap();
        (row.get(0), row.get(1), row.get(2), row.get(3))
    };
    let rewrite_record_id = archived.0;
    assert_eq!(archived.1, Some(original.0));
    assert_eq!(archived.2, Some(original.1));
    assert_eq!(archived.3, "event_issue_reassociated");

    conn.execute("DELETE FROM events WHERE id = $1", &[&event_id])
        .await
        .unwrap();
    let retained: i64 = conn
        .query_one(
            "SELECT count(*) FROM reader_history_records r \
             JOIN reader_history_events_archive e ON e.history_record_id = r.id \
             WHERE r.id >= $1::bigint \
               AND r.reason IN ('event_issue_reassociated', 'event_deleted') \
               AND e.id IS NULL",
            &[&rewrite_record_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        retained, 2,
        "the rewrite and the delete are both auditable with the event link cleared"
    );
}

#[tokio::test]
async fn read_and_rating_corrections_append_without_erasing_originals() {
    let ctx = setup("hist-correction").await;
    let conn = ctx.state.pool.get().await.unwrap();
    let seeded = seed_series(&conn, ctx.user_id, "Corrections").await;
    let issue_id = seeded.read_issue_ids[0];
    drop(conn);

    let (status, body) = send(
        &ctx.state,
        authed(
            "PATCH",
            &format!("/api/v2/issues/{issue_id}"),
            &ctx.token,
            &ctx.csrf,
            Some(json!({
                "status": "unread",
                "idempotency_key": "history-correction-unread",
            })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");

    let conn = ctx.state.pool.get().await.unwrap();
    let original_rating_events: i64 = conn
        .query_one(
            "SELECT count(*) FROM events WHERE issue_id = $1 AND type = 'rate' AND rating IS NOT NULL",
            &[&issue_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        original_rating_events, 1,
        "the original rating event is not rewritten"
    );
    let correction_events: i64 = conn
        .query_one(
            "SELECT count(*) FROM events \
             WHERE issue_id = $1 AND type = 'issue_unread'",
            &[&issue_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(correction_events, 1, "a compensating event is appended");
    let status_now: String = conn
        .query_one("SELECT status FROM issues WHERE id = $1", &[&issue_id])
        .await
        .unwrap()
        .get(0);
    assert_eq!(status_now, "unread", "the current projection is correct");
}

#[tokio::test]
async fn archive_rejects_rewrite_until_the_maintenance_boundary() {
    let ctx = setup("hist-maintenance").await;
    let conn = ctx.state.pool.get().await.unwrap();
    let seeded = seed_series(&conn, ctx.user_id, "Maintenance").await;
    conn.execute(
        "DELETE FROM events WHERE id = ANY($1::int[])",
        &[&seeded.rating_event_ids],
    )
    .await
    .unwrap();

    let error = conn
        .execute("UPDATE reader_history_records SET reason = 'tampered'", &[])
        .await
        .unwrap_err();
    assert_eq!(
        error.as_db_error().unwrap().code(),
        &tokio_postgres::error::SqlState::from_code("23001"),
        "the journal is append-only"
    );

    // The deleted events' archive rows survive with `source_events_id`
    // nulled by the ON DELETE SET NULL arc FK, so match them by reason and
    // assert the update touches every one: a zero-row update would never
    // fire the immutable trigger and would prove nothing about maintenance.
    let archived_deleted: i64 = conn
        .query_one(
            "SELECT count(*) FROM reader_history_records WHERE reason = 'event_deleted'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        archived_deleted,
        i64::try_from(seeded.rating_event_ids.len()).unwrap(),
        "every deleted rating event left an archive row"
    );

    conn.batch_execute(
        "BEGIN; SET LOCAL comic_pile.reader_history_maintenance = 'on';",
    )
    .await
    .unwrap();
    let updated = conn
        .execute(
            "UPDATE reader_history_records SET reason = reason \
             WHERE reason = 'event_deleted'",
            &[],
        )
        .await
        .expect("the documented owner maintenance boundary permits retention work");
    conn.batch_execute("COMMIT;").await.unwrap();
    assert_eq!(
        updated, u64::try_from(archived_deleted).unwrap(),
        "the maintenance update rewrites every archived row, not zero rows"
    );
}

#[tokio::test]
async fn queue_exclusion_and_restore_leave_past_records_untouched() {
    let ctx = setup("hist-queue").await;
    let conn = ctx.state.pool.get().await.unwrap();
    let seeded = seed_series(&conn, ctx.user_id, "Queue Only").await;
    let before = history_counts(&conn, seeded.thread_id).await;
    drop(conn);

    let (status, body) = send(
        &ctx.state,
        authed(
            "POST",
            "/api/v2/queue-exclusions",
            &ctx.token,
            &ctx.csrf,
            Some(json!({"thread_ids": [seeded.thread_id]})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let (status, body) = send(
        &ctx.state,
        authed(
            "POST",
            "/api/v2/queue-exclusions/restore",
            &ctx.token,
            &ctx.csrf,
            Some(json!({"thread_ids": [seeded.thread_id]})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");

    let conn = ctx.state.pool.get().await.unwrap();
    let after = history_counts(&conn, seeded.thread_id).await;
    assert_eq!(
        after, before,
        "queue exclusion/restore only changes the future"
    );
}

#[tokio::test]
async fn foreign_thread_removal_is_rejected_atomically_and_keeps_history() {
    let ctx = setup("hist-owner").await;
    let other_name = format!(
        "hist-other-{}-{}",
        std::process::id(),
        reader_history::unique_suffix()
    );
    let (other_token, other_csrf, _) = register_user(&ctx.state, &other_name).await;
    let conn = ctx.state.pool.get().await.unwrap();
    let seeded: SeededSeries = seed_series(&conn, ctx.user_id, "Owned").await;
    drop(conn);

    // The HTTP thread-delete route is retired and unregistered (#6742), so
    // it answers 405 for a foreign reader before any ownership check runs.
    let (status, body) = send(
        &ctx.state,
        authed(
            "DELETE",
            &format!("/api/v2/threads/{}", seeded.thread_id),
            &other_token,
            &other_csrf,
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED, "{body:?}");

    // Ownership still fails closed as 404 on the live issue writer: a
    // foreign correction must not learn that the issue exists, mutate the
    // current projection, or archive/touch any reader-history row.
    let issue_id = seeded.read_issue_ids[0];
    let (status, body) = send(
        &ctx.state,
        authed(
            "PATCH",
            &format!("/api/v2/issues/{issue_id}"),
            &other_token,
            &other_csrf,
            Some(json!({
                "status": "unread",
                "idempotency_key": "history-foreign-unread",
            })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body:?}");

    let conn = ctx.state.pool.get().await.unwrap();
    let counts = history_counts(&conn, seeded.thread_id).await;
    assert_eq!(
        counts,
        (24, 0),
        "the rejected writes roll back and archive nothing"
    );
}

#[tokio::test]
async fn snapshot_cleanup_never_prunes_reader_events() {
    let ctx = setup("hist-snapshot").await;
    let conn = ctx.state.pool.get().await.unwrap();
    let seeded = seed_series(&conn, ctx.user_id, "Snapshot Cleanup").await;
    let event_id = seeded.rating_event_ids[0];
    let snapshot_id: i32 = conn
        .query_one(
            "INSERT INTO snapshots (user_id, event_id, created_at, expires_at, snapshot_kind, schema_version) \
             VALUES ($1, $2, NOW(), NOW() + interval '90 days', 'delta', 2)
             RETURNING id",
            &[&ctx.user_id, &event_id],
        )
        .await
        .unwrap()
        .get(0);
    conn.execute(
        "SELECT public.snapshot_state_copy($1, '{}'::json, '{}'::json)",
        &[&snapshot_id],
    )
    .await
    .unwrap();

    conn.execute("DELETE FROM snapshots WHERE event_id = $1", &[&event_id])
        .await
        .unwrap();

    let event_kept: i64 = conn
        .query_one("SELECT count(*) FROM events WHERE id = $1", &[&event_id])
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        event_kept, 1,
        "snapshot cleanup never prunes durable history"
    );
    let archived: i64 = conn
        .query_one(
            "SELECT count(*) FROM reader_history_records WHERE source_events_id = $1::int",
            &[&event_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(archived, 0, "no event is rewritten by snapshot cleanup");
}

async fn history_counts(conn: &deadpool_postgres::Object, thread_id: i32) -> (i64, i64) {
    let row = conn
        .query_one(
            "SELECT (SELECT count(*) FROM events WHERE thread_id = $1), \
                    (SELECT count(*) FROM reader_history_records WHERE thread_id = $1)",
            &[&thread_id],
        )
        .await
        .unwrap();
    (row.get(0), row.get(1))
}
