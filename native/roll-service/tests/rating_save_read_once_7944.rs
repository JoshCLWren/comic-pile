//! #7944: a direct rating save loads the reading snapshot once and stays inside
//! the owner's budget for one action (#7616, #7614).
//!
//! The Dec 23 incident logged a single successful rating PATCH moving
//! 2,560,468 bytes in one instrumented snapshot query, 25.6x the 100 KB
//! target. This test pins the measured cost of the exact direct save that
//! request performed, on the representative 1,000-series fixture, so the
//! branch that exceeded the budget cannot silently come back.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "support/snapshot_loads.rs"]
mod snapshot_loads;

use axum::http::StatusCode;
use serde_json::json;
use snapshot_loads::Library;

/// Rate the first issue of one series through the direct `PATCH /api/v2/issues`
/// path, exactly as the reader's Save control does.
#[tokio::test]
async fn one_direct_rating_stays_within_the_read_once_budget() {
    let library = Library::start().await;
    let issue_id: i32 = {
        let connection = library.state().pool.get().await.unwrap();
        connection
            .query_one(
                "SELECT id FROM issues
                 WHERE thread_id = (SELECT id FROM threads
                                    WHERE user_id = $1
                                    ORDER BY queue_position, id LIMIT 1)
                 ORDER BY position, id LIMIT 1",
                &[&library.user_id()],
            )
            .await
            .unwrap()
            .get(0)
    };
    let request = library.request(
        "PATCH",
        &format!("/api/v2/issues/{issue_id}"),
        Some(&json!({ "status": "read", "rating": 4.5, "idempotency_key": "direct-rating-7944" })),
    );
    let saved = library.send(request).await;
    eprintln!(
        "PROBE status={} loads={} bytes={} body={}",
        saved.status, saved.snapshot.loads, saved.snapshot.bytes, saved.body
    );
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.body);
    assert_eq!(saved.body["issue"]["status"], "read");
    assert_eq!(saved.snapshot.loads, 1);
    saved.snapshot.assert_read_once();
}

/// Replaying the same key after an unanswered save changes nothing and costs
/// no further snapshot load: the stored receipt is returned before any read.
#[tokio::test]
async fn a_replayed_rating_loads_no_snapshot() {
    let library = Library::start().await;
    let issue_id: i32 = {
        let connection = library.state().pool.get().await.unwrap();
        connection
            .query_one(
                "SELECT id FROM issues
                 WHERE thread_id = (SELECT id FROM threads
                                    WHERE user_id = $1
                                    ORDER BY queue_position, id LIMIT 1)
                 ORDER BY position, id LIMIT 1",
                &[&library.user_id()],
            )
            .await
            .unwrap()
            .get(0)
    };
    let path = format!("/api/v2/issues/{issue_id}");
    let body =
        json!({ "status": "read", "rating": 4.5, "idempotency_key": "direct-rating-replay-7944" });
    let first = library
        .send(library.request("PATCH", &path, Some(&body)))
        .await;
    assert_eq!(first.status, StatusCode::OK, "{}", first.body);
    assert_eq!(first.body["replayed"], false);

    let replay = library
        .send(library.request("PATCH", &path, Some(&body)))
        .await;
    assert_eq!(replay.status, StatusCode::OK, "{}", replay.body);
    assert_eq!(replay.body["replayed"], true);
    assert_eq!(replay.snapshot.loads, 0);
    assert_eq!(replay.snapshot.bytes, 0);
}
