//! #7944: rating-path snapshot cost on the shared 1,000-series fixture.

#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "support/snapshot_loads.rs"]
mod snapshot_loads;

use axum::http::StatusCode;
use snapshot_loads::Library;

#[tokio::test]
async fn roll_offer_rating_stays_within_the_read_once_budget() {
    let library = Library::start().await;
    let conn = library.state().pool.get().await.unwrap();
    let issue_id: i32 = conn
        .query_one(
            "SELECT next_unread_issue_id FROM threads WHERE user_id=$1 ORDER BY queue_position LIMIT 1",
            &[&library.user_id()],
        )
        .await
        .unwrap()
        .get(0);
    let path = format!("/api/v2/issues/{issue_id}");
    let rate = serde_json::json!({"status":"read", "rating":1.0, "source":"roll_offer", "idempotency_key":"7944-snapshot-budget"});
    let measured = library
        .send(library.request("PATCH", &path, Some(&rate)))
        .await;
    eprintln!(
        "#7944 rating path: status={} loads={} bytes={}",
        measured.status, measured.snapshot.loads, measured.snapshot.bytes
    );
    assert_eq!(measured.status, StatusCode::OK, "{}", measured.body);
    measured.snapshot.assert_read_once();
}
