#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Temporary measurement of `GET /api/v2/threads` wire bytes.

use std::fmt::Write;

#[path = "support/snapshot_loads.rs"]
mod snapshot_loads;

use snapshot_loads::Library;

#[tokio::test]
async fn measure_threads_wire_bytes() {
    let library = Library::start_counted().await;
    let mut out = String::new();
    let first = library.get("/api/v2/threads").await;
    assert_eq!(first.status, 200, "{}", first.body);
    let n = first.body["threads"].as_array().unwrap().len();
    let _ = writeln!(
        out,
        "THREADS_MEASURE first_page={}B wire={}B threads={} active_count={} filtered={}",
        first.wire_bytes, first.wire_bytes, n,
        first.body["active_count"], first.body["filtered_count"]
    );
    // second page
    let token = first.body["next_page_token"].as_str().expect("next page");
    let second = library
        .get(&format!("/api/v2/threads?page_token={token}"))
        .await;
    let _ = writeln!(
        out,
        "THREADS_MEASURE second_page={}B wire={}B threads={}",
        second.wire_bytes, second.wire_bytes,
        second.body["threads"].as_array().unwrap().len()
    );
    // filters
    for uri in [
        "/api/v2/threads?search=snapshot",
        "/api/v2/threads?sort=title",
        "/api/v2/threads?sort=created",
        "/api/v2/threads?browse=blocked",
        "/api/v2/threads?browse=ready",
        "/api/v2/threads?browse=upcoming",
    ] {
        let m = library.get(uri).await;
        let _ = writeln!(
            out,
            "THREADS_MEASURE {uri}: status={} wire={}B threads={}",
            m.status,
            m.wire_bytes,
            m.body["threads"].as_array().map(|a| a.len()).unwrap_or(0)
        );
    }
    std::fs::write("/tmp/opencode/threads_measure.txt", &out).expect("write measure output");
}
