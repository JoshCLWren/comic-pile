//! #7864: explaining one page of series loads the reading order once and stays
//! inside the owner's budget for one action (#7616).
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "support/snapshot_loads.rs"]
mod snapshot_loads;

use axum::http::StatusCode;
use serde_json::json;
use snapshot_loads::{Library, READ_ONCE_BYTE_BUDGET};

/// The largest batch the endpoint accepts.
const BATCH: i64 = 200;

#[tokio::test]
async fn explaining_a_page_stays_within_the_read_once_budget() {
    let library = Library::start().await;
    let connection = library.state().pool.get().await.unwrap();
    let ids: Vec<i32> = connection
        .query(
            "SELECT id FROM threads WHERE user_id = $1 ORDER BY queue_position LIMIT $2",
            &[&library.user_id(), &BATCH],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| row.get(0))
        .collect();
    drop(connection);

    let body = json!({ "thread_ids": ids });
    let request = library.request("POST", "/api/v2/reading-boundaries", Some(&body));
    let answer = library.send(request).await;
    assert_eq!(answer.status, StatusCode::OK, "{}", answer.body);
    let first = &answer.body["threads"][ids[0].to_string()];
    assert_eq!(first["summary"], "Snapshot Series 1 #1 is available next.");
    let second = &answer.body["threads"][ids[1].to_string()];
    assert_eq!(second["state"], "blocked");
    assert_eq!(
        second["blockers"][0]["reason"],
        "Strict order in Snapshot fixture list: read Snapshot Series 1 #1 first"
    );
    assert_eq!(answer.snapshot.loads, 1);
    answer.snapshot.assert_read_once();

    // The queue page shows far fewer series. Every name read is in the answer,
    // so the answer's own size bounds what the names cost.
    let page = json!({ "thread_ids": ids[..20] });
    let request = library.request("POST", "/api/v2/reading-boundaries", Some(&page));
    let answer = library.send(request).await;
    let total = answer.snapshot.bytes + answer.body.to_string().len() as u64;
    assert!(total <= READ_ONCE_BYTE_BUDGET, "{total} bytes with names");
}
