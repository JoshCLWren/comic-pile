#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Temporary measurement of `GET /api/v2/threads` wire bytes by phase.

use std::fmt::Write;

#[path = "support/snapshot_loads.rs"]
mod snapshot_loads;

use snapshot_loads::Library;

#[tokio::test]
async fn measure_threads_wire_bytes() {
    let library = Library::start_counted().await;
    let mut out = String::new();
    for sort in ["position", "title", "created", "position"] {
        let path = format!("/api/v2/threads?sort={sort}");
        let m = library.get(&path).await;
        assert_eq!(m.status, 200, "{sort}: {}", m.body);
        let n = m.body["threads"].as_array().map(|a| a.len()).unwrap_or(0);
        let _ = writeln!(
            out,
            "TOTAL sort={sort}: status={} wire={}B threads={} active={} filtered={}",
            m.status,
            m.wire_bytes,
            n,
            m.body["active_count"],
            m.body["filtered_count"]
        );
    }
    for uri in [
        "/api/v2/threads?browse=blocked",
        "/api/v2/threads?browse=ready",
        "/api/v2/threads?browse=upcoming",
    ] {
        let m = library.get(uri).await;
        let _ = writeln!(
            out,
            "TOTAL {uri}: status={} wire={}B threads={}",
            m.status,
            m.wire_bytes,
            m.body["threads"].as_array().map(|a| a.len()).unwrap_or(0)
        );
    }
    std::fs::write("/tmp/opencode/threads_measure.txt", &out).expect("write measure output");
}
