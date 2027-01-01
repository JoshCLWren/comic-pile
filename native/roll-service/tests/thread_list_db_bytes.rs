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

fn authed_request(token: &str, csrf: &str, path: &str) -> Request<Body> {
    Request::builder()
        .method("GET")
        .uri(path)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header("x-csrf-token", csrf)
        .header(header::COOKIE, format!("csrf_token={csrf}"))
        .body(Body::empty())
        .expect("build request")
}

/// Run one authed request through the router and return its status, body and
/// the database wire bytes its connections read (#8358).
async fn measure_authed(
    state: &Arc<AppState>,
    token: &str,
    csrf: &str,
    path: &str,
) -> (StatusCode, Value, u64) {
    let measured = db::transfer::measure(
        snapshot_cost::measure(router(state.clone()).oneshot(authed_request(token, csrf, path))),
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

#[tokio::test]
async fn initial_and_subsequent_pages_stay_within_wire_budget() {
    let library = Library::start_counted().await;
    let token = &library.token;
    let csrf = &library.csrf;

    // Cold first read: measured and reported, never asserted as warm.
    let (cold_status, cold_body, cold_bytes) = measure_authed(
        library.state(),
        token,
        csrf,
        "/api/v2/threads",
    )
    .await;
    assert_eq!(cold_status, StatusCode::OK, "{cold_body:?}");
    assert!(
        cold_bytes > 0,
        "cold read must be measured, got {cold_bytes}"
    );
    eprintln!(
        "#8386 fixture={SERIES} series: cold={cold_bytes}"
    );

    // Warm initial page.
    let (warm1_status, warm1_body, warm1_bytes) = measure_authed(
        library.state(),
        token,
        csrf,
        "/api/v2/threads",
    )
    .await;
    assert_eq!(warm1_status, StatusCode::OK, "{warm1_body:?}");
    assert_wire_budget("warm initial page", warm1_bytes);
    assert_eq!(
        warm1_body["active_count"].as_i64(),
        Some(SERIES as i64),
        "whole-queue total must be honest: {warm1_body:?}"
    );
    assert_eq!(
        warm1_body["threads"].as_array().expect("threads").len(),
        DEFAULT_PAGE_SIZE as usize,
        "first page must be a full page"
    );
    eprintln!(
        "#8386 fixture={SERIES} series: warm_initial={warm1_bytes}"
    );
    let page1_ids: std::collections::HashSet<i32> =
        thread_ids(&warm1_body).into_iter().collect();

    // Warm subsequent page.
    let cursor = warm1_body["next_page_token"]
        .as_str()
        .expect("more pages")
        .to_owned();
    let (warm2_status, warm2_body, warm2_bytes) = measure_authed(
        library.state(),
        token,
        csrf,
        &format!("/api/v2/threads?page_token={cursor}"),
    )
    .await;
    assert_eq!(warm2_status, StatusCode::OK, "{warm2_body:?}");
    assert_wire_budget("warm subsequent page", warm2_bytes);
    assert_eq!(
        warm2_body["threads"].as_array().expect("threads").len(),
        DEFAULT_PAGE_SIZE as usize,
        "second page must be a full page"
    );
    let page2_ids: std::collections::HashSet<i32> =
        thread_ids(&warm2_body).into_iter().collect();
    assert!(
        page1_ids.is_disjoint(&page2_ids),
        "pages must not repeat a thread"
    );
    eprintln!(
        "#8386 fixture={SERIES} series: warm_second={warm2_bytes}"
    );

    // Unrelated growth: 1,000 more series must not increase the same page's
    // transfer, and the page itself is unchanged.
    library.grow_unrelated_series(SERIES + 1, 1000).await;
    let (grown_status, grown_body, grown_bytes) = measure_authed(
        library.state(),
        token,
        csrf,
        "/api/v2/threads",
    )
    .await;
    assert_eq!(grown_status, StatusCode::OK, "{grown_body:?}");
    assert_wire_budget("grown-library initial page", grown_bytes);
    assert!(
        grown_bytes <= warm1_bytes,
        "unrelated growth increased transfer: warm={warm1_bytes} grown={grown_bytes}"
    );
    assert_eq!(
        thread_ids(&grown_body),
        thread_ids(&warm1_body),
        "growth must not change the first page"
    );
    assert_eq!(
        grown_body["active_count"].as_i64(),
        Some((2 * SERIES) as i64),
        "authoritative total must reflect growth"
    );
    eprintln!(
        "#8386 after growth to {} series: grown={grown_bytes}",
        2 * SERIES
    );

    // Ownership: another reader's queue is empty and bounded.
    let (token_b, csrf_b, _user_b) =
        test_support::seeded_user::seed_user(library.state(), "thread-list-other-reader").await;
    let (other_status, other_body, other_bytes) =
        measure_authed(library.state(), &token_b, &csrf_b, "/api/v2/threads").await;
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
    let token = &library.token;
    let csrf = &library.csrf;

    let mut path = "/api/v2/threads".to_owned();
    let mut seen: std::collections::HashSet<i32> = std::collections::HashSet::new();
    let mut total_returned = 0u64;
    let mut pages = 0u64;
    loop {
        let (status, body, bytes) = measure_authed(library.state(), token, csrf, &path).await;
        assert_eq!(status, StatusCode::OK, "{body:?}");
        assert_wire_budget(&format!("page {pages}"), bytes);
        let ids = thread_ids(&body);
        assert!(
            ids.iter().all(|id| seen.insert(*id)),
            "thread {ids:?} appeared on more than one page"
        );
        total_returned += ids.len() as u64;
        pages += 1;
        let page_size = body["threads"].as_array().expect("threads").len();
        assert!(page_size <= DEFAULT_PAGE_SIZE as usize, "{body:?}");
        match body["next_page_token"].as_str() {
            Some(token) => path = format!("/api/v2/threads?page_token={token}"),
            None => break,
        }
    }
    assert_eq!(
        total_returned,
        SERIES as u64,
        "every fixture series must appear exactly once across pages"
    );
    assert_eq!(
        seen.len(),
        SERIES as usize,
        "no missing or duplicate series across pages"
    );
    eprintln!(
        "#8386 fixture={SERIES} series: walked {pages} pages, {total_returned} threads"
    );
}

#[tokio::test]
async fn filters_and_sort_variants_stay_within_wire_budget() {
    let library = Library::start_counted().await;
    let token = &library.token;
    let csrf = &library.csrf;

    for path in [
        "/api/v2/threads?search=Snapshot",
        "/api/v2/threads?sort=title",
        "/api/v2/threads?sort=created",
        "/api/v2/threads?browse=ready",
        "/api/v2/threads?browse=blocked",
        "/api/v2/threads?page_size=200",
    ] {
        let (status, body, bytes) = measure_authed(library.state(), token, csrf, path).await;
        assert_eq!(status, StatusCode::OK, "{path}: {body:?}");
        assert_wire_budget(path, bytes);
        assert!(
            body["threads"].as_array().expect("threads").len() <= DEFAULT_PAGE_SIZE as usize,
            "{path}: {body:?}"
        );
        eprintln!("#8386 fixture={SERIES} series: {path}={bytes}");
    }
}

#[tokio::test]
async fn read_progress_and_blocked_state_are_reported() {
    let library = Library::start_counted().await;
    let token = &library.token;
    let csrf = &library.csrf;

    let (status, body, _bytes) = measure_authed(library.state(), token, csrf, "/api/v2/threads").await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    for row in body["threads"].as_array().expect("threads").iter() {
        // Every fixture series has ten unread issues and a next issue.
        assert_eq!(row["total_issues"].as_i64(), Some(10), "{row:?}");
        assert_eq!(row["issues_remaining"].as_i64(), Some(10), "{row:?}");
        assert!(row["next_unread_issue_number"].is_string(), "{row:?}");
        assert_eq!(row["is_blocked"].as_bool(), Some(false), "{row:?}");
        assert!(
            row["blocking_reasons"].as_array().expect("reasons").is_empty(),
            "{row:?}"
        );
    }
}
