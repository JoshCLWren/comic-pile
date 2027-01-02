//! The reading graph stays within one action's database bytes (#8384).

use super::super::{reading_graph, ReadingGraphStatus};
use super::AuditPage;
use crate::{
    auth::AuthenticatedUser,
    db,
    test_support::{
        db_transfer::{assert_wire_budget, measure_wire},
        reset_for_test, test_counting_state,
    },
};
use axum::{
    extract::{Query, State},
    Json,
};
use std::{collections::BTreeSet, sync::Arc};

/// 1,000 series of ten issues. Half are linked by 40 strict lists, 120 carry
/// inert evidence and 20 an unknown-history prerequisite.
const LARGE_LIBRARY: &str = r#"
INSERT INTO users (id, username, created_at) VALUES (1, 'large', NOW()), (2, 'other', NOW());
INSERT INTO threads (id, user_id, title, issues_remaining, queue_position, status, created_at)
SELECT 10000 + n, 1, 'Series ' || n, 5, n, 'active', NOW() FROM generate_series(1, 1000) n;
INSERT INTO threads (id, user_id, title, issues_remaining, queue_position, status, created_at)
VALUES (20000, 2, 'Not yours', 1, 1, 'active', NOW());
INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
SELECT 100000 + n * 10 + p, 10000 + n, p::text,
       CASE WHEN p < 5 THEN 'read' ELSE 'unread' END, NOW(), p
FROM generate_series(1, 1000) n, generate_series(0, 9) p;
INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
VALUES (900000, 20000, '1', 'unread', NOW(), 1);
INSERT INTO custom_cbl_lists (id, user_id, name, created_at, updated_at, mode)
SELECT n, 1, 'List ' || n, NOW(), NOW(), 'strict' FROM generate_series(1, 40) n;
INSERT INTO custom_cbl_entries (list_id, issue_id, position, created_at, gate, skipped)
SELECT 1 + e / 60, 100010 + (e * 7 % 500) * 10 + e / 500, e % 60 + 1, NOW(), 'none', false
FROM generate_series(0, 2399) e;
INSERT INTO dependencies (created_at, source_issue_id, target_issue_id, origin,
                          classification, provenance)
SELECT NOW(), 100000 + (n + 1) * 10 + 9, 100000 + n * 10 + 5, 'converted', 'B', 'imported'
FROM generate_series(601, 720) n;
INSERT INTO dependencies (created_at, source_issue_id, target_issue_id, origin)
SELECT NOW(), 100000 + n * 10 + 4, 100000 + (n + 100) * 10 + 5, NULL
FROM generate_series(801, 820) n;
"#;

/// Series 950 and 960 each wait on the other.
const CYCLE: &str = r#"
INSERT INTO dependencies (created_at, source_issue_id, target_issue_id, origin)
VALUES (NOW(), 109509, 109606, 'reader'), (NOW(), 109609, 109506, 'reader');
"#;

/// Another reader's library grows by 3,000 unread issues with inert rows.
const UNRELATED_GROWTH: &str = r#"
INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
SELECT 900000 + n, 20000, (n + 1)::text, 'unread', NOW(), n + 1
FROM generate_series(1, 3000) n;
INSERT INTO dependencies (created_at, source_issue_id, target_issue_id, origin,
                          classification, provenance)
SELECT NOW(), 900000 + n, 900000 + n + 1, 'converted', 'B', 'imported' FROM generate_series(1, 2999) n;
"#;

