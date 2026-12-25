#![allow(clippy::unwrap_used, clippy::expect_used)]
//! DB-backed HTTP regressions for exact/adaptation/incomplete classification
//! of Reading List CBL candidates (#6942).

mod cbl_classification_support;

use axum::http::StatusCode;
use cbl_classification_support::{candidate, get, ids, seed_owned_list, seed_source_list, setup};
use std::collections::HashMap;

#[tokio::test]
async fn ultimate_universe_130_identical_ordered_ids_is_exact_without_source_link() {
    let fixture = setup().await;
    let mut identity_ids = HashMap::new();
    let mut next_identity = 1000;
    let sequence = ids("4100", 130);
    seed_owned_list(
        &fixture.state,
        fixture.user_id,
        100,
        "Ultimate Universe",
        &sequence,
        &mut identity_ids,
        &mut next_identity,
    )
    .await;
    seed_source_list(
        &fixture.state,
        500,
        "Ultimate Universe Source",
        "rev-ultimate",
        &sequence,
        &mut identity_ids,
        &mut next_identity,
    )
    .await;

    let conn = fixture.state.pool.get().await.unwrap();
    let before: i64 = conn
        .query_one("SELECT count(*) FROM custom_cbl_entries", &[])
        .await
        .unwrap()
        .get(0);
    drop(conn);

    let (status, body) = get(
        &fixture.state,
        &fixture.token,
        "/api/v2/reading-lists/100/cblCandidates",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["input_entry_count"], 130);
    assert_eq!(body["input_confirmed_total"], 130);
    let exact = candidate(&body, 500);
    assert_eq!(exact["classification"], "exact", "{exact}");
    assert_eq!(exact["occurrence_status"], "exact", "{exact}");
    assert_eq!(exact["list_occurrence_count"], 130);
    assert_eq!(exact["source_occurrence_count"], 130);
    assert_eq!(exact["ordered_common_occurrence_count"], 130);
    assert_eq!(exact["list_only_occurrence_count"], 0);
    assert_eq!(exact["source_only_occurrence_count"], 0);
    assert_eq!(exact["list_unresolved_occurrence_count"], 0);
    assert_eq!(exact["source_link_status"], "unlinked", "{exact}");

    // The candidate read is read-only: no list membership is written.
    let conn = fixture.state.pool.get().await.unwrap();
    let after: i64 = conn
        .query_one("SELECT count(*) FROM custom_cbl_entries", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(before, after);
}

#[tokio::test]
async fn absolute_universe_105_vs_100_is_an_adaptation_not_exact() {
    let fixture = setup().await;
    let mut identity_ids = HashMap::new();
    let mut next_identity = 2000;
    let mut list_sequence = ids("4200", 76);
    list_sequence.extend(ids("4201", 29));
    let mut source_sequence = ids("4200", 76);
    source_sequence.extend(ids("4202", 24));
    assert_eq!(list_sequence.len(), 105);
    assert_eq!(source_sequence.len(), 100);

    seed_owned_list(
        &fixture.state,
        fixture.user_id,
        101,
        "Absolute Universe",
        &list_sequence,
        &mut identity_ids,
        &mut next_identity,
    )
    .await;
    seed_source_list(
        &fixture.state,
        501,
        "Absolute Universe Source",
        "rev-absolute",
        &source_sequence,
        &mut identity_ids,
        &mut next_identity,
    )
    .await;

    let (status, body) = get(
        &fixture.state,
        &fixture.token,
        "/api/v2/reading-lists/101/cblCandidates",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let adaptation = candidate(&body, 501);
    assert_eq!(adaptation["classification"], "adaptation", "{adaptation}");
    assert_ne!(adaptation["classification"], "exact");
    assert_eq!(adaptation["occurrence_status"], "partial", "{adaptation}");
    assert_eq!(adaptation["list_occurrence_count"], 105);
    assert_eq!(adaptation["source_occurrence_count"], 100);
    assert_eq!(adaptation["ordered_common_occurrence_count"], 76);
    assert_eq!(adaptation["list_only_occurrence_count"], 29);
    assert_eq!(adaptation["source_only_occurrence_count"], 24);
    // The shared 76 are in relative order even though the sets differ.
    assert_eq!(adaptation["order_status"], "same_order", "{adaptation}");
}

#[tokio::test]
async fn reordered_repeats_and_unresolved_identities_are_never_exact() {
    let fixture = setup().await;
    let mut identity_ids = HashMap::new();
    let mut next_identity = 3000;

    // Equal counts and the same multiset, but occurrences are reordered.
    seed_owned_list(
        &fixture.state,
        fixture.user_id,
        102,
        "Reordered",
        &["4300-1".into(), "4300-2".into(), "4300-1".into()],
        &mut identity_ids,
        &mut next_identity,
    )
    .await;
    seed_source_list(
        &fixture.state,
        502,
        "Reordered Source",
        "rev-reordered",
        &["4300-1".into(), "4300-1".into(), "4300-2".into()],
        &mut identity_ids,
        &mut next_identity,
    )
    .await;

    let (status, body) = get(
        &fixture.state,
        &fixture.token,
        "/api/v2/reading-lists/102/cblCandidates",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let reordered = candidate(&body, 502);
    assert_eq!(reordered["classification"], "adaptation", "{reordered}");
    assert_eq!(reordered["occurrence_status"], "reordered", "{reordered}");
    assert_eq!(reordered["repeated_list_occurrence_count"], 1);
    assert_eq!(reordered["repeated_source_occurrence_count"], 1);
    assert_ne!(reordered["classification"], "exact");

    // A missing local identity keeps the sequence unresolved.
    seed_owned_list(
        &fixture.state,
        fixture.user_id,
        103,
        "Missing Identity",
        &["4300-1".into()],
        &mut identity_ids,
        &mut next_identity,
    )
    .await;
    let conn = fixture.state.pool.get().await.unwrap();
    conn.batch_execute(
        "INSERT INTO issues (id, thread_id, issue_number, position, status, created_at) \
         VALUES (103999, 900103, '2', 1, 'unread', NOW());\
         INSERT INTO custom_cbl_entries \
         (list_id, issue_id, position, created_at, is_checkpoint, gate, skipped) \
         VALUES (103, 103999, 1, NOW(), false, 'none', false);",
    )
    .await
    .unwrap();
    drop(conn);
    seed_source_list(
        &fixture.state,
        503,
        "Missing Identity Source",
        "rev-missing",
        &["4300-1".into()],
        &mut identity_ids,
        &mut next_identity,
    )
    .await;

    let (status, body) = get(
        &fixture.state,
        &fixture.token,
        "/api/v2/reading-lists/103/cblCandidates",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let incomplete = candidate(&body, 503);
    assert_eq!(incomplete["classification"], "incomplete", "{incomplete}");
    assert_eq!(incomplete["list_unresolved_occurrence_count"], 1);
    assert_ne!(incomplete["classification"], "exact");

    // An unresolved source occurrence is also incomplete evidence, not a
    // shorter exact sequence.
    seed_owned_list(
        &fixture.state,
        fixture.user_id,
        107,
        "Source Gap",
        &["4300-1".into()],
        &mut identity_ids,
        &mut next_identity,
    )
    .await;
    seed_source_list(
        &fixture.state,
        508,
        "Source Gap Source",
        "rev-source-gap",
        &["4300-1".into()],
        &mut identity_ids,
        &mut next_identity,
    )
    .await;
    let conn = fixture.state.pool.get().await.unwrap();
    conn.execute(
        "INSERT INTO cbl_source_entries \
         (list_id, position, series_name, issue_number, external_issue_identity_id, created_at) \
         VALUES (508, 1, 'Series', '1', NULL, NOW())",
        &[],
    )
    .await
    .unwrap();
    drop(conn);
    let (status, body) = get(
        &fixture.state,
        &fixture.token,
        "/api/v2/reading-lists/107/cblCandidates",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let source_gap = candidate(&body, 508);
    assert_eq!(source_gap["classification"], "incomplete", "{source_gap}");
    assert_eq!(source_gap["source_unresolved_occurrence_count"], 1);
    assert_ne!(source_gap["classification"], "exact");

    // A conflicting local identity is unresolved, never silently one of them.
    seed_owned_list(
        &fixture.state,
        fixture.user_id,
        104,
        "Conflict Identity",
        &["4300-1".into(), "4300-2".into()],
        &mut identity_ids,
        &mut next_identity,
    )
    .await;
    seed_source_list(
        &fixture.state,
        504,
        "Conflict Identity Source",
        "rev-conflict",
        &["4300-1".into(), "4300-3".into()],
        &mut identity_ids,
        &mut next_identity,
    )
    .await;
    let conflict_identity = identity_ids["4300-3"];
    let conn = fixture.state.pool.get().await.unwrap();
    conn.execute(
        "INSERT INTO issue_external_identity_mappings \
         (issue_id, external_identity_id, status, evidence_source, evidence_json, created_at, updated_at) \
         VALUES (104001, $1, 'confirmed', 'test', '{}'::json, NOW(), NOW())",
        &[&conflict_identity],
    )
    .await
    .unwrap();
    drop(conn);

    let (status, body) = get(
        &fixture.state,
        &fixture.token,
        "/api/v2/reading-lists/104/cblCandidates",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let conflict = candidate(&body, 504);
    assert_eq!(conflict["classification"], "incomplete", "{conflict}");
    assert_eq!(conflict["list_conflict_occurrence_count"], 1);
    assert_ne!(conflict["classification"], "exact");
}
