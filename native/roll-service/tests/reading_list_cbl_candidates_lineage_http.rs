#![allow(clippy::unwrap_used, clippy::expect_used)]
//! DB-backed HTTP regressions for source-link lineage and canonical definition
//! sequences in Reading List CBL candidates (#6942).

mod cbl_classification_support;

use axum::http::StatusCode;
use cbl_classification_support::{candidate, get, ids, seed_owned_list, seed_source_list, setup};
use std::collections::HashMap;

#[tokio::test]
async fn linked_revision_change_is_distinguished_from_unlinked_similarity() {
    let fixture = setup().await;
    let mut identity_ids = HashMap::new();
    let mut next_identity = 4000;
    let sequence = ids("4400", 3);
    seed_owned_list(
        &fixture.state,
        fixture.user_id,
        105,
        "Linked List",
        &sequence,
        &mut identity_ids,
        &mut next_identity,
    )
    .await;
    seed_source_list(
        &fixture.state,
        505,
        "Linked Source",
        "new-revision",
        &sequence,
        &mut identity_ids,
        &mut next_identity,
    )
    .await;
    seed_source_list(
        &fixture.state,
        506,
        "Unlinked Source",
        "new-revision",
        &sequence,
        &mut identity_ids,
        &mut next_identity,
    )
    .await;
    let conn = fixture.state.pool.get().await.unwrap();
    conn.execute(
        "INSERT INTO custom_cbl_source_links \
         (user_id, cbl_source_list_id, custom_cbl_list_id, source_revision_sha, \
          source_content_hash, created_at, updated_at) \
         VALUES ($1, 505, 105, 'old-revision', 'old-hash', NOW(), NOW())",
        &[&fixture.user_id],
    )
    .await
    .unwrap();
    drop(conn);

    let (status, body) = get(
        &fixture.state,
        &fixture.token,
        "/api/v2/reading-lists/105/cblCandidates",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let linked = candidate(&body, 505);
    let unlinked = candidate(&body, 506);
    assert_eq!(linked["classification"], "exact", "{linked}");
    assert_eq!(unlinked["classification"], "exact", "{unlinked}");
    assert_eq!(
        linked["source_link_status"], "linked_revision_changed",
        "{linked}"
    );
    assert_eq!(unlinked["source_link_status"], "unlinked", "{unlinked}");
    assert_ne!(linked["source_link_status"], unlinked["source_link_status"]);
}

#[tokio::test]
async fn canonical_definition_sequence_certifies_exact_without_local_mappings() {
    let fixture = setup().await;
    let mut identity_ids = HashMap::new();
    let mut next_identity = 5000;
    let sequence = ids("4500", 2);
    let issue_ids = seed_owned_list(
        &fixture.state,
        fixture.user_id,
        106,
        "Adopted Definition",
        &sequence,
        &mut identity_ids,
        &mut next_identity,
    )
    .await;
    seed_source_list(
        &fixture.state,
        507,
        "Definition Source",
        "rev-definition",
        &sequence,
        &mut identity_ids,
        &mut next_identity,
    )
    .await;
    let first_identity = identity_ids[&sequence[0]];
    let second_identity = identity_ids[&sequence[1]];
    let conn = fixture.state.pool.get().await.unwrap();
    conn.batch_execute(&format!(
        "INSERT INTO global_cbl_definitions \
         (id, definition_key, name, mode, authority_user_id, created_at, updated_at) \
         VALUES (700, 'definition-6942', 'Canonical Definition', 'loose', {}, NOW(), NOW());\
         INSERT INTO global_cbl_definition_entries \
         (definition_id, position, issue_id, external_issue_identity_id, created_at) \
         VALUES (700, 0, NULL, {first_identity}, NOW()),\
                (700, 1, NULL, {second_identity}, NOW());\
         INSERT INTO global_cbl_definition_adoptions \
         (definition_id, user_id, custom_cbl_list_id, adopted_at) \
         VALUES (700, {}, 106, NOW());\
         DELETE FROM issue_external_identity_mappings WHERE issue_id = ANY(ARRAY[{}]::int[]);",
        fixture.user_id,
        fixture.user_id,
        issue_ids
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(",")
    ))
    .await
    .unwrap();
    drop(conn);

    let (status, body) = get(
        &fixture.state,
        &fixture.token,
        "/api/v2/reading-lists/106/cblCandidates",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    // Local participation has no confirmed mappings, but the canonical
    // definition sequence is complete and ordered.
    assert_eq!(body["input_missing_count"], 2, "{body}");
    let exact = candidate(&body, 507);
    assert_eq!(exact["classification"], "exact", "{exact}");
    assert_eq!(exact["list_occurrence_count"], 2, "{exact}");
    assert_eq!(exact["list_unresolved_occurrence_count"], 0, "{exact}");
}
