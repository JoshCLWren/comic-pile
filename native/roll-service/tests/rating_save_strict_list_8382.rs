//! #8382: a high rating on a long strict list stays on the scoped refresh.
//!
//! The fixture is the shared 1,000-series library, whose one Reading List is
//! strict and holds the first issue of every series.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "support/snapshot_loads.rs"]
mod snapshot_loads;

use axum::http::StatusCode;
use serde_json::json;
use snapshot_loads::{Library, Measured, SERIES};

const UNRELATED_SERIES: i32 = 500;
/// Room for longer ids and timestamps between two libraries.
const GROWTH_TOLERANCE_BYTES: u64 = 512;

/// Rate the first issue of the first series 4.5 in a library whose stored
/// flags are already right, plus `unrelated` series that are in no list.
async fn rate_the_head_of_the_list(unrelated: i32) -> (Library, Measured) {
    let library = Library::start_counted().await;
    let user = library.user_id();
    let db = library.state().pool.get().await.unwrap();
    db.execute(
        "UPDATE threads SET is_blocked = queue_position > 1 WHERE user_id = $1",
        &[&user],
    )
    .await
    .unwrap();
    db.execute(
        "INSERT INTO threads
             (user_id, title, format, issues_remaining, queue_position,
              status, created_at, total_issues, reading_progress)
         SELECT $1, 'Unrelated ' || n, 'Comic', 1, $2 + n, 'active',
                TIMESTAMPTZ '2026-01-01 00:00:00+00', 1, '0%'
         FROM generate_series(1, $3::int) AS n",
        &[&user, &SERIES, &unrelated],
    )
    .await
    .unwrap();
    db.execute(
        "INSERT INTO issues (thread_id, issue_number, status, created_at, position)
         SELECT id, '1', 'unread', TIMESTAMPTZ '2026-01-01 00:00:00+00', 1
         FROM threads WHERE user_id = $1 AND queue_position > $2",
        &[&user, &SERIES],
    )
    .await
    .unwrap();
    let issue_id: i32 = db
        .query_one(
            "SELECT i.id FROM issues i JOIN threads t ON t.id = i.thread_id
             WHERE t.user_id = $1 AND t.queue_position = 1
             ORDER BY i.position, i.id LIMIT 1",
            &[&user],
        )
        .await
        .unwrap()
        .get(0);
    drop(db);

    // Warm the pool so the measurement holds no connection handshake.
    let warm = library.get("/api/v2/roll/die-state").await;
    assert_eq!(warm.status, StatusCode::OK, "{}", warm.body);
    let request = library.request(
        "PATCH",
        &format!("/api/v2/issues/{issue_id}"),
        Some(&json!({ "status": "read", "rating": 4.5, "idempotency_key": "strict-rating-8382" })),
    );
    let saved = library.send(request).await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.body);
    eprintln!(
        "#8382 strict high rating, {unrelated} unrelated series: wire_bytes={} snapshot_bytes={}",
        saved.wire_bytes, saved.snapshot.bytes
    );
    (library, saved)
}

#[tokio::test]
async fn a_strict_list_high_rating_is_bounded_and_ignores_unrelated_growth() {
    let (library, small) = rate_the_head_of_the_list(0).await;
    assert_eq!(small.snapshot.loads, 1);
    small.snapshot.assert_read_once();
    small.assert_wire_budget("strict-list high rating PATCH");
    // Reading the head of the list releases the second series and no other.
    let db = library.state().pool.get().await.unwrap();
    let released: Vec<i32> = db
        .query(
            "SELECT queue_position FROM threads
             WHERE user_id = $1 AND NOT is_blocked ORDER BY queue_position",
            &[&library.user_id()],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| row.get(0))
        .collect();
    assert_eq!(released, vec![1, 2]);
    drop(db);
    drop(library);

    let (_library, grown) = rate_the_head_of_the_list(UNRELATED_SERIES).await;
    grown.assert_wire_budget("strict-list high rating PATCH with unrelated series");
    assert!(
        grown.wire_bytes <= small.wire_bytes + GROWTH_TOLERANCE_BYTES,
        "unrelated series grew the save from {} to {} wire bytes",
        small.wire_bytes,
        grown.wire_bytes
    );
}
