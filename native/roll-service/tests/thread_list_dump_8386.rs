#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Scratch dump for #8386: inspect what thread-list bodies contain.

#[path = "support/snapshot_loads.rs"]
mod snapshot_loads;

use axum::http::StatusCode;
use snapshot_loads::Library;

#[tokio::test]
async fn thread_list_dump_8386() {
    let library = Library::start_counted().await;
    let warmup = library.get("/api/v2/threads?page_size=50").await;
    assert_eq!(warmup.status, StatusCode::OK, "{:?}", warmup.body);

    for scenario in [
        "/api/v2/threads?page_size=50",
        "/api/v2/threads?sort=created&page_size=50",
    ] {
        let measured = library.get(scenario).await;
        assert_eq!(measured.status, StatusCode::OK, "{:?}", measured.body);
        let body = &measured.body;
        let threads = body["threads"].as_array().expect("threads");
        let first = &threads[0];
        let mut keys: Vec<&str> = first.as_object().unwrap().keys().map(String::as_str).collect();
        keys.sort();
        eprintln!(
            "#8386-dump {scenario}: threads={} wire={} body_len={} first_keys={:?}",
            threads.len(),
            measured.wire_bytes,
            body.to_string().len(),
            keys,
        );
        // Per-field JSON size of the first thread, to find what inflates.
        let field_sizes: Vec<(String, usize)> = first
            .as_object()
            .unwrap()
            .iter()
            .map(|(k, v)| (k.clone(), v.to_string().len()))
            .collect();
        eprintln!("#8386-dump {scenario}: field_sizes={:?}", field_sizes);
        let persistent_size: Vec<(String, usize)> = first
            .as_object()
            .unwrap()
            .iter()
            .map(|(k, v)| (k.clone(), v.to_string().len()))
            .filter(|(_, len)| *len > 1_000)
            .collect();
        eprintln!(
            "#8386-dump {scenario}: fields_over_1kb={:?}",
            persistent_size
        );
        let maintenance_affected = first
            .get("maintenance")
            .and_then(|m| m.get("affected_issues"))
            .map(|v| v.to_string())
            .unwrap_or_default();
        eprintln!(
            "#8386-dump {scenario}: first thread id={} upcoming={} maintenance_affected={} tags={}",
            first["id"],
            first.get("upcoming").map(|v| v.to_string()).unwrap_or_default(),
            maintenance_affected,
            first["tags"].to_string(),
        );
        // Total bytes of raw per-thread JSON alone.
        let threads_len: usize = threads.iter().map(|t| t.to_string().len()).sum();
        eprintln!("#8386-dump {scenario}: sum of thread JSON bytes = {threads_len}");
        assert_eq!(threads.len(), 50);
    }
}
