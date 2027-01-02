#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Scratch measurement for #8386: where do thread-list wire bytes go?

#[path = "support/snapshot_loads.rs"]
mod snapshot_loads;

use axum::http::StatusCode;
use snapshot_loads::{Library, SERIES};

#[tokio::test]
async fn thread_list_wire_probe() {
    let library = Library::start_counted().await;

    let report = |scenario: &str, measured: &snapshot_loads::Measured| {
        let body_len = measured.body.to_string().len();
        eprintln!(
            "#8386-probe {scenario}: wire={} snapshot_bytes={} snapshot_loads={} body_len={}",
            measured.wire_bytes,
            measured.snapshot.bytes,
            measured.snapshot.loads,
            body_len,
        );
    };

    let warmup = library.get("/api/v2/threads?page_size=50").await;
    assert_eq!(warmup.status, StatusCode::OK, "{:?}", warmup.body);

    let first = library.get("/api/v2/threads?page_size=50").await;
    assert_eq!(first.status, StatusCode::OK, "{:?}", first.body);
    report("position first page", &first);

    let first_again = library.get("/api/v2/threads?page_size=50").await;
    report("position first page again", &first_again);

    for sort in ["title", "created"] {
        let page = library
            .get(&format!("/api/v2/threads?sort={sort}&page_size=50"))
            .await;
        report(&format!("{sort} first page"), &page);
    }

    let page1 = library.get("/api/v2/threads?page_size=10").await;
    let page2 = library.get("/api/v2/threads?page_size=200").await;
    report("page_size=10", &page1);
    report("page_size=200", &page2);

    let blocked = library
        .get("/api/v2/threads?browse=blocked&page_size=50")
        .await;
    report("browse=blocked", &blocked);
    let ready = library
        .get("/api/v2/threads?browse=ready&page_size=50")
        .await;
    report("browse=ready", &ready);
    let upcoming = library
        .get("/api/v2/threads?browse=upcoming&page_size=50")
        .await;
    report("browse=upcoming", &upcoming);

    let stale = library.get("/api/v2/threads?collection=stale").await;
    report("collection=stale", &stale);

    // Growth invariance.
    library.grow_unrelated_series(SERIES + 1, 9_000).await;
    let warmup = library.get("/api/v2/threads?page_size=50").await;
    assert_eq!(warmup.status, StatusCode::OK, "{:?}", warmup.body);
    let grown = library.get("/api/v2/threads?page_size=50").await;
    report("grown first page", &grown);
    let grown_title = library
        .get("/api/v2/threads?sort=title&page_size=50")
        .await;
    report("grown title first page", &grown_title);
}
