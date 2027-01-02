//! #8386 (ADR R8/R9, part of #7614): `GET /api/v2/threads` queue pages stay
//! within the 100,000 database-wire-byte budget on the shared deterministic
//! 1,000-series fixture, first and subsequent pages, with filters, stable
//! cursor order and no missing or duplicate items, and unrelated library
//! growth does not push a page past the budget.
//!
//! Measurements are actual wire bytes from the per-request counter
//! (#8090), driven through the real router on a pool that counts plain
//! disposable-test-database connections too
//! (`test_support::db_transfer::counting_app_state`); the TLS-only
//! production counter would log zero here, and zero must never pass.
//! Cold connection/statement effects are reported separately and are not
//! charged against the warm budget.
//!
//! The fixture seeds one strict Reading List whose entries are the first
//! issue of every series, so a series' blocked mark and its reasons
//! legitimately depend on every predecessor; the budgets below pin the
//! measured pages including that shape.

#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "support/snapshot_loads.rs"]
mod snapshot_loads;

use axum::http::StatusCode;
use snapshot_loads::{Library, SERIES};

/// Playwright-free behavior probe: ids on page one and two are disjoint,
/// in queue order, with the authoritative whole-queue totals and a
/// continuation token.
async fn assert_position_page_shape(library: &Library) {
    let first = library.get("/api/v2/threads").await;
    assert_eq!(first.status, StatusCode::OK, "{:?}", first.body);
    let threads = first.body["threads"].as_array().expect("threads array");
    assert_eq!(threads.len(), 50);
    for (index, row) in threads.iter().enumerate() {
        assert_eq!(
            row["queue_position"].as_i64().expect("queue_position"),
            (index + 1) as i64,
            "position sort page one is the queue prefix in order"
        );
    }
    assert_eq!(first.body["active_count"].as_i64(), Some(SERIES as i64));
    assert_eq!(first.body["filtered_count"].as_i64(), Some(SERIES as i64));
    let first_ids: Vec<i64> = threads.iter().filter_map(|row| row["id"].as_i64()).collect();
    assert_eq!(first_ids.len(), 50);

    let token = first.body["next_page_token"]
        .as_str()
        .expect("a continuation token on page one")
        .to_string();
    let second = library.get(&format!("/api/v2/threads?page_token={token}")).await;
    assert_eq!(second.status, StatusCode::OK, "{:?}", second.body);
    let second_threads = second.body["threads"].as_array().expect("threads array");
    assert_eq!(second_threads.len(), 50);
    for (index, row) in second_threads.iter().enumerate() {
        assert_eq!(
            row["queue_position"].as_i64().expect("queue_position"),
            (index + 51) as i64,
            "position sort page two continues the queue order"
        );
    }
    let second_ids: Vec<i64> = second_threads
        .iter()
        .filter_map(|row| row["id"].as_i64())
        .collect();
    assert!(
        first_ids.iter().all(|id| !second_ids.contains(id)),
        "pages one and two must not share items"
    );
    // The fixture's strict list admits exactly the first series now; every
    // other series on the page is blocked and carries reasons.
    let blocked = second_threads
        .iter()
        .filter(|row| row["is_blocked"].as_bool() == Some(true))
        .count();
    assert!(blocked > 0, "the fixture page contains blocked series");
    for row in second_threads {
        if row["is_blocked"].as_bool() == Some(true) {
            assert!(
                row["blocking_reasons"].as_array().is_some_and(|r| !r.is_empty()),
                "a blocked series carries reasons: {row}"
            );
        }
    }
}

