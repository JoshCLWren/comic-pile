//! #7939: strict reader payload is linear and each blocked entry names
//! the first still-required entry, even when issue IDs run in reverse order.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "support/snapshot_loads.rs"]
mod snapshot_loads;

use comicpile_roll_service::db;
use snapshot_loads::Library;

#[tokio::test]
async fn strict_reader_response_is_linear_in_list_length() {
    let library = Library::start().await;
    let connection = db::checkout(library.state()).await.expect("connection");
    let list_id: i32 = connection
        .query_one(
            "UPDATE custom_cbl_lists SET mode = 'strict' WHERE user_id = $1 RETURNING id",
            &[&library.user_id()],
        )
        .await
        .expect("strict list")
        .get(0);
    // Reverse issue IDs deliberately. The evaluator's waiting IDs are sorted
    // numerically; the reader must instead name the first *list* entry.
    connection
        .execute(
            "UPDATE custom_cbl_entries SET position = position + 1000 WHERE list_id = $1",
            &[&list_id],
        )
        .await
        .expect("temporary positions");
    connection
        .execute(
            "WITH ranks AS (
                 SELECT id, row_number() OVER (ORDER BY issue_id DESC)::integer AS rank
                 FROM custom_cbl_entries WHERE list_id = $1
             )
             UPDATE custom_cbl_entries e SET position = ranks.rank FROM ranks WHERE e.id = ranks.id",
            &[&list_id],
        )
        .await
        .expect("reverse issue order");
    drop(connection);

    let path = format!("/api/v2/reading-lists/{list_id}/reader");
    let long = library.assert_read_once(&path).await;
    let entries = long.body["entries"].as_array().expect("entries");
    assert_eq!(entries.len(), 1_000);
    assert_eq!(entries[0]["availability"], "available");
    let first_id = entries[0]["issue_id"].as_i64().expect("first ID");
    assert!(first_id > entries[1]["issue_id"].as_i64().expect("second ID"));
    for entry in &entries[1..] {
        assert_eq!(entry["availability"], "blocked");
        assert_eq!(entry["explanation"]["is_blocked"], true);
        let dependencies = entry["explanation"]["blocking_dependencies"]
            .as_array()
            .expect("dependencies");
        assert_eq!(dependencies.len(), 1, "one next-required strict list entry");
        let dependency = &dependencies[0];
        assert_eq!(dependency["issue_id"], entries[0]["issue_id"]);
        assert_eq!(dependency["thread_id"], entries[0]["thread_id"]);
        assert_eq!(dependency["list_id"], list_id);
        assert_eq!(
            dependency["label"],
            format!(
                "Strict order in Snapshot fixture list: waiting on {} #1",
                entries[0]["series_name"].as_str().expect("series title")
            )
        );
    }
    let large_bytes = serde_json::to_vec(&long.body)
        .expect("serialize response")
        .len();
    assert!(
        large_bytes < 1_000_000,
        "1,000 entries: {large_bytes} bytes"
    );

    let connection = db::checkout(library.state()).await.expect("connection");
    connection
        .execute(
            "DELETE FROM custom_cbl_entries WHERE list_id = $1 AND position > 100",
            &[&list_id],
        )
        .await
        .expect("shorten test list");
    drop(connection);
    let short = library.assert_read_once(&path).await;
    assert_eq!(
        short.body["entries"].as_array().expect("entries").len(),
        100
    );
    let small_bytes = serde_json::to_vec(&short.body)
        .expect("serialize response")
        .len();
    assert!(
        large_bytes <= 12 * small_bytes,
        "100 entries: {small_bytes} bytes; 1,000 entries: {large_bytes} bytes"
    );
}
