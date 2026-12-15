#![allow(clippy::unwrap_used, clippy::expect_used, dead_code)]
//! Handler-path literal bounds for the #4276 Roll/Queue request budgets.
//!
//! The frontend network-budget spec pins the request rows the browser
//! emits against fixtures; these tests drive the mounted Rust router
//! against the canonical disposable PostgreSQL schema and pin the server
//! bounds those rows rely on: the active-queue page size (the handler's
//! `MAX_PAGE_SIZE` accepted, `MAX_PAGE_SIZE + 1` and 0 rejected before
//! pagination) and every reported
//! reading-graph collection (8 cycles, 40 edges, 16 repairs, and the
//! 40-entry affected-list / affected-thread / cyclic-issue budgets).
//! Every test hard-fails without `RUST_ROLL_TEST_DATABASE_URL` through
//! `test_support::database_url`.

mod reading_plan_test_support;

use comicpile_roll_service::{config::Config, test_support, threads::MAX_PAGE_SIZE, AppState};
use reading_plan_test_support::{register, seed_list, send};
use std::sync::Arc;

async fn setup() -> (Arc<AppState>, tokio::sync::MutexGuard<'static, ()>) {
    let url = test_support::database_url().await;
    let state = Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some(test_support::TEST_JWT_SECRET.into()),
            "RUST_ROLL_POOL_SIZE" => Some("4".into()),
            // Fixture-only budget (cf. #7068): register runs a debug-build
            // bcrypt hash inside the request budget, which can exceed the
            // production timeouts under CI parallel load.
            "RUST_ROLL_POOL_TIMEOUT_MS" => Some("10000".into()),
            "RUST_ROLL_REQUEST_TIMEOUT_MS" => Some("30000".into()),
            _ => None,
        })
        .unwrap(),
    ));
    let guard = test_support::reset_for_test(&state).await;
    (state, guard)
}

async fn seed_queue_thread(state: &Arc<AppState>, owner: i32, title: &str, position: i32) -> i32 {
    let conn = state.pool.get().await.unwrap();
    let thread_id: i32 = conn
        .query_one(
            "INSERT INTO threads (user_id, title, issues_remaining, queue_position,
                                  status, manual_creator_credits, is_test, is_blocked,
                                  queue_position_is_manual, created_at)
             VALUES ($1, $2, 0, $3, 'active', '[]'::json, false, false, false, NOW())
             RETURNING id",
            &[&owner, &title, &position],
        )
        .await
        .unwrap()
        .get(0);
    let issue_id: i32 = conn
        .query_one(
            "INSERT INTO issues (thread_id, issue_number, status, position, created_at)
             VALUES ($1, '1', 'unread', 1, NOW()) RETURNING id",
            &[&thread_id],
        )
        .await
        .unwrap()
        .get(0);
    conn.execute(
        "UPDATE threads SET next_unread_issue_id = $2, reading_progress = 'in_progress'
         WHERE id = $1",
        &[&thread_id, &issue_id],
    )
    .await
    .unwrap();
    thread_id
}

/// The Queue page-size bound is enforced by the real `GET /api/v2/threads`
/// handler at the handler's own `MAX_PAGE_SIZE` limits — imported here, not
/// duplicated as literals — not only by the `validated_page_size` helper
/// or by frontend fixtures. The behavioral assertions (at-bound accepted
/// with the seeded rows in one page, over-bound and zero rejected 422)
/// stay independent of the constant's value.
#[tokio::test]
async fn queue_page_size_bound_is_enforced_by_the_handler_at_the_literal_limits() {
    let (state, _db) = setup().await;
    let (token, csrf, owner) = register(&state, "budget-pagesize").await;
    let auth = (token.as_str(), csrf.as_str());
    seed_queue_thread(&state, owner, "Bound Row", 1).await;
    seed_queue_thread(&state, owner, "Second Bound Row", 2).await;

    let (status, at_bound) = send(
        &state,
        auth,
        "GET",
        &format!("/api/v2/threads?page_size={MAX_PAGE_SIZE}"),
        None,
    )
    .await;
    assert_eq!(status, axum::http::StatusCode::OK, "{at_bound:?}");
    assert_eq!(
        at_bound["threads"].as_array().unwrap().len(),
        2,
        "{MAX_PAGE_SIZE} rows fit in one page at the bound: {at_bound:?}"
    );

    for page_size in [MAX_PAGE_SIZE + 1, 0] {
        let (status, body) = send(
            &state,
            auth,
            "GET",
            &format!("/api/v2/threads?page_size={page_size}"),
            None,
        )
        .await;
        assert_eq!(
            status,
            axum::http::StatusCode::UNPROCESSABLE_ENTITY,
            "page_size={page_size}: {body:?}"
        );
        assert_eq!(
            body["detail"],
            format!("page_size must be between 1 and {MAX_PAGE_SIZE}").as_str()
        );
    }
}

