//! #7814: a roll and its undo each load the reading order once and stay inside
//! the owner's budget for one action (#7616).
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "support/snapshot_loads.rs"]
mod snapshot_loads;

use axum::http::StatusCode;
use serde_json::json;
use snapshot_loads::Library;

#[tokio::test]
async fn rolling_and_unsnoozing_stay_within_the_read_once_budget() {
    let library = Library::start().await;
    // The fixture's list takes the database default, strict, which leaves one
    // comic to offer. A loose list leaves the full pool, the heavier case.
    let connection = library.state().pool.get().await.unwrap();
    connection
        .execute(
            "UPDATE custom_cbl_lists SET mode = 'loose' WHERE user_id = $1",
            &[&library.user_id()],
        )
        .await
        .unwrap();
    drop(connection);
    let post = |path: &'static str, body: serde_json::Value| {
        let request = library.request("POST", path, Some(&body));
        library.send(request)
    };
    let first = post(
        "/api/v2/roll/offer",
        json!({ "idempotency_key": "first-roll-7814" }),
    )
    .await;
    assert_eq!(first.status, StatusCode::OK, "{}", first.body);
    assert_eq!(first.snapshot.loads, 1);
    first.snapshot.assert_read_once();

    let passed = &first.body["thread_id"];
    let again = json!({
        "idempotency_key": "roll-again-7814",
        "expected_pending_thread_id": passed,
        "snoozed_thread_ids": [passed],
    });
    let second = post("/api/v2/roll/offer", again).await;
    assert_eq!(second.status, StatusCode::OK, "{}", second.body);
    assert_ne!(&second.body["thread_id"], passed);
    second.snapshot.assert_read_once();

    let undone = post("/api/v2/roll/unsnooze", json!({ "thread_id": passed })).await;
    assert_eq!(undone.status, StatusCode::OK, "{}", undone.body);
    assert_eq!(undone.snapshot.loads, 1);
    undone.snapshot.assert_read_once();
}
