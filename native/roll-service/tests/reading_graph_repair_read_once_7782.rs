//! #7782: one repair request loads the reading snapshot once, not four times.
//!
//! Part of #7616. The snapshot-cost fixture measures the statements the
//! shared loaders issue, so the count is deterministic and no timing is
//! involved.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "support/snapshot_loads.rs"]
mod snapshot_loads;

use axum::http::StatusCode;
use serde_json::json;
use snapshot_loads::Library;

/// A confirmed repair reads the graph under the reader lock, deletes exactly
/// the offered constraint and answers from that same read.
#[tokio::test]
async fn a_confirmed_repair_loads_the_snapshot_once() {
    let library = Library::start().await;
    let connection = library.state().pool.get().await.unwrap();
    // Two first issues of different series point at each other: a reader-owned
    // two-issue cycle whose repair options are both edges.
    let ids: Vec<i32> = connection
        .query(
            "SELECT next_unread_issue_id FROM threads
             WHERE user_id=$1 ORDER BY queue_position, id LIMIT 2",
            &[&library.user_id()],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| row.get(0))
        .collect();
    let [first, second] = ids[..] else {
        panic!("two fixture issues")
    };
    let prerequisite: i32 = connection
        .query_one(
            "INSERT INTO dependencies (created_at, source_issue_id, target_issue_id, note, origin)
             VALUES (NOW(), $1, $2, '', 'reader') RETURNING id",
            &[&first, &second],
        )
        .await
        .unwrap()
        .get(0);
    connection
        .execute(
            "INSERT INTO dependencies (created_at, source_issue_id, target_issue_id, note, origin)
             VALUES (NOW(), $1, $2, '', 'reader')",
            &[&second, &first],
        )
        .await
        .unwrap();
    drop(connection);

    let preview = library
        .send(library.request(
            "POST",
            "/api/v2/reading-graph/repairs",
            Some(&json!({
                "action": "delete_prerequisite",
                "prerequisite_id": prerequisite,
            })),
        ))
        .await;
    assert_eq!(preview.status, StatusCode::OK, "{}", preview.body);
    assert_eq!(preview.body["status_before"], "cycle");
    assert_eq!(preview.body["status_after"], "ok");
    eprintln!(
        "preview repairs: {}",
        serde_json::to_string_pretty(&preview.body["graph"]["repairs"]).unwrap()
    );
    eprintln!("prerequisite id: {prerequisite}, issues: {first}, {second}");
    assert_eq!(
        preview.snapshot.loads, 1,
        "a preview reads the graph once"
    );

    let confirmed = library
        .send(library.request(
            "POST",
            "/api/v2/reading-graph/repairs",
            Some(&json!({
                "action": "delete_prerequisite",
                "prerequisite_id": prerequisite,
                "confirm": true,
            })),
        ))
        .await;
    assert_eq!(confirmed.status, StatusCode::OK, "{}", confirmed.body);
    assert_eq!(confirmed.body["applied"], true);
    assert_eq!(confirmed.body["status_after"], "ok");
    assert_eq!(
        confirmed.snapshot.loads, 1,
        "a confirmed repair must not reload the snapshot to revalidate or answer"
    );
    assert!(confirmed.snapshot.bytes > 0);
}