#[tokio::test]
async fn a_large_library_reads_its_graph_within_the_action_budget() {
    let state = test_counting_state(2).await.expect("test database");
    let _guard = reset_for_test(&state).await;
    seed(&state, LARGE_LIBRARY).await;

    let (graph, bytes) = read_graph(&state).await;
    assert_wire_budget("reading graph, 1,000 series", bytes);
    assert_eq!(graph["status"], ReadingGraphStatus::Ok.as_str());
    let audit = &graph["frontier_audit"];
    assert_eq!(audit["inert_evidence_rows"], 120);
    assert!(!audit["unknown_provenance_prerequisites"]
        .as_array()
        .expect("unknown rows")
        .is_empty());
    let findings = audit["findings"].as_array().expect("findings");
    assert_eq!(findings.len(), 40);
    assert!(findings.iter().all(|finding| {
        finding["legacy_evidence"][0]["source_series_title"]
            .as_str()
            .is_some_and(|title| title.starts_with("Series "))
    }));
    assert!(!graph.to_string().contains("Not yours"));

    seed(&state, UNRELATED_GROWTH).await;
    let (after, grown) = read_graph(&state).await;
    assert_wire_budget("reading graph after unrelated growth", grown);
    assert_eq!(after, graph);
    assert!(
        grown.abs_diff(bytes) <= bytes / 100,
        "unrelated rows changed the read from {bytes} to {grown} bytes"
    );

    seed(&state, CYCLE).await;
    let (broken, cycle_bytes) = read_graph(&state).await;
    assert_wire_budget("reading graph with a cycle, 1,000 series", cycle_bytes);
    assert_eq!(broken["status"], ReadingGraphStatus::Cycle.as_str());
    assert_eq!(
        broken["cycles"][0]["edges"][0]["source"]["series_title"],
        "Series 950"
    );
    println!("reading graph: {bytes} bytes, {grown} after growth, {cycle_bytes} with a cycle");
}

/// Sixty frontiers, each with sixty more inert rows: more rows than one page,
/// one finding or the 1,600-row audit budget holds.
const DENSE_EVIDENCE: &str = r#"
INSERT INTO dependencies (created_at, source_issue_id, target_issue_id, origin,
                          classification, provenance)
SELECT NOW(), 100000 + s * 10 + p, 100000 + t * 10 + 5, 'converted', 'B', 'imported'
FROM generate_series(101, 160) t, generate_series(1, 12) s, generate_series(5, 9) p;
"#;

#[tokio::test]
async fn dense_evidence_pages_within_the_budget_and_reaches_every_row() {
    let state = test_counting_state(2).await.expect("test database");
    let _guard = reset_for_test(&state).await;
    seed(&state, LARGE_LIBRARY).await;
    seed(&state, DENSE_EVIDENCE).await;

    let mut seen = BTreeSet::new();
    let mut frontiers = BTreeSet::new();
    let mut cursor = None;
    let mut pages = 0;
    loop {
        let (graph, bytes) = read_graph_page(&state, cursor).await;
        println!("dense page {pages}: {bytes} bytes");
        assert_wire_budget("reading graph, dense evidence page", bytes);
        let audit = &graph["frontier_audit"];
        assert_eq!(audit["unprotected_frontiers"], 180);
        let findings = audit["findings"].as_array().expect("findings");
        assert!(!findings.is_empty());
        assert_eq!(
            audit["findings_omitted"],
            180 - u64::try_from(findings.len()).expect("count")
        );
        for finding in findings {
            frontiers.insert(finding["frontier_issue_id"].as_i64().expect("frontier"));
            for edge in finding["legacy_evidence"].as_array().expect("evidence") {
                assert!(
                    seen.insert(edge["dependency_id"].as_i64().expect("row")),
                    "a row repeated across pages"
                );
                assert!(edge["source_series_title"].is_string());
            }
        }
        pages += 1;
        assert!(pages < 100, "the cursor does not advance");
        match graph["next_audit_cursor"].as_u64() {
            Some(next) => cursor = Some(u32::try_from(next).expect("cursor")),
            None => break,
        }
    }
    assert_eq!(frontiers.len(), 180);
    assert_eq!(seen.len(), 120 + 3_600);
}

async fn seed(state: &Arc<crate::AppState>, sql: &str) {
    db::checkout(state)
        .await
        .expect("connection")
        .batch_execute(sql)
        .await
        .expect("seed library");
}

async fn read_graph(state: &Arc<crate::AppState>) -> (serde_json::Value, u64) {
    read_graph_page(state, None).await
}

/// One warm request through the handler, as JSON, with its wire bytes.
async fn read_graph_page(
    state: &Arc<crate::AppState>,
    audit_cursor: Option<u32>,
) -> (serde_json::Value, u64) {
    let request = || {
        reading_graph(
            State(Arc::clone(state)),
            AuthenticatedUser::for_test(1),
            Query(AuditPage { audit_cursor }),
        )
    };
    drop(request().await.expect("warm read"));
    let (response, bytes) = measure_wire(request()).await;
    let Json(response) = response.expect("reading graph");
    (serde_json::to_value(response).expect("encode"), bytes)
}
