//! `GET /api/v2/reading-graph` answers from bounded reads (#8384) exactly as it
//! did from the full snapshot and the full inert-evidence read.

use super::*;
use crate::{
    option_inputs::{LegacyDependencyEvidence, LegacyDependencyRow},
    reading_graph::{invalid_response, project, reading_graph, ReadingGraphResponse},
};
use axum::extract::{Query, State};
use std::sync::Arc;

/// Inert rows on top of the random ones: every kind the audit reads, plus a
/// source that belongs to another reader.
const EXTRA_EVIDENCE: &str = r#"
INSERT INTO dependencies (created_at, source_issue_id, target_issue_id, origin, note,
                          classification, provenance)
SELECT NOW(), s.id, t.id,
       CASE WHEN (s.id + t.id) % 3 = 0 THEN 'converted' END,
       CASE (s.id + t.id) % 3 WHEN 1 THEN 'cbl-order:' || s.id
                              WHEN 2 THEN 'canonical:rule:' || s.id END,
       CASE WHEN (s.id + t.id) % 3 = 0 OR s.id % 2 = 0 THEN 'B' END,
       CASE WHEN (s.id + t.id) % 3 = 0 OR t.id % 2 = 0 THEN 'imported' END
FROM issues s
JOIN threads st ON st.id = s.thread_id
JOIN issues t ON t.id <> s.id
JOIN threads tt ON tt.id = t.thread_id
WHERE (tt.user_id = st.user_id AND (s.id * 7 + t.id) % 13 = 0)
   OR (tt.user_id = st.user_id + 1 AND s.id % 1000 = 0 AND t.id % 1000 < 3)
ON CONFLICT DO NOTHING;
"#;

/// 1,000 series plus 50 strict lists that all order the same two issues from
/// different series. List names sort opposite to their ids, so any edge order
/// that embedded display names would select a different first-40 edge set and
/// cycle path after names are fetched.
const NAME_DEPENDENT_CYCLE: &str = r#"
INSERT INTO users (id, username, created_at) VALUES (1, 'large-cycle', NOW()), (2, 'other', NOW());
INSERT INTO threads (id, user_id, title, issues_remaining, queue_position, status, created_at)
SELECT 10000 + n, 1, 'Series ' || n, 1, n, 'active', NOW() FROM generate_series(1, 1000) n;
INSERT INTO threads (id, user_id, title, issues_remaining, queue_position, status, created_at)
VALUES (20000, 2, 'Not yours', 1, 1, 'active', NOW());
INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
SELECT 100000 + n, 10000 + n, '1', 'unread', NOW(), 1
FROM generate_series(1, 1000) n;
INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
VALUES (900000, 20000, '1', 'unread', NOW(), 1);
INSERT INTO custom_cbl_lists (id, user_id, name, created_at, updated_at, mode)
SELECT 100 + n, 1, 'Priority ' || lpad((51 - n)::text, 3, '0'), NOW(), NOW(), 'strict'
FROM generate_series(1, 50) n;
INSERT INTO custom_cbl_entries (list_id, issue_id, position, created_at, gate, skipped)
SELECT 100 + n, 100900, 1, NOW(), 'none', false FROM generate_series(1, 50) n
UNION ALL
SELECT 100 + n, 100901, 2, NOW(), 'none', false FROM generate_series(1, 50) n;
INSERT INTO dependencies (created_at, source_issue_id, target_issue_id, origin)
VALUES (NOW(), 100901, 100900, 'reader');
"#;

/// Every inert row, read without any of the endpoint's bounds.
const EVERY_EVIDENCE_ROW: &str = r#"
WITH owned AS (
    SELECT i.id, i.status FROM issues i JOIN threads t ON t.id = i.thread_id
    WHERE t.user_id = $1 AND i.merged_into_issue_id IS NULL
)
SELECT COALESCE(jsonb_agg(to_jsonb(e) ORDER BY e.id), '[]'::jsonb)::text
FROM (
    SELECT d.id, d.source_issue_id, d.target_issue_id, d.origin, d.classification,
           d.provenance, d.note, (si.id IS NOT NULL) AS source_owned
    FROM dependencies d
    JOIN owned ti ON ti.id = d.target_issue_id AND ti.status = 'unread'
    LEFT JOIN owned si ON si.id = d.source_issue_id
    WHERE (d.origin = 'converted'
           OR (d.origin IS NULL AND (d.note LIKE 'cbl-order:%'
                                     OR d.note LIKE 'canonical:rule:%')))
      AND (si.id IS NULL OR si.status <> 'read')
) e
"#;

async fn from_full_reads(state: &AppState, user_id: i32) -> Option<ReadingGraphResponse> {
    let inputs = load_option_diagnostics(state, AuthenticatedUser::for_test(user_id))
        .await
        .ok()?;
    if !inputs.unresolved.is_empty() {
        return Some(invalid_response(&inputs));
    }
    let encoded: String = db::checkout(state)
        .await
        .expect("connection")
        .query_one(EVERY_EVIDENCE_ROW, &[&user_id])
        .await
        .expect("inert rows")
        .get(0);
    let rows: Vec<LegacyDependencyRow> = serde_json::from_str(&encoded).expect("decode rows");
    let validated = validated_contained(inputs).ok()?;
    Some(project(
        validated.inputs(),
        &validated,
        Some(&LegacyDependencyEvidence::from_rows(rows)),
    ))
}

