//! #7789: the Reading List reader loads the reading order once, stays inside
//! the owner's budget for one action (#7616) and still names what blocks.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "support/snapshot_loads.rs"]
mod snapshot_loads;

use comicpile_roll_service::db;
use snapshot_loads::Library;

#[tokio::test]
async fn reader_stays_within_the_budget_and_names_its_blockers() {
    let library = Library::start().await;
    let connection = db::checkout(library.state()).await.expect("connection");
    // A strict list makes every entry wait on all earlier ones, so use a loose
    // list with one gate to keep the response small.
    connection
        .execute(
            "UPDATE custom_cbl_lists SET mode = 'loose' WHERE user_id = $1",
            &[&library.user_id()],
        )
        .await
        .expect("loose list");
    let list_id: i32 = connection
        .query_one(
            "UPDATE custom_cbl_entries e SET gate = 'after_previous'
             FROM custom_cbl_lists l
             WHERE l.id = e.list_id AND l.user_id = $1 AND e.position = 2
             RETURNING l.id",
            &[&library.user_id()],
        )
        .await
        .expect("gated entry")
        .get(0);
    drop(connection);

    let reader = library
        .assert_read_once(&format!("/api/v2/reading-lists/{list_id}/reader"))
        .await;

    let entries = reader.body["entries"].as_array().expect("entries");
    assert_eq!(entries.len(), 1_000);
    assert_eq!(entries[0]["availability"], "available");
    assert_eq!(entries[1]["availability"], "blocked");
    let blocker = &entries[1]["explanation"]["blocking_dependencies"][0];
    assert_eq!(
        blocker["label"],
        "Wait for previous in Snapshot fixture list: waiting on Snapshot Series 1 #1"
    );
    assert_eq!(blocker["thread_id"], entries[0]["thread_id"]);
    assert_eq!(blocker["issue_id"], entries[0]["issue_id"]);
}
