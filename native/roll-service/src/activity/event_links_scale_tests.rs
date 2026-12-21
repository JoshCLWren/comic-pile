//! Scale coverage for the Activity page column joins (#7587).
//!
//! Split out of `event_links_tests` to stay under the 500-line source ratchet;
//! the test body below is a behavior-identical move.

use super::tests::seeded_state;
use super::ACTIVITY_PAGE_SQL;
use crate::db;
use chrono::{DateTime, Utc};

/// The production baseline for this query was 410 ms, 408 ms of it the
/// snooze/roll JSON join over 370 snoozes and ~2,900 rolls. At this scale the
/// column joins must stay far below that; 150 ms leaves room for a loaded CI
/// box while still failing the old per-snooze scan of every roll.
#[tokio::test]
async fn activity_page_at_scale_does_not_scan_rolls_per_snooze() {
    let (state, _db) = seeded_state(
        r#"
        INSERT INTO users (id, username) VALUES (1, 'reader');
        INSERT INTO threads (id, user_id, title, issues_remaining, status, queue_position, total_issues, reading_progress) VALUES (10, 1, 'Saga', 3, 'active', 1, 12, '25%');
        INSERT INTO events (id, type, timestamp, user_id, die, die_after, thread_id, context)
        SELECT 100000 + g, 'roll',
               '2026-11-01 00:00:00+00'::timestamptz + (g || ' seconds')::interval,
               1, 6, 6, 10, json_build_object('roll_offer_key', 'scale-offer-' || g)
          FROM generate_series(1, 3000) g;
        INSERT INTO events (id, type, timestamp, user_id, die, die_after, thread_id,
                            linked_roll_event_id, context)
        SELECT 200000 + g, 'snooze',
               '2026-11-01 00:00:00+00'::timestamptz + (g || ' seconds')::interval,
               1, 6, 8, 10, 100000 + g,
               json_build_object('dice_command_key', 'scale-offer-' || g || '-snooze')
          FROM generate_series(1, 400) g;
        "#,
    )
    .await;
    // The bulk seed above bypasses autovacuum, and the DML-only test role
    // cannot ANALYZE a table it does not own (PostgreSQL only warns and skips
    // it): without fresh statistics the planner estimates each CTE at one row
    // and nested-loops the page over millions of join pairs. Analyze as the
    // schema owner so the timing measures the query, not a stale estimate.
    let (admin, admin_connection) =
        tokio_postgres::connect(&crate::test_support::process_admin_url(), tokio_postgres::NoTls)
            .await
            .expect("admin connection");
    tokio::spawn(async move {
        let _ = admin_connection.await;
    });
    admin
        .batch_execute("ANALYZE events")
        .await
        .expect("analyze events");
    drop(admin);
    let connection = db::checkout(&state).await.expect("test connection");
    let after: Option<DateTime<Utc>> = None;
    let after_id: Option<i32> = None;
    let filter: Option<&str> = None;
    let rows = connection
        .query(
            &format!("EXPLAIN (ANALYZE, BUFFERS) {ACTIVITY_PAGE_SQL}"),
            &[
                &1i32, &after, &after_id, &100i64, &filter, &filter, &filter, &filter, &filter,
                &"UTC",
            ],
        )
        .await
        .expect("explain activity page");
    let plan: String = rows
        .iter()
        .map(|row| row.get::<_, String>(0))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(plan.contains("CTE Scan on snooze_rolls"), "{plan}");
    assert!(plan.contains("CTE Scan on rating_pairs"), "{plan}");
    let execution = plan
        .lines()
        .find_map(|line| line.trim().strip_prefix("Execution Time: "))
        .and_then(|value| value.trim_end_matches(" ms").parse::<f64>().ok())
        .expect("execution time in plan");
    assert!(
        execution < 150.0,
        "activity page at 3000 rolls / 400 snoozes took {execution} ms: {plan}"
    );
}
