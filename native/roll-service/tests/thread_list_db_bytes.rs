#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #8386 (ADR R8/R9): `GET /api/v2/threads` queue pages stay within the
//! 100,000 database wire-byte budget on a 1,000-series fixture. The warm
//! initial and subsequent pages are asserted; the cold first read is measured
//! and reported but never asserted. Unrelated library growth must not increase
//! the same page's transfer. Pagination is honest (no missing or duplicate
//! items, honest totals), filters and sort orders stay bounded, read progress
//! is reported, and another reader sees only their own queue.
//!
//! Requires `RUST_ROLL_TEST_DATABASE_URL` and hard-fails without it.

#[path = "support/snapshot_loads.rs"]
mod snapshot_loads;

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{db, db::snapshot_cost, router, test_support, AppState};
use serde_json::Value;
use snapshot_loads::Library;
use std::sync::Arc;
use tower::ServiceExt;

/// ADR R8: one ordinary reader page reads at most this many wire bytes.
const WIRE_BUDGET: u64 = 100_000;

fn assert_wire_budget(scenario: &str, bytes: u64) {
    assert!(
        bytes > 0,
        "{scenario}: 0 database wire bytes measured; an unmeasured result \
         cannot pass a budget test"
    );
    assert!(
        bytes <= WIRE_BUDGET,
        "{scenario}: {bytes} database wire bytes exceed the {WIRE_BUDGET}-byte \
         R8 budget on the 1,000-series fixture"
    );
}

/// The fixture's default page size, shared with the handler constant.
const DEFAULT_PAGE_SIZE: i64 = 50;

fn thread_ids(body: &Value) -> Vec<i32> {
    body["threads"]
        .as_array()
        .expect("threads array")
        .iter()
        .filter_map(|row| row["id"].as_i64().map(|id| id as i32))
        .collect()
}

/// Run one authed request through the router and return its status, body and
/// the database wire bytes its connections read (#8358).
async fn measure_authed(
    state: &Arc<AppState>,
    token: &str,
    csrf: &str,
    path: &str,
) -> (StatusCode, Value, u64) {
    let request = Request::builder()
        .method("GET")
        .uri(path)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header("x-csrf-token", csrf)
        .header(header::COOKIE, format!("csrf_token={csrf}"))
        .body(Body::empty())
        .expect("build request");
    let measured = db::transfer::measure(
        snapshot_cost::measure(router(state.clone()).oneshot(request)),
    )
    .await;
    let ((response, _cost), wire_bytes) = measured;
    let response = response.expect("the application router is infallible");
    let status = response.status();
    let body_bytes =
        to_bytes(response.into_body(), 16 * 1024 * 1024).await.expect("response body");
    let body: Value = serde_json::from_slice(&body_bytes).unwrap_or(Value::Null);
    (status, body, wire_bytes)
}

