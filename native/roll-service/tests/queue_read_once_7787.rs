//! #7787: one Queue page loads the reading order once and stays inside the
//! owner's budget for one action (#7616).
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "support/snapshot_loads.rs"]
mod snapshot_loads;

use snapshot_loads::Library;

#[tokio::test]
async fn queue_reads_stay_within_the_read_once_budget() {
    let library = Library::start().await;
    let first = library.assert_read_once("/api/v2/threads").await;
    let token = first.body["next_page_token"].as_str().expect("next page");
    let threads = first.body["threads"].as_array().expect("threads");
    let thread_id = &threads[0]["id"];
    assert_eq!(threads[0]["issues_remaining"], 10);
    assert_eq!(threads[0]["next_unread_issue_number"], "1");
    for uri in [
        format!("/api/v2/threads?page_token={token}"),
        "/api/v2/threads?browse=upcoming".to_string(),
        "/api/v2/threads?browse=blocked".to_string(),
        "/api/v2/threads?browse=ready".to_string(),
        "/api/v2/threads?collection=stale".to_string(),
        format!("/api/v2/threads/{thread_id}"),
    ] {
        library.assert_read_once(&uri).await;
    }
}