async fn seed_small_cycle(state: &Arc<AppState>, owner: i32, i: i32) {
    // A strict list in reverse position order closed by one reader
    // prerequisite, mirroring `reading_graph::cap_tests::cyclic_inputs`.
    let (_, ids) =
        reading_plan_test_support::seed_thread(state, owner, &format!("Small {i}"), i, &["1", "2"])
            .await;
    seed_list(
        state,
        owner,
        &format!("Small List {i}"),
        "strict",
        &[ids["2"], ids["1"]],
    )
    .await;
    let conn = state.pool.get().await.unwrap();
    conn.execute(
        "INSERT INTO dependencies
           (source_issue_id, target_issue_id, origin, classification, provenance, created_at)
         VALUES ($1,$2,'reader','A','Reader-authored through Dependency Builder',NOW())",
        &[&ids["1"], &ids["2"]],
    )
    .await
    .unwrap();
}

#[tokio::test]
async fn reading_graph_handler_caps_affected_collections_at_the_literal_bounds() {
    let (state, _db) = setup().await;
    let (token, csrf, owner) = register(&state, "graph-caps-handler").await;
    let auth = (token.as_str(), csrf.as_str());
    // 41 independent cycles put one affected list, one affected thread and
    // two cyclic issue ids per cycle past the handler's literal 40-entry
    // reported-collection budget.
    for i in 1..=41i32 {
        seed_small_cycle(&state, owner, i).await;
    }

    let (status, graph) = send(&state, auth, "GET", "/api/v2/reading-graph", None).await;
    assert_eq!(status, axum::http::StatusCode::OK, "{graph:?}");
    assert_eq!(graph["status"], "cycle", "{graph:?}");
    assert_eq!(
        graph["cycles"].as_array().unwrap().len(),
        8,
        "reported cycles cap at the literal bound: {graph:?}"
    );
    let reported_edges: usize = graph["cycles"]
        .as_array()
        .unwrap()
        .iter()
        .map(|cycle| cycle["edges"].as_array().unwrap().len())
        .sum();
    assert!(
        reported_edges <= 40,
        "reported edges stay within the literal bound: {graph:?}"
    );
    assert_eq!(
        graph["repairs"].as_array().unwrap().len(),
        16,
        "repair options cap at the literal bound: {graph:?}"
    );
    assert_eq!(
        graph["affected_lists"].as_array().unwrap().len(),
        40,
        "affected lists cap at the literal bound: {graph:?}"
    );
    assert_eq!(
        graph["affected_threads"].as_array().unwrap().len(),
        40,
        "affected threads cap at the literal bound: {graph:?}"
    );
    assert_eq!(
        graph["cyclic_issue_ids"].as_array().unwrap().len(),
        40,
        "cyclic issue ids cap at the literal bound: {graph:?}"
    );
}

#[tokio::test]
async fn reading_graph_handler_caps_reported_edges_at_the_literal_bound() {
    let (state, _db) = setup().await;
    let (token, csrf, owner) = register(&state, "graph-ring-cap").await;
    let auth = (token.as_str(), csrf.as_str());
    // One 50-issue ring: the series-order chain closed by a single reader
    // prerequisite from the last issue back to the first.
    let labels: Vec<String> = (1..=50).map(|n| n.to_string()).collect();
    let label_refs: Vec<&str> = labels.iter().map(String::as_str).collect();
    let (_, ids) =
        reading_plan_test_support::seed_thread(&state, owner, "Ring Saga", 1, &label_refs).await;
    let conn = state.pool.get().await.unwrap();
    conn.execute(
        "INSERT INTO dependencies
           (source_issue_id, target_issue_id, origin, classification, provenance, created_at)
         VALUES ($1,$2,'reader','A','Reader-authored through Dependency Builder',NOW())",
        &[&ids["50"], &ids["1"]],
    )
    .await
    .unwrap();

    let (status, graph) = send(&state, auth, "GET", "/api/v2/reading-graph", None).await;
    assert_eq!(status, axum::http::StatusCode::OK, "{graph:?}");
    assert_eq!(graph["status"], "cycle", "{graph:?}");
    assert_eq!(graph["cycles"].as_array().unwrap().len(), 1, "{graph:?}");
    let reported_edges: usize = graph["cycles"]
        .as_array()
        .unwrap()
        .iter()
        .map(|cycle| cycle["edges"].as_array().unwrap().len())
        .sum();
    assert_eq!(
        reported_edges, 40,
        "reported edges cap at the literal bound: {graph:?}"
    );
    assert_eq!(
        graph["cyclic_issue_ids"].as_array().unwrap().len(),
        40,
        "cyclic issue ids cap at the literal bound: {graph:?}"
    );
}