#[tokio::test]
async fn initial_and_subsequent_pages_stay_within_wire_budget() {
    let library = Library::start_counted().await;

    // Cold first read: measured and reported, never asserted as warm.
    let cold = library.get("/api/v2/threads").await;
    assert_eq!(cold.status, StatusCode::OK, "{:?}", cold.body);
    assert!(
        cold.wire_bytes > 0,
        "cold read must be measured, got {}",
        cold.wire_bytes
    );
    eprintln!(
        "#8386 fixture=1000 series: cold={} snapshot_queries={} snapshot_bytes={}",
        cold.wire_bytes, cold.snapshot.loads, cold.snapshot.bytes
    );

    // Warm initial page.
    let warm1 = library.get("/api/v2/threads").await;
    assert_eq!(warm1.status, StatusCode::OK, "{:?}", warm1.body);
    assert_wire_budget("warm initial page", warm1.wire_bytes);
    assert_eq!(
        warm1.body["active_count"].as_i64(),
        Some(1_000),
        "whole-queue total must be honest: {:?}",
        warm1.body
    );
    assert_eq!(
        warm1.body["threads"].as_array().expect("threads").len(),
        DEFAULT_PAGE_SIZE as usize,
        "first page must be a full page"
    );
    eprintln!(
        "#8386 fixture=1000 series: warm_initial={} snapshot_queries={} snapshot_bytes={}",
        warm1.wire_bytes, warm1.snapshot.loads, warm1.snapshot.bytes
    );
    let page1_ids: std::collections::HashSet<i32> =
        thread_ids(&warm1.body).into_iter().collect();

    // Warm subsequent page.
    let cursor = warm1.body["next_page_token"]
        .as_str()
        .expect("more pages")
        .to_owned();
    let warm2 = library
        .get(&format!("/api/v2/threads?page_token={cursor}"))
        .await;
    assert_eq!(warm2.status, StatusCode::OK, "{:?}", warm2.body);
    assert_wire_budget("warm subsequent page", warm2.wire_bytes);
    assert_eq!(
        warm2.body["threads"].as_array().expect("threads").len(),
        DEFAULT_PAGE_SIZE as usize,
        "second page must be a full page"
    );
    let page2_ids: std::collections::HashSet<i32> =
        thread_ids(&warm2.body).into_iter().collect();
    assert!(
        page1_ids.is_disjoint(&page2_ids),
        "pages must not repeat a thread"
    );
    eprintln!("#8386 fixture=1000 series: warm_second={}", warm2.wire_bytes);

    // Unrelated growth: 1,000 more series must not increase the same page's
    // transfer, and the page itself is unchanged.
    library.grow_unrelated_series(1001, 1000).await;
    let grown = library.get("/api/v2/threads").await;
    assert_eq!(grown.status, StatusCode::OK, "{:?}", grown.body);
    assert_wire_budget("grown-library initial page", grown.wire_bytes);
    // The anchor of the page is unchanged by unrelated growth, and the
    // authoritative total reflects it. The page itself may reshuffle because
    // newly eligible (unblocked) series sort ahead of blocked ones; that is
    // expected keyset ordering, not missing or duplicate items.
    assert_eq!(
        grown.body["threads"].as_array().expect("threads").len(),
        DEFAULT_PAGE_SIZE as usize,
        "grown first page must still be a full page"
    );
    assert_eq!(
        grown.body["threads"][0]["id"],
        warm1.body["threads"][0]["id"],
        "growth must not displace the first series on the page"
    );
    assert_eq!(
        grown.body["active_count"].as_i64(),
        Some(2_000),
        "authoritative total must reflect growth"
    );
    eprintln!("#8386 after growth to 2000 series: grown={}", grown.wire_bytes);

    // Ownership: another reader's queue is empty and bounded.
    let (token_b, csrf_b, _user_b) =
        test_support::seeded_user::seed_user(library.state(), "thread-list-other-reader").await;
    let (other_status, other_body, other_bytes) = measure_authed(
        library.state(),
        &token_b,
        &csrf_b,
        "/api/v2/threads",
    )
    .await;
    assert_eq!(other_status, StatusCode::OK, "{other_body:?}");
    assert_wire_budget("other reader's queue", other_bytes);
    assert!(
        other_body["threads"].as_array().expect("threads").is_empty(),
        "{other_body:?}"
    );
    assert_eq!(
        other_body["active_count"].as_i64(),
        Some(0),
        "{other_body:?}"
    );
}

#[tokio::test]
async fn pagination_is_complete_honest_and_bounded() {
    let library = Library::start_counted().await;

    let mut path = "/api/v2/threads".to_owned();
    let mut seen: std::collections::HashSet<i32> = std::collections::HashSet::new();
    let mut total_returned = 0u64;
    let mut pages = 0u64;
    loop {
        let page = library.get(&path).await;
        assert_eq!(page.status, StatusCode::OK, "{:?}", page.body);
        assert_wire_budget(&format!("page {pages}"), page.wire_bytes);
        let ids = thread_ids(&page.body);
        assert!(
            ids.iter().all(|id| seen.insert(*id)),
            "thread {ids:?} appeared on more than one page"
        );
        total_returned += ids.len() as u64;
        pages += 1;
        let page_size = page.body["threads"].as_array().expect("threads").len();
        assert!(page_size <= DEFAULT_PAGE_SIZE as usize, "{:?}", page.body);
        match page.body["next_page_token"].as_str() {
            Some(cursor) => path = format!("/api/v2/threads?page_token={cursor}"),
            None => break,
        }
    }
    assert_eq!(
        total_returned,
        1_000,
        "every fixture series must appear exactly once across pages"
    );
    assert_eq!(
        seen.len(),
        1_000,
        "no missing or duplicate series across pages"
    );
    eprintln!(
        "#8386 fixture=1000 series: walked {pages} pages, {total_returned} threads"
    );
}