#[tokio::test]
async fn reading_graph_matches_the_full_reads() {
    let state = test_support::test_state(2).await.expect("test database");
    let _guard = test_support::reset_for_test(&state).await;
    let mut rng = StdRng::seed_from_u64(8384);
    let mut sql = shared_rows();
    for user in 1..=LIBRARIES {
        write_library(&mut sql, user, &mut rng);
    }
    sql.push_str(EXTRA_EVIDENCE);
    db::checkout(&state)
        .await
        .expect("connection")
        .batch_execute(&sql)
        .await
        .expect("seed random libraries");

    let mut seen = std::collections::BTreeMap::<&str, usize>::new();
    for user in 1..=LIBRARIES {
        let Some(expected) = from_full_reads(&state, user).await else {
            continue;
        };
        let axum::Json(actual) = reading_graph(
            State(Arc::clone(&state)),
            AuthenticatedUser::for_test(user),
            Query(Default::default()),
        )
        .await
        .expect("reading graph");
        let (actual, expected) = (
            serde_json::to_value(actual).expect("encode"),
            serde_json::to_value(expected).expect("encode"),
        );
        assert_eq!(actual, expected, "library {user}");

        *seen
            .entry(match expected["status"].as_str() {
                Some("ok") => "ok",
                Some("cycle") => "cycle",
                Some("invalid") => "invalid",
                _ => "other",
            })
            .or_default() += 1;
        let audit = &expected["frontier_audit"];
        if audit["findings"].as_array().is_some_and(|f| !f.is_empty()) {
            *seen.entry("findings").or_default() += 1;
        }
        if audit["unknown_provenance_prerequisites"]
            .as_array()
            .is_some_and(|rows| !rows.is_empty())
        {
            *seen.entry("unknown provenance").or_default() += 1;
        }
        if expected["repairs"].as_array().is_some_and(|r| !r.is_empty()) {
            *seen.entry("repairs").or_default() += 1;
        }
    }
    for shape in [
        "ok",
        "cycle",
        "invalid",
        "findings",
        "unknown provenance",
        "repairs",
    ] {
        assert!(seen.contains_key(shape), "no library covered {shape}: {seen:?}");
    }
    println!("reading graph parity: {seen:?}");
}

#[tokio::test]
async fn large_cyclic_library_names_every_reported_member() {
    let state = test_support::test_counting_state(2)
        .await
        .expect("test database");
    let _guard = test_support::reset_for_test(&state).await;
    db::checkout(&state)
        .await
        .expect("connection")
        .batch_execute(NAME_DEPENDENT_CYCLE)
        .await
        .expect("seed large cyclic library");

    let request = || {
        reading_graph(
            State(Arc::clone(&state)),
            AuthenticatedUser::for_test(1),
            Query(Default::default()),
        )
    };
    drop(request().await.expect("warm read"));
    let (response, bytes) = test_support::db_transfer::measure_wire(request()).await;
    test_support::db_transfer::assert_wire_budget(
        "reading graph, large cyclic library with name-dependent lists",
        bytes,
    );
    let axum::Json(actual) = response.expect("reading graph");
    let expected = from_full_reads(&state, 1).await.expect("full read");
    let (actual, expected) = (
        serde_json::to_value(actual).expect("encode"),
        serde_json::to_value(expected).expect("encode"),
    );
    assert_eq!(actual, expected);
    assert_eq!(actual["status"], ReadingGraphStatus::Cycle.as_str());

    let cycles = actual["cycles"].as_array().expect("cycles");
    assert!(!cycles.is_empty());
    let edges = cycles
        .iter()
        .flat_map(|cycle| cycle["edges"].as_array().expect("cycle edges"))
        .collect::<Vec<_>>();
    assert!(
        edges.iter().any(|edge| edge["list_id"].is_i64()),
        "the cycle names a list edge: {edges:?}"
    );
    for edge in &edges {
        if edge["list_id"].is_i64() {
            let list_name = edge["list_name"].as_str().expect("list edge name");
            assert!(
                list_name.starts_with("Priority "),
                "list edge has its display name: {edge:?}"
            );
            assert!(
                edge["origin"].as_str().is_some_and(|origin| origin.contains(list_name)),
                "origin embeds the same name: {edge:?}"
            );
        }
    }
    let affected_lists = actual["affected_lists"].as_array().expect("affected lists");
    assert_eq!(affected_lists.len(), 40);
    assert!(affected_lists.iter().all(|list| {
        list["name"]
            .as_str()
            .is_some_and(|name| name.starts_with("Priority "))
    }));
    let repairs = actual["repairs"].as_array().expect("repairs");
    assert!(!repairs.is_empty());
    for repair in repairs {
        let label = repair["label"].as_str().expect("repair label");
        assert!(!label.contains("\u{201c}\u{201d}"), "blank list name: {repair:?}");
        if repair["list_id"].is_i64() {
            assert!(
                label.contains("Priority "),
                "list repair names its list: {repair:?}"
            );
        }
    }
}