/// Seed `count` converted legacy dependencies from issue "2" into the
/// issue-"1" frontier and return the reading-graph response.
async fn reading_graph_with_legacy_count(
    state: &Arc<AppState>,
    auth: (&str, &str),
    owner: i32,
    count: i32,
) -> serde_json::Value {
    let (_, ids) =
        reading_plan_test_support::seed_thread(state, owner, "Legacy Frontier", 1, &["1"]).await;
    // One distinct source issue per legacy row: the
    // `uq_dependency_issue_edge` constraint forbids duplicate pairs.
    let labels: Vec<String> = (0..count).map(|n| format!("s{n}")).collect();
    let label_refs: Vec<&str> = labels.iter().map(String::as_str).collect();
    let (source_thread, _) =
        reading_plan_test_support::seed_thread(state, owner, "Legacy Sources", 2, &label_refs)
            .await;
    let conn = state.pool.get().await.unwrap();
    conn.execute(
        "INSERT INTO dependencies
           (source_issue_id, target_issue_id, origin, classification, provenance, created_at)
         SELECT s.id, $1, 'converted', 'C', 'generation evidence', NOW()
         FROM issues s WHERE s.thread_id = $2",
        &[&ids["1"], &source_thread],
    )
    .await
    .unwrap();
    let (status, graph) = send(state, auth, "GET", "/api/v2/reading-graph", None).await;
    assert_eq!(status, axum::http::StatusCode::OK, "{graph:?}");
    graph
}

#[tokio::test]
async fn reading_graph_legacy_fetch_stops_at_the_literal_cap() {
    // Exactly 1600 stored legacy rows (40 findings x 40 evidence): the
    // SQL fetch returns all of them, nothing is omitted, and the one
    // finding maps at most its literal 40 evidence edges. Mutating the
    // production LIMIT constant changes the fetched count and fails here.
    let (state, _db) = setup().await;
    let (token, csrf, owner) = register(&state, "legacy-cap-at").await;
    let graph =
        reading_graph_with_legacy_count(&state, (token.as_str(), csrf.as_str()), owner, 1600).await;
    let audit = &graph["frontier_audit"];
    assert_eq!(audit["inert_evidence_rows"], 1600, "{audit:?}");
    assert_eq!(audit["inert_evidence_omitted"], 0, "{audit:?}");
    assert_eq!(audit["inert_evidence_truncated"], false, "{audit:?}");
    assert_eq!(
        audit["findings"][0]["legacy_evidence"]
            .as_array()
            .unwrap()
            .len(),
        40,
        "{audit:?}"
    );
}

#[tokio::test]
async fn reading_graph_legacy_fetch_reports_omitted_rows_over_the_cap() {
    // 1601 stored rows: the database result itself stops at the literal
    // 1600 cap (rows examined == 1600, not 1601) and the report names
    // the single omitted row instead of presenting a trimmed fetch as
    // complete.
    let (state, _db) = setup().await;
    let (token, csrf, owner) = register(&state, "legacy-cap-over").await;
    let graph =
        reading_graph_with_legacy_count(&state, (token.as_str(), csrf.as_str()), owner, 1601).await;
    let audit = &graph["frontier_audit"];
    assert_eq!(audit["inert_evidence_rows"], 1600, "{audit:?}");
    assert_eq!(audit["inert_evidence_omitted"], 1, "{audit:?}");
    assert_eq!(audit["inert_evidence_truncated"], true, "{audit:?}");
}
