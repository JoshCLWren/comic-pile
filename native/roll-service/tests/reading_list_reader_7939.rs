//! #7939: strict reader payload (including held lists) is linear and
//! names the first still-required entry, even with issue IDs in reverse order.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "support/snapshot_loads.rs"]
mod snapshot_loads;

use comicpile_roll_service::db;
use serde_json::Value;
use snapshot_loads::Library;
use std::collections::BTreeSet;

#[tokio::test]
async fn strict_reader_response_is_linear_in_list_length() {
    assert_linear_response(false).await;
}

#[tokio::test]
async fn held_strict_reader_response_is_linear_in_list_length() {
    assert_linear_response(true).await;
}

async fn assert_linear_response(with_hold: bool) {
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
    if with_hold {
        connection
            .execute(
                "UPDATE custom_cbl_entries SET gate = 'hold' WHERE list_id = $1 AND position = 500",
                &[&list_id],
            )
            .await
            .expect("midpoint hold");
    }
    drop(connection);

    let path = format!("/api/v2/reading-lists/{list_id}/reader");
    let long = library.assert_read_once(&path).await;
    let entries = long.body["entries"].as_array().expect("entries");
    assert_reader_entries(entries, 1_000, with_hold.then_some(500), list_id);
    if with_hold {
        // Reader compaction must not change the authoritative per-thread explanation.
        let thread_id = entries[999]["thread_id"].as_i64().expect("last thread");
        let detail = library
            .get(&format!("/api/v2/threads/{thread_id}/eligibility"))
            .await;
        assert!(detail.status.is_success(), "{}", detail.body);
        assert_eq!(detail.body["is_blocked"], true);
        let explained: BTreeSet<_> = detail.body["blocking_dependencies"]
            .as_array()
            .expect("full detail blockers")
            .iter()
            .map(|item| item["issue_id"].as_i64().expect("issue id"))
            .collect();
        let expected: BTreeSet<_> = entries[..999]
            .iter()
            .map(|entry| entry["issue_id"].as_i64().expect("preceding issue"))
            .collect();
        assert_eq!(explained, expected);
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
    if with_hold {
        connection
            .execute(
                "UPDATE custom_cbl_entries SET gate = 'hold' WHERE list_id = $1 AND position = 50",
                &[&list_id],
            )
            .await
            .expect("short midpoint hold");
    }
    drop(connection);
    let short = library.assert_read_once(&path).await;
    assert_reader_entries(
        short.body["entries"].as_array().expect("entries"),
        100,
        with_hold.then_some(50),
        list_id,
    );
    let small_bytes = serde_json::to_vec(&short.body)
        .expect("serialize response")
        .len();
    assert!(
        large_bytes <= 12 * small_bytes,
        "100 entries: {small_bytes} bytes; 1,000 entries: {large_bytes} bytes"
    );
}

fn assert_reader_entries(
    entries: &[Value],
    count: usize,
    hold_position: Option<usize>,
    list_id: i32,
) {
    assert_eq!(entries.len(), count);
    assert_eq!(entries[0]["availability"], "available");
    let first_id = entries[0]["issue_id"].as_i64().expect("first ID");
    assert!(first_id > entries[1]["issue_id"].as_i64().expect("second ID"));
    for (index, entry) in entries.iter().enumerate().skip(1) {
        assert_eq!(entry["availability"], "blocked");
        assert_eq!(entry["explanation"]["is_blocked"], true);
        let dependencies = entry["explanation"]["blocking_dependencies"]
            .as_array()
            .expect("dependencies");
        assert_eq!(dependencies.len(), 1, "one next-required list entry");
        let dependency = &dependencies[0];
        assert_eq!(dependency["issue_id"], entries[0]["issue_id"]);
        assert_eq!(dependency["thread_id"], entries[0]["thread_id"]);
        assert_eq!(dependency["list_id"], list_id);
        let origin = if hold_position.is_some_and(|position| index + 1 >= position) {
            "Hold"
        } else {
            "Strict order"
        };
        assert_eq!(
            dependency["label"],
            format!(
                "{origin} in Snapshot fixture list: waiting on {} #1",
                entries[0]["series_name"].as_str().expect("series title")
            )
        );
    }
}
