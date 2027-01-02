#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #8386 (ADR R8/R9, part of #7614): My Comics thread-list pages stay within
//! the 100,000 database-wire-byte budget on the shared deterministic
//! 1,000-series fixture, and unrelated library growth does not inflate an
//! unchanged page.
//!
//! Measurements are actual wire bytes from the per-request counter (#8090),
//! driven through the real router on a pool that counts plain
//! disposable-test-database connections too
//! (`test_support::db_transfer::counting_app_state`); the TLS-only
//! production counter would log zero here, and zero must never pass.

#[path = "support/snapshot_loads.rs"]
mod snapshot_loads;

use axum::http::StatusCode;
use snapshot_loads::{Library, SERIES};

#[tokio::test]
async fn thread_list_pages_stay_within_the_wire_budget_on_the_1000_series_fixture() {
    let library = Library::start_counted().await;

    let report = |scenario: &str, measured: &snapshot_loads::Measured| {
        eprintln!(
            "#8386 {scenario}: wire={} snapshot_bytes={} snapshot_loads={}",
            measured.wire_bytes,
            measured.snapshot.bytes,
            measured.snapshot.loads,
        );
    };

    // Warm the pool so cold connection/statement effects stay out of the
    // per-page budget (the db_transfer_budget suite reports cold separately).
    let warmup = library.get("/api/v2/threads?page_size=50").await;
    assert_eq!(warmup.status, StatusCode::OK, "{:?}", warmup.body);

    let first = library.get("/api/v2/threads?page_size=50").await;
    assert_eq!(first.status, StatusCode::OK, "{:?}", first.body);
    report("warm first page (position, 50)", &first);
    first.assert_wire_budget("#8386 warm first page (position, 50)");

    let token = first.body["next_page_token"]
        .as_str()
        .expect("first page has a next page")
        .to_owned();
    let second = library
        .get(&format!("/api/v2/threads?page_size=50&page_token={token}"))
        .await;
    assert_eq!(second.status, StatusCode::OK, "{:?}", second.body);
    report("warm subsequent page (position, 50)", &second);
    second.assert_wire_budget("#8386 warm subsequent page (position, 50)");

    // A title-sorted page has no blocked grouping; both the cursor and the
    // boundary are stored, so it isolates the graph-scoped cost.
    let title = library
        .get("/api/v2/threads?sort=title&page_size=50")
        .await;
    assert_eq!(title.status, StatusCode::OK, "{:?}", title.body);
    report("warm first page (title, 50)", &title);
    title.assert_wire_budget("#8386 warm first page (title, 50)");

    let blocked = library
        .get("/api/v2/threads?browse=blocked&page_size=50")
        .await;
    assert_eq!(blocked.status, StatusCode::OK, "{:?}", blocked.body);
    report("warm browse=blocked page", &blocked);
    blocked.assert_wire_budget("#8386 warm browse=blocked page");

    // R9: unrelated growth to 10,000 series must not increase the same
    // unchanged first page's transfer.
    library.grow_unrelated_series(SERIES + 1, 9_000).await;
    let warmup = library.get("/api/v2/threads?page_size=50").await;
    assert_eq!(warmup.status, StatusCode::OK, "{:?}", warmup.body);
    let grown = library.get("/api/v2/threads?page_size=50").await;
    assert_eq!(grown.status, StatusCode::OK, "{:?}", grown.body);
    report("grown-library first page", &grown);
    grown.assert_wire_budget("#8386 grown-library first page");
    assert!(
        grown.wire_bytes <= first.wire_bytes,
        "#8386 unrelated growth increased the unchanged page: {} -> {}",
        first.wire_bytes,
        grown.wire_bytes
    );

    // The requested page is unchanged after growth, and the totals stay
    // honest (active_count reflects the grown library, not the page).
    assert_eq!(
        grown.body["threads"], first.body["threads"],
        "#8386 unrelated growth changed the first page"
    );
    assert_eq!(
        grown.body["active_count"].as_i64(),
        Some(10_000),
        "#8386 active_count must stay honest after growth: {:?}",
        grown.body["active_count"]
    );
}