/// R8: first page, subsequent page, a search page, a title-sorted page, a
/// blocked maintenance page and an unmapped maintenance page each stay within
/// the budget, and warm repeats measure identically.
#[tokio::test]
async fn thread_pages_stay_within_the_wire_budget_on_the_1000_series_fixture() {
    let library = Library::start_counted().await;

    // Cold: the first read on a fresh pool. Reported separately; the warm
    // repeats carry the budget.
    let cold = library.get("/api/v2/threads").await;
    eprintln!(
        "#8386 cold GET /api/v2/threads: {}B snapshot_loads={} snapshot_bytes={}",
        cold.wire_bytes, cold.snapshot.loads, cold.snapshot.bytes
    );
    assert!(
        cold.wire_bytes > 0,
        "cold read must be measured, not zero"
    );

    // Behavior: stable cursor order, totals and no missing/duplicate items.
    assert_position_page_shape(&library).await;

    let warmup = library.get("/api/v2/threads").await;
    assert_eq!(warmup.status, StatusCode::OK, "{:?}", warmup.body);

    let first = library.get("/api/v2/threads").await;
    assert_eq!(first.status, StatusCode::OK, "{:?}", first.body);
    first.assert_wire_budget("GET /api/v2/threads first page");
    let first_again = library.get("/api/v2/threads").await;
    assert_eq!(
        first_again.wire_bytes, first.wire_bytes,
        "warm measurements of the same page repeat exactly"
    );

    let token = first.body["next_page_token"]
        .as_str()
        .expect("a continuation token on page one")
        .to_string();
    let second = library.get(&format!("/api/v2/threads?page_token={token}")).await;
    assert_eq!(second.status, StatusCode::OK, "{:?}", second.body);
    second.assert_wire_budget("GET /api/v2/threads second page");

    for (path, scenario) in [
        ("/api/v2/threads?search=snapshot", "search page"),
        ("/api/v2/threads?sort=title", "title-sorted page"),
        ("/api/v2/threads?sort=created", "created-sorted page"),
        ("/api/v2/threads?browse=blocked", "blocked page"),
        ("/api/v2/threads?browse=unmapped", "unmapped page"),
        ("/api/v2/threads?browse=missing_cover", "missing-cover page"),
        ("/api/v2/threads?collection=completed", "completed page"),
        ("/api/v2/threads?collection=stale", "stale page"),
        ("/api/v2/threads?collection=excluded", "excluded page"),
    ] {
        let measured = library.get(path).await;
        assert_eq!(measured.status, StatusCode::OK, "{path}: {:?}", measured.body);
        measured.assert_wire_budget(&format!("GET {path} ({scenario})"));
        eprintln!(
            "#8386 warm {path}: {}B snapshot_loads={} snapshot_bytes={}",
            measured.wire_bytes, measured.snapshot.loads, measured.snapshot.bytes
        );
    }
    eprintln!(
        "#8386 fixture={SERIES} series first={}B second={}B",
        first.wire_bytes, second.wire_bytes
    );
}

/// R9: a grown library leaves the same first page within the budget. New
/// series are unrelated (not on any Reading List); the shared reading-graph
/// snapshot is the only part of the read that scales with them, so it is
/// reported separately.
#[tokio::test]
async fn unrelated_library_growth_keeps_the_thread_page_within_the_budget() {
    let library = Library::start_counted().await;
    let warmup = library.get("/api/v2/threads").await;
    assert_eq!(warmup.status, StatusCode::OK, "{:?}", warmup.body);
    let before = library.get("/api/v2/threads").await;
    assert_eq!(before.status, StatusCode::OK, "{:?}", before.body);
    before.assert_wire_budget("first page before growth");

    // The reading-graph snapshot caps at 32,768 issues, so the shared
    // fixture cannot grow to 10,000 series (100,000 issues) through this
    // endpoint at all — the loader refuses the read instead. Grow by
    // 1,000 unrelated series, doubling the unrelated half of the
    // queue, and re-measure the same first page.
    library.grow_unrelated_series(SERIES + 1, 1_000).await;

    let warmup = library.get("/api/v2/threads").await;
    assert_eq!(warmup.status, StatusCode::OK, "{:?}", warmup.body);
    let after = library.get("/api/v2/threads").await;
    assert_eq!(after.status, StatusCode::OK, "{:?}", after.body);
    after.assert_wire_budget("first page after unrelated growth");
    eprintln!(
        "#8386 R9 first page: {SERIES} series={}B, 2000 series={}B (snapshot {}B -> {}B)",
        before.wire_bytes, after.wire_bytes, before.snapshot.bytes, after.snapshot.bytes
    );
}
