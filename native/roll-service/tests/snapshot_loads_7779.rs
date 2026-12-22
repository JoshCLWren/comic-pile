//! #7779 (C1): the shared 1,000-series fixture reports snapshot loads and
//! bytes for one request through the router.
//!
//! Today's numbers are recorded, not asserted against the READ_ONCE_PLAN
//! budget: the plan's child issues tighten them one route at a time. Two
//! identical requests must already report identical loads and bytes, because
//! the fixture is deterministic.

#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "support/snapshot_loads.rs"]
mod snapshot_loads;

use axum::http::StatusCode;
use snapshot_loads::Library;

const ELIGIBLE: &str = "/api/v2/roll/eligible-issue-ids";

#[tokio::test]
async fn roll_eligible_ids_records_stable_snapshot_loads_and_bytes() {
    let library = Library::start().await;
    let first = library.get(ELIGIBLE).await;
    assert_eq!(first.status, StatusCode::OK, "{:?}", first.body);
    let second = library.get(ELIGIBLE).await;
    assert_eq!(second.status, StatusCode::OK, "{:?}", second.body);

    eprintln!(
        "#7779 GET roll eligible ids: loads={} bytes={}",
        first.snapshot.loads, first.snapshot.bytes
    );
    assert!(
        first.snapshot.loads > 0,
        "the request must load the snapshot"
    );
    assert!(
        first.snapshot.bytes > 0,
        "the snapshot must return payload bytes"
    );
    assert_eq!(
        first.snapshot, second.snapshot,
        "two identical requests report identical loads and bytes"
    );
}

/// #7780: count the mounted mutations themselves, not their setup or follow-up reads.
/// The low Roll rating exercises placement and the subsequent blocker refresh.
#[tokio::test]
async fn mark_read_and_rate_each_load_one_snapshot() {
    let library = Library::start().await;
    let conn = library.state().pool.get().await.unwrap();
    let ids: Vec<i32> = conn.query(
        "SELECT next_unread_issue_id FROM threads WHERE user_id=$1 ORDER BY queue_position LIMIT 2",
        &[&library.user_id()],
    ).await.unwrap().iter().map(|r| r.get(0)).collect();
    let [marked, rated] = ids[..] else {
        panic!("two fixture issues")
    };
    let mark = format!("/api/v2/issues/{marked}/read-markers");
    let response = library.send(library.request("POST", &mark, None)).await;
    assert_eq!(response.status, StatusCode::NO_CONTENT, "{}", response.body);
    assert_eq!(
        response.snapshot.loads, 1,
        "mark read must count its blocking load"
    );
    assert!(response.snapshot.bytes > 0);

    let path = format!("/api/v2/issues/{rated}");
    let rate = serde_json::json!({"status":"read", "rating":1.0, "source":"roll_offer", "idempotency_key":"7780-low-rating"});
    let response = library
        .send(library.request("PATCH", &path, Some(&rate)))
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.body);
    assert_eq!(response.body["issue"]["status"], "read");
    assert_eq!(response.body["final_rating"], 1.0);
    assert!(response.body["die_after"].is_number());
    assert_eq!(
        response.snapshot.loads, 1,
        "placement and blocking must share a load"
    );
    assert!(response.snapshot.bytes > 0);

    // A preserved offer can also reactivate a completed series. The stored
    // blocker must reflect the new status and unread issue, not the old thread row.
    let thread: i32 = conn
        .query_one("SELECT thread_id FROM issues WHERE id=$1", &[&rated])
        .await
        .unwrap()
        .get(0);
    conn.execute(
        "UPDATE issues SET status='read' WHERE thread_id=$1",
        &[&thread],
    )
    .await
    .unwrap();
    conn.execute("UPDATE threads SET status='completed', issues_remaining=0, next_unread_issue_id=NULL WHERE id=$1", &[&thread]).await.unwrap();
    // Use #2 of the first series, outside the list of #1s. Taking a later
    // list entry as prerequisite would add a backward edge to a strict list
    // and test historical-cycle containment instead of a healthy blocker.
    let prerequisite: i32 = conn.query_one(
        "SELECT i.id FROM issues i JOIN issues first ON first.thread_id=i.thread_id WHERE first.id=$1 AND i.position=2 AND i.status='unread'",
        &[&marked],
    ).await.unwrap().get(0);
    conn.execute("INSERT INTO dependencies (created_at,source_issue_id,target_issue_id,origin) VALUES (NOW(),$1,$2,'reader')", &[&prerequisite,&rated]).await.unwrap();
    let reopen = serde_json::json!({"status":"unread", "rating":1.5, "source":"roll_offer", "idempotency_key":"7780-reactivate"});
    let response = library
        .send(library.request("PATCH", &path, Some(&reopen)))
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.body);
    assert_eq!(response.snapshot.loads, 1);
    let after = conn
        .query_one(
            "SELECT status,next_unread_issue_id,is_blocked FROM threads WHERE id=$1",
            &[&thread],
        )
        .await
        .unwrap();
    assert_eq!(after.get::<_, String>(0), "active");
    assert_eq!(after.get::<_, Option<i32>>(1), Some(rated));
    assert!(
        after.get::<_, bool>(2),
        "reactivated frontier has an unread prerequisite"
    );
}

#[tokio::test]
async fn roll_eligible_ids_stay_within_the_read_once_budget() {
    let library = Library::start().await;
    let measured = library.assert_read_once(ELIGIBLE).await;
    eprintln!("eligible ids: {:?}", measured.snapshot);
}
