//! #7514: a queue move or shuffle returns the resources it changed, and each
//! one equals a fresh read of its GET.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "support/snapshot_loads.rs"]
mod snapshot_loads;

use axum::http::StatusCode;
use serde_json::{json, Value};
use snapshot_loads::Library;

/// Assert that a write's reply carries every part and that each part equals
/// a fresh GET made right after it.
async fn assert_equals_fresh_reads(library: &Library, reply: &Value, snoozed: &str) {
    let query = if snoozed.is_empty() {
        String::new()
    } else {
        format!("?snoozed={snoozed}")
    };
    let pool = library
        .get(&format!("/api/v2/roll/eligible-issue-ids{query}"))
        .await;
    assert_eq!(pool.status, StatusCode::OK, "{}", pool.body);
    assert_eq!(reply["eligible_issue_ids"], pool.body, "eligible pool");
    assert_eq!(reply["pool_version"], pool.body["pool_version"]);
    let die = library.get("/api/v2/roll/die-state").await;
    assert_eq!(reply["die_state"], die.body, "die state");
    let page = library
        .get("/api/v2/threads?sort=position&page_size=50")
        .await;
    assert_eq!(reply["queue_page"], page.body, "first Queue page");
    let expected: Vec<i64> = snoozed
        .split(',')
        .filter(|id| !id.is_empty())
        .map(|id| id.parse().unwrap())
        .collect();
    assert_eq!(reply["snoozed_thread_ids"], json!(expected));
}

fn first_page_ids(reply: &Value) -> Vec<i64> {
    reply["queue_page"]["threads"]
        .as_array()
        .expect("Queue page rows")
        .iter()
        .map(|row| row["id"].as_i64().unwrap())
        .collect()
}

#[tokio::test]
async fn queue_moves_and_shuffles_return_what_they_changed() {
    let library = Library::start().await;
    let before = library
        .get("/api/v2/threads?sort=position&page_size=50")
        .await;
    let ids: Vec<i64> = before.body["threads"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["id"].as_i64().unwrap())
        .collect();
    let (moved, snoozed) = (ids[2], ids[5]);

    let reply = library
        .send(library.request(
            "PATCH",
            &format!("/api/v2/queue-entries/{moved}"),
            Some(&json!({"position": 1})),
        ))
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    // The Reading List blocks all but the first series, so a blocked series
    // stops at the front of the blocked group. The page shows it there.
    let position = reply.body["position"].as_u64().unwrap() as usize;
    assert_eq!(first_page_ids(&reply.body)[position - 1], moved);
    assert_ne!(
        first_page_ids(&reply.body),
        ids,
        "the move changed the order"
    );
    assert_equals_fresh_reads(&library, &reply.body, "").await;

    let with_snooze = library
        .send(library.request(
            "PATCH",
            &format!("/api/v2/queue-entries/{moved}?snoozed={snoozed}"),
            Some(&json!({"position": 4})),
        ))
        .await;
    assert_eq!(with_snooze.status, StatusCode::OK, "{}", with_snooze.body);
    assert_equals_fresh_reads(&library, &with_snooze.body, &snoozed.to_string()).await;

    let order = json!({"idempotency_key": "queue-write-through-7514"});
    let shuffled = library
        .send(library.request("POST", "/api/v2/queue-orders", Some(&order)))
        .await;
    assert_eq!(shuffled.status, StatusCode::CREATED, "{}", shuffled.body);
    assert_equals_fresh_reads(&library, &shuffled.body, "").await;

    let replayed = library
        .send(library.request("POST", "/api/v2/queue-orders", Some(&order)))
        .await;
    assert_eq!(replayed.status, StatusCode::OK, "{}", replayed.body);
    assert_eq!(replayed.body["replayed"], true);
    assert_equals_fresh_reads(&library, &replayed.body, "").await;

    let offered = &replayed.body["eligible_issue_ids"]["thread_ids"];
    let saved = offered[0].as_i64().expect("an eligible series");
    library.snooze(i32::try_from(saved).unwrap()).await;
    let after_saved = library
        .send(library.request(
            "PATCH",
            &format!("/api/v2/queue-entries/{moved}"),
            Some(&json!({"position": 2})),
        ))
        .await;
    assert_eq!(after_saved.status, StatusCode::OK, "{}", after_saved.body);
    let pool = after_saved.body["eligible_issue_ids"]["thread_ids"]
        .as_array()
        .expect("the reply carries the pool");
    assert!(!pool.contains(&json!(saved)), "a saved snooze stays out");
    assert_equals_fresh_reads(&library, &after_saved.body, "").await;
}

#[tokio::test]
async fn a_queue_entry_read_returns_no_write_through() {
    let library = Library::start().await;
    let page = library.get("/api/v2/threads?page_size=1").await;
    let id = page.body["threads"][0]["id"].as_i64().unwrap();
    let entry = library.get(&format!("/api/v2/queue-entries/{id}")).await;
    assert_eq!(entry.status, StatusCode::OK, "{}", entry.body);
    let mut keys: Vec<&str> = entry
        .body
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    assert_eq!(keys, ["ordering_version", "position", "thread_id"]);
}
