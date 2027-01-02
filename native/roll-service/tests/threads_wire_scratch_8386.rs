//! Scratch measurement for #8386: current wire bytes of the threads page.

#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "support/snapshot_loads.rs"]
mod snapshot_loads;

use axum::http::StatusCode;
use snapshot_loads::{Library, SERIES};

#[tokio::test]
async fn measure_threads_page_wire_bytes() {
    let library = Library::start_counted().await;
    let warmup = library.get("/api/v2/threads").await;
    assert_eq!(warmup.status, StatusCode::OK, "{:?}", warmup.body);

    for path in [
        "/api/v2/threads?sort=title",
        "/api/v2/threads?sort=title",
        "/api/v2/threads?sort=created",
        "/api/v2/threads?sort=created",
        "/api/v2/threads",
        "/api/v2/threads",
        "/api/v2/threads?browse=unmapped",
        "/api/v2/threads?browse=missing_cover",
        "/api/v2/threads?browse=upcoming",

        "/api/v2/threads",
        "/api/v2/threads?page_size=50&page_token=",
        "/api/v2/threads?browse=blocked",
        "/api/v2/threads?browse=ready",
        "/api/v2/threads?search=snapshot",
        "/api/v2/threads?sort=title",
        "/api/v2/threads?collection=completed",
    ] {
        let measured = library.get(path).await;
        let rows = measured.body.get("threads").and_then(|t| t.as_array()).map(|a| a.len()).unwrap_or(usize::MAX);
        if path == "/api/v2/threads" || path == "/api/v2/threads?sort=title" {
            if let Some(arr) = measured.body.get("threads").and_then(|t| t.as_array()) {
                let with_reasons = arr.iter().filter(|r| r.get("blocking_reasons").and_then(|b| b.as_array()).map(|a| !a.is_empty()).unwrap_or(false)).count();
                let total_reasons: usize = arr.iter().map(|r| r.get("blocking_reasons").and_then(|b| b.as_array()).map(|a| a.len()).unwrap_or(0)).sum();
                eprintln!("#8386 reasons path={path} rows={} total_reasons={}", with_reasons, total_reasons);
                for r in arr.iter().take(3) {
                    eprintln!("#8386 sample reasons {:?}", r.get("blocking_reasons"));
                }
            }
            if let Some(arr) = measured.body.get("threads").and_then(|t| t.as_array()) {
                let mut totals: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
                for row in arr {
                    for (k, v) in row.as_object().unwrap() {
                        *totals.entry(k.clone()).or_default() += v.to_string().len();
                    }
                }
                eprintln!("#8386 totals for {path}: {totals:?}");
            }
            if let Some(first) = measured.body.get("threads").and_then(|t| t.as_array()).and_then(|a| a.first()) {
                let mut sizes: Vec<(String, usize)> = first.as_object().unwrap().iter().map(|(k, v)| (k.clone(), v.to_string().len())).collect();
                sizes.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
                eprintln!("#8386 fields for {path}: {sizes:?}");
            }
        }
        eprintln!(
            "#8386 measure {path}: status={} wire={}B body_rows={} body_bytes={} snapshot_loads={} snapshot_bytes={}",
            measured.status, measured.wire_bytes, rows, measured.body.to_string().len(), measured.snapshot.loads, measured.snapshot.bytes
        );
    }

    // Page 2 via cursor.
    let first = library.get("/api/v2/threads").await;
    eprintln!(
        "#8386 first page: wire={}B next_token={}",
        first.wire_bytes,
        first.body.get("next_page_token").cloned().unwrap_or(serde_json::Value::Null)
    );
    if let Some(token) = first.body.get("next_page_token").and_then(|v| v.as_str()) {
        let second = library.get(&format!("/api/v2/threads?page_token={token}")).await;
        eprintln!(
            "#8386 second page: wire={}B snapshot_loads={} snapshot_bytes={}",
            second.wire_bytes, second.snapshot.loads, second.snapshot.bytes
        );
    }
    // R9: unrelated library growth must not inflate the page read.
    let before = library.get("/api/v2/threads").await;
    eprintln!("#8386 before growth: wire={}B", before.wire_bytes);
    library.grow_unrelated_series(SERIES + 1, 9_000).await;
    let warmup = library.get("/api/v2/threads").await;
    assert_eq!(warmup.status, StatusCode::OK);
    let after = library.get("/api/v2/threads").await;
    eprintln!(
        "#8386 after growth to 10000 series: wire={}B snapshot_loads={} snapshot_bytes={}",
        after.wire_bytes, after.snapshot.loads, after.snapshot.bytes
    );
    eprintln!("#8386 fixture={SERIES} series");
}