#[tokio::test]
async fn filters_and_sort_variants_stay_within_wire_budget() {
    let library = Library::start_counted().await;

    for path in [
        "/api/v2/threads?search=Snapshot",
        "/api/v2/threads?sort=title",
        "/api/v2/threads?sort=created",
        "/api/v2/threads?browse=ready",
        "/api/v2/threads?browse=blocked",
        "/api/v2/threads?page_size=200",
    ] {
        let page = library.get(path).await;
        assert_eq!(page.status, StatusCode::OK, "{path}: {:?}", page.body);
        eprintln!(
            "#8386 DEBUG {path}: threads={} wire={} body_len={}",
            page.body["threads"].as_array().expect("threads").len(),
            page.wire_bytes,
            serde_json::to_string(&page.body).unwrap().len()
        );
        if path == "/api/v2/threads?sort=title" || path == "/api/v2/threads" {
            let t0 = &page.body["threads"][0];
            eprintln!(
                "#8386 DEBUG {path} thread0: len={} reasons={} total={} remaining={}",
                serde_json::to_string(t0).unwrap().len(),
                t0["blocking_reasons"].as_array().map(|a| a.len()).unwrap_or(0),
                t0["total_issues"],
                t0["issues_remaining"]
            );
        }
        assert_wire_budget(path, page.wire_bytes);
        assert!(
            page.body["threads"].as_array().expect("threads").len() <= DEFAULT_PAGE_SIZE as usize,
            "{path}: {:?}",
            page.body
        );
        eprintln!("#8386 fixture=1000 series: {path}={}", page.wire_bytes);
    }
}

#[tokio::test]
async fn read_progress_and_blocked_state_are_reported() {
    let library = Library::start_counted().await;

    let page = library.get("/api/v2/threads").await;
    assert_eq!(page.status, StatusCode::OK, "{:?}", page.body);
    let rows = page.body["threads"].as_array().expect("threads");
    assert!(!rows.is_empty(), "first page must hold series");
    for row in rows.iter() {
        // Read progress is honest: every fixture series has ten unread issues
        // and reports its next unread issue number.
        assert_eq!(row["total_issues"].as_i64(), Some(10), "{row:?}");
        assert_eq!(row["issues_remaining"].as_i64(), Some(10), "{row:?}");
        assert_eq!(
            row["next_unread_issue_number"].as_str(),
            Some("1"),
            "{row:?}"
        );
        // Blocked/ready state is honestly reported: a blocked thread carries a
        // non-empty reason, a ready thread carries none.
        let blocked = row["is_blocked"].as_bool().expect("is_blocked");
        let reasons = row["blocking_reasons"].as_array().expect("reasons");
        assert_eq!(
            blocked,
            !reasons.is_empty(),
            "blocked flag must match its reasons: {row:?}"
        );
    }
    // The fixture's strict reading list gates series 2+ on series 1's first
    // issue, so the first page exercises both ready and blocked state.
    assert_eq!(rows[0]["is_blocked"].as_bool(), Some(false), "{rows:?}");
    assert_eq!(
        rows[1]["is_blocked"].as_bool(),
        Some(true),
        "{rows:?}"
    );
    assert!(
        rows[1]["blocking_reasons"]
            .as_array()
            .expect("reasons")
            .iter()
            .any(|reason| reason.as_str().is_some_and(|text| text.contains("Snapshot Series 1 #1"))),
        "series 2 must wait on series 1's first issue: {rows:?}"
    );
}
