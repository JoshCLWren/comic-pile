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

async fn first_issue(library: &Library) -> i32 {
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
}

/// The fixture list takes the database default, strict, which makes every
/// series wait on all earlier ones. The natural-order case under test is a
/// loose list with no gates, so no cross-series edge applies (the same
/// conversion the other read-once fixtures make).
async fn use_loose_fixture_list(library: &Library) {
    let connection = library.state().pool.get().await.unwrap();
    let changed = connection
        .execute(
            "UPDATE custom_cbl_lists SET mode = 'loose' WHERE user_id = $1",
            &[&library.user_id()],
        )
        .await
        .unwrap();
    assert_eq!(changed, 1);
}

/// Rate the first issue of one series through the direct `PATCH /api/v2/issues`
/// path, exactly as the reader's Save control does.
#[tokio::test]
async fn one_direct_rating_stays_within_the_read_once_budget() {
    let library = Library::start().await;
    use_loose_fixture_list(&library).await;
    let issue_id = first_issue(&library).await;
    let request = library.request(
        "PATCH",
        &format!("/api/v2/issues/{issue_id}"),
        Some(&json!({ "status": "read", "rating": 4.5, "idempotency_key": "direct-rating-7944" })),
    );
    let saved = library.send(request).await;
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
    let issue_id = first_issue(&library).await;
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
    let mut expected = first.body;
    expected["replayed"] = json!(true);
    assert_eq!(replay.body, expected);
    let connection = library.state().pool.get().await.unwrap();
    let events = connection
        .query_one(
            "SELECT count(*), sum(issues_read)::bigint FROM events
             WHERE user_id = $1 AND issue_id = $2 AND type = 'rate'",
            &[&library.user_id(), &issue_id],
        )
        .await
        .unwrap();
    // #8338: the direct save writes its receipt event (the only one carrying
    // issues_read) plus the dice step its committed rating wrote. The replay
    // added neither.
    assert_eq!(events.get::<_, i64>(0), 2);
    assert_eq!(events.get::<_, i64>(1), 1);
}

/// A loose list can still impose a cross-series edge. After reading the
/// first entry, the third must wait for the second, even on a direct save.
#[tokio::test]
async fn a_gated_entry_still_blocks_its_series_after_a_direct_rating() {
    let library = Library::start().await;
    use_loose_fixture_list(&library).await;
    let issue_id = first_issue(&library).await;
    let connection = library.state().pool.get().await.unwrap();
    let changed = connection
        .execute(
            "UPDATE custom_cbl_entries e SET gate = 'after_previous'
             FROM custom_cbl_lists l WHERE l.id = e.list_id AND l.user_id = $1
             AND e.position = 3",
            &[&library.user_id()],
        )
        .await
        .unwrap();
    assert_eq!(changed, 1);
    let request = library.request(
        "PATCH",
        &format!("/api/v2/issues/{issue_id}"),
        Some(&json!({ "status": "read", "rating": 4.5, "idempotency_key": "gated-rating-7944" })),
    );
    let saved = library.send(request).await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.body);
    let blocked = connection
        .query_one(
            "SELECT is_blocked FROM threads WHERE user_id = $1 AND queue_position = 3",
            &[&library.user_id()],
        )
        .await
        .unwrap();
    assert!(blocked.get::<_, bool>(0));
}
