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
    // The canonical graph analysis is bounded (8,192 issues). Trim the
    // fixture below that bound so the cycle is repairable, keeping the same
    // seeded shape and the shared counter.
    connection
        .execute(
            "DELETE FROM custom_cbl_entries WHERE list_id IN
                 (SELECT id FROM custom_cbl_lists WHERE user_id=$1)
               AND issue_id IN (SELECT i.id FROM issues i JOIN threads t ON t.id=i.thread_id
                                WHERE t.user_id=$1 AND t.queue_position > 700)",
            &[&library.user_id()],
        )
        .await
        .unwrap();
    connection
        .execute(
            "DELETE FROM threads WHERE user_id=$1 AND queue_position > 700",
            &[&library.user_id()],
        )
        .await
        .unwrap();
    // The fixture's strict list holds the first issue of every series in queue
    // order. A prerequisite from a later series back to an earlier one makes
    // that list part of a cycle, so deleting the list is an offered repair.
    let list_id: i32 = connection
        .query_one(
            "SELECT id FROM custom_cbl_lists WHERE user_id=$1 ORDER BY id LIMIT 1",
            &[&library.user_id()],
        )
        .await
        .unwrap()
        .get(0);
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
    connection
        .execute(
            "INSERT INTO dependencies (created_at, source_issue_id, target_issue_id, note, origin)
             VALUES (NOW(), $1, $2, '', 'reader')",
            &[&second, &first],
        )
        .await
        .unwrap();
    drop(connection);

    let request = |confirm: bool| {
        let mut body = json!({ "action": "delete_list", "list_id": list_id });
        if confirm {
            body["confirm"] = json!(true);
        }
        library.request("POST", "/api/v2/reading-graph/repairs", Some(&body))
    };
    let preview = library.send(request(false)).await;
    assert_eq!(preview.status, StatusCode::OK, "{}", preview.body);
    assert_eq!(preview.body["status_before"], "cycle");
    assert_eq!(preview.body["status_after"], "ok");
    assert_eq!(
        preview.snapshot.loads, 1,
        "a preview reads the graph once"
    );

    let confirmed = library.send(request(true)).await;
    assert_eq!(confirmed.status, StatusCode::OK, "{}", confirmed.body);
    assert_eq!(confirmed.body["applied"], true);
    assert_eq!(confirmed.body["status_after"], "ok");
    assert_eq!(
        confirmed.snapshot.loads, 1,
        "a confirmed repair must not reload the snapshot to revalidate or answer"
    );
    assert!(confirmed.snapshot.bytes > 0);
}
