//! The reading graph stays within one action's database bytes (#8384).

use super::super::{reading_graph, ReadingGraphStatus};
use crate::{
    auth::AuthenticatedUser,
    db,
    test_support::{
        db_transfer::{self, assert_wire_budget, measure_wire},
        reset_for_test, test_counting_state,
    },
};
use axum::{extract::State, Json};
use std::sync::Arc;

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

/// 1,000 series and 40 unprotected frontiers each carrying 40 inert rows:
/// the full 1,600-row manual-review report (#8384, A8).
const MAX_EVIDENCE_REPORT: &str = r#"
INSERT INTO users (id, username, created_at) VALUES (1, 'large-evidence', NOW()), (2, 'other', NOW());
INSERT INTO threads (id, user_id, title, issues_remaining, queue_position, status, created_at)
SELECT 10000 + n, 1, 'Series ' || n, 5, n, 'active', NOW() FROM generate_series(1, 1000) n;
INSERT INTO threads (id, user_id, title, issues_remaining, queue_position, status, created_at)
VALUES (20000, 2, 'Not yours', 40, 1, 'active', NOW());
INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
SELECT 100000 + n * 10 + p, 10000 + n, p::text,
       CASE WHEN p < 5 THEN 'read' ELSE 'unread' END, NOW(), p
FROM generate_series(1, 1000) n, generate_series(0, 9) p;
INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
SELECT 900000 + s, 20000, s::text, 'unread', NOW(), s FROM generate_series(1, 40) s;
INSERT INTO dependencies (created_at, source_issue_id, target_issue_id, origin,
                          classification, provenance, note)
SELECT NOW(), 900000 + s, 100000 + t * 10 + 5, NULL, 'C', 'imported',
       'canonical:rule:' || (1000 * t + s)
FROM generate_series(1, 40) t, generate_series(1, 40) s;
"#;

#[tokio::test]
async fn a_full_inert_evidence_report_reads_within_the_action_budget() {
    let state = test_counting_state(2).await.expect("test database");
    let _guard = reset_for_test(&state).await;
    seed(&state, MAX_EVIDENCE_REPORT).await;

    let (graph, bytes) = read_graph(&state).await;
    assert_wire_budget("reading graph, 1,600 inert evidence rows", bytes);
    assert_eq!(graph["status"], ReadingGraphStatus::Ok.as_str());
    let audit = &graph["frontier_audit"];
    assert_eq!(audit["inert_evidence_rows"], 1600);
    assert_eq!(audit["inert_evidence_omitted"], 0);
    let findings = audit["findings"].as_array().expect("findings");
    assert_eq!(findings.len(), 40);
    assert!(findings
        .iter()
        .all(|finding| finding["legacy_evidence"].as_array().expect("evidence").len() == 40));
    assert_eq!(
        audit["inert_evidence_counts"]["compiled_rule_adjacency"],
        1600
    );
    let first = &findings[0]["legacy_evidence"][0];
    assert_eq!(first["note"], "canonical:rule:1001");
    assert_eq!(first["evidence_class"], "compiled_rule_adjacency");
    assert_eq!(first["source_owned"], false);
    println!("full inert evidence report: {bytes} bytes");
}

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

async fn seed(state: &Arc<crate::AppState>, sql: &str) {
    db::checkout(state)
        .await
        .expect("connection")
        .batch_execute(sql)
        .await
        .expect("seed library");
}

/// One cold and one warm request through the handler, as JSON, with their wire
/// bytes. Cold connection/handshake bytes are reported separately from the
/// warm action budget (#8358, R8).
async fn read_graph(state: &Arc<crate::AppState>) -> (serde_json::Value, u64) {
    let request = || reading_graph(State(Arc::clone(state)), AuthenticatedUser::for_test(1));
    let (cold, cold_bytes) = measure_wire(request()).await;
    assert!(!db_transfer::wire_is_unmeasured(cold_bytes), "cold read unmeasured");
    drop(cold.expect("cold read"));
    let (response, bytes) = measure_wire(request()).await;
    let Json(response) = response.expect("reading graph");
    eprintln!("cold={cold_bytes} warm={bytes}");
    (serde_json::to_value(response).expect("encode"), bytes)
}
