#![allow(clippy::unwrap_used, clippy::expect_used)]
//! DB-backed HTTP regressions for the caller's existing Reading List
//! relationships to one shared CBL source (#6946).

mod cbl_classification_support;
mod cbl_source_reading_list_relationships_support;

use axum::http::StatusCode;
use cbl_classification_support::{get, ids, seed_owned_list, seed_source_list, setup};
use cbl_source_reading_list_relationships_support::{
    count, issue_refs, listed_ids, other_user, refs, relationship, seed_definition, DefinitionEntry,
};
use comicpile_roll_service::test_support;
use std::collections::HashMap;

const URI_500: &str = "/api/v2/cblSources/500/readingListRelationships";

#[tokio::test]
async fn ultimate_universe_exact_participation_is_returned_without_a_link() {
    let fixture = setup().await;
    let state = &fixture.state;
    let (mut identity_ids, mut next) = (HashMap::new(), 1000);
    let sequence = ids("4100", 130);
    let unrelated = ids("4199", 5);
    for (list_id, items) in [(100, &sequence), (102, &unrelated)] {
        seed_owned_list(
            state,
            fixture.user_id,
            list_id,
            "List",
            items,
            &mut identity_ids,
            &mut next,
        )
        .await;
    }
    seed_source_list(
        state,
        500,
        "Ultimate",
        "rev-u",
        &sequence,
        &mut identity_ids,
        &mut next,
    )
    .await;
    seed_definition(
        state,
        700,
        fixture.user_id,
        (fixture.user_id, 100),
        &refs(&sequence),
        &identity_ids,
    )
    .await;
    seed_definition(
        state,
        701,
        fixture.user_id,
        (fixture.user_id, 102),
        &refs(&unrelated),
        &identity_ids,
    )
    .await;
    // Another reader's participation in the same definition is never exposed.
    let other = other_user(state).await;
    seed_owned_list(
        state,
        other,
        103,
        "Theirs",
        &sequence,
        &mut identity_ids,
        &mut next,
    )
    .await;
    seed_definition(
        state,
        700,
        fixture.user_id,
        (other, 103),
        &refs(&sequence),
        &identity_ids,
    )
    .await;
    let before = (
        count(state, "global_cbl_definition_adoptions").await,
        count(state, "custom_cbl_source_links").await,
        count(state, "custom_cbl_entries").await,
    );

    let (status, body) = get(state, &fixture.token, URI_500).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["source_occurrence_count"], 130, "{body}");
    assert_eq!(listed_ids(&body), vec![100], "{body}");
    let exact = relationship(&body, 100);
    assert_eq!(exact["definition_id"], 700);
    assert_eq!(exact["relationship"], "exact", "{exact}");
    assert_eq!(exact["ordered_common_occurrence_count"], 130);
    assert_eq!(exact["explicitly_linked"], false);
    assert_eq!(exact["source_link_status"], "unlinked");

    // Read-only: no adoption, link or membership is written.
    let after = (
        count(state, "global_cbl_definition_adoptions").await,
        count(state, "custom_cbl_source_links").await,
        count(state, "custom_cbl_entries").await,
    );
    assert_eq!(before, after);
}

#[tokio::test]
async fn absolute_universe_participation_is_a_distinct_adaptation() {
    let fixture = setup().await;
    let state = &fixture.state;
    let (mut identity_ids, mut next) = (HashMap::new(), 2000);
    let mut list = ids("4200", 76);
    list.extend(ids("4201", 29));
    let mut source = ids("4200", 76);
    source.extend(ids("4202", 24));
    seed_owned_list(
        state,
        fixture.user_id,
        101,
        "Absolute",
        &list,
        &mut identity_ids,
        &mut next,
    )
    .await;
    seed_source_list(
        state,
        500,
        "Absolute",
        "rev-a",
        &source,
        &mut identity_ids,
        &mut next,
    )
    .await;
    seed_definition(
        state,
        710,
        fixture.user_id,
        (fixture.user_id, 101),
        &refs(&list),
        &identity_ids,
    )
    .await;

    let (status, body) = get(state, &fixture.token, URI_500).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let adaptation = relationship(&body, 101);
    assert_eq!(adaptation["relationship"], "adaptation", "{adaptation}");
    assert_eq!(adaptation["occurrence_status"], "partial");
    assert_eq!(adaptation["list_occurrence_count"], 105);
    assert_eq!(adaptation["source_occurrence_count"], 100);
    assert_eq!(adaptation["ordered_common_occurrence_count"], 76);
    assert_eq!(adaptation["list_only_occurrence_count"], 29);
    assert_eq!(adaptation["source_only_occurrence_count"], 24);
}

#[tokio::test]
async fn explicit_links_are_recognized_regardless_of_later_revision() {
    let fixture = setup().await;
    let state = &fixture.state;
    let (mut identity_ids, mut next) = (HashMap::new(), 3000);
    let source = ids("4300", 4);
    let changed = ids("4301", 3);
    seed_source_list(
        state,
        500,
        "Linked",
        "rev-new",
        &source,
        &mut identity_ids,
        &mut next,
    )
    .await;
    for list_id in [104, 105] {
        seed_owned_list(
            state,
            fixture.user_id,
            list_id,
            "Linked",
            &changed,
            &mut identity_ids,
            &mut next,
        )
        .await;
    }
    seed_definition(
        state,
        720,
        fixture.user_id,
        (fixture.user_id, 104),
        &refs(&changed),
        &identity_ids,
    )
    .await;
    seed_definition(
        state,
        721,
        fixture.user_id,
        (fixture.user_id, 105),
        &refs(&changed),
        &identity_ids,
    )
    .await;
    let conn = state.pool.get().await.unwrap();
    conn.execute(
        "INSERT INTO global_cbl_definition_source_links \
         (definition_id, cbl_source_list_id, source_revision_sha, source_content_hash, created_at) \
         VALUES (720, 500, 'rev-old', 'hash-old', NOW())",
        &[],
    )
    .await
    .unwrap();
    conn.execute(
        "INSERT INTO custom_cbl_source_links \
         (user_id, cbl_source_list_id, custom_cbl_list_id, source_revision_sha, \
          source_content_hash, created_at, updated_at) \
         VALUES ($1, 500, 105, 'rev-new', 'hash-new', NOW(), NOW())",
        &[&fixture.user_id],
    )
    .await
    .unwrap();
    drop(conn);

    let (status, body) = get(state, &fixture.token, URI_500).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let changed_link = relationship(&body, 104);
    assert_eq!(changed_link["relationship"], "unrelated", "{changed_link}");
    assert_eq!(changed_link["explicitly_linked"], true);
    assert_eq!(
        changed_link["source_link_status"],
        "linked_revision_changed"
    );
    let current = relationship(&body, 105);
    assert_eq!(current["explicitly_linked"], true);
    assert_eq!(current["source_link_status"], "linked_current_revision");
}

#[tokio::test]
async fn reordered_repeated_and_unresolved_participations_are_never_exact() {
    let fixture = setup().await;
    let state = &fixture.state;
    let (mut identity_ids, mut next) = (HashMap::new(), 4000);
    let source = ids("4400", 6);
    let mut reordered = source.clone();
    reordered.swap(0, 5);
    let mut repeated = source.clone();
    repeated.push(source[2].clone());
    seed_source_list(
        state,
        500,
        "Order",
        "rev-o",
        &source,
        &mut identity_ids,
        &mut next,
    )
    .await;
    for (list_id, items) in [(106, &reordered), (107, &repeated), (108, &source)] {
        seed_owned_list(
            state,
            fixture.user_id,
            list_id,
            "Order",
            items,
            &mut identity_ids,
            &mut next,
        )
        .await;
    }
    seed_definition(
        state,
        730,
        fixture.user_id,
        (fixture.user_id, 106),
        &refs(&reordered),
        &identity_ids,
    )
    .await;
    seed_definition(
        state,
        731,
        fixture.user_id,
        (fixture.user_id, 107),
        &refs(&repeated),
        &identity_ids,
    )
    .await;
    // Same count and order, but one canonical identity is missing and the
    // reader has no confirmed mapping for it.
    let mut unresolved = refs(&source);
    unresolved[3] = DefinitionEntry::Identity(None);
    seed_definition(
        state,
        732,
        fixture.user_id,
        (fixture.user_id, 108),
        &unresolved,
        &identity_ids,
    )
    .await;

    let (status, body) = get(state, &fixture.token, URI_500).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let order = relationship(&body, 106);
    assert_eq!(order["relationship"], "adaptation", "{order}");
    assert_eq!(order["occurrence_status"], "reordered");
    let repeats = relationship(&body, 107);
    assert_eq!(repeats["relationship"], "adaptation", "{repeats}");
    assert_eq!(repeats["repeated_list_occurrence_count"], 1);
    let missing = relationship(&body, 108);
    assert_eq!(missing["relationship"], "incomplete", "{missing}");
    assert_eq!(missing["list_unresolved_occurrence_count"], 1);
}

#[tokio::test]
async fn issue_entries_are_unioned_by_confirmed_mapping_and_resolve_once() {
    let fixture = setup().await;
    let state = &fixture.state;
    let (mut identity_ids, mut next) = (HashMap::new(), 6000);
    let source = ids("4600", 3);
    seed_source_list(
        state,
        500,
        "Mapped",
        "rev-m",
        &source,
        &mut identity_ids,
        &mut next,
    )
    .await;

    // Every entry is a caller-owned issue without a canonical identity, so the
    // candidate query has to find the definition through a confirmed mapping.
    let conflicted = seed_owned_list(
        state,
        fixture.user_id,
        110,
        "Conflicted",
        &source,
        &mut identity_ids,
        &mut next,
    )
    .await;
    // A second confirmed mapping for the first issue makes it ambiguous.
    let extra_identity = next;
    next += 1;
    let conn = state.pool.get().await.unwrap();
    conn.execute(
        "INSERT INTO external_identities \
         (id, provider, entity_type, external_id, metadata_json, created_at, updated_at) \
         VALUES ($1, 'comicvine', 'issue', '4600-extra', '{}'::json, NOW(), NOW())",
        &[&extra_identity],
    )
    .await
    .unwrap();
    conn.execute(
        "INSERT INTO issue_external_identity_mappings \
         (issue_id, external_identity_id, status, evidence_source, evidence_json, \
          created_at, updated_at) \
         VALUES ($1, $2, 'confirmed', 'test', '{}'::json, NOW(), NOW())",
        &[&conflicted[0], &extra_identity],
    )
    .await
    .unwrap();
    drop(conn);
    seed_definition(
        state,
        740,
        fixture.user_id,
        (fixture.user_id, 110),
        &issue_refs(&conflicted),
        &identity_ids,
    )
    .await;

    // The same source sequence with exactly one confirmed mapping per issue.
    let resolved = seed_owned_list(
        state,
        fixture.user_id,
        111,
        "Resolved",
        &source,
        &mut identity_ids,
        &mut next,
    )
    .await;
    seed_definition(
        state,
        741,
        fixture.user_id,
        (fixture.user_id, 111),
        &issue_refs(&resolved),
        &identity_ids,
    )
    .await;

    let (status, body) = get(state, &fixture.token, URI_500).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let ambiguous = relationship(&body, 110);
    assert_eq!(ambiguous["relationship"], "incomplete", "{ambiguous}");
    assert_eq!(ambiguous["list_unresolved_occurrence_count"], 1);
    assert_eq!(ambiguous["ordered_common_occurrence_count"], 2);
    let exact = relationship(&body, 111);
    assert_eq!(exact["relationship"], "exact", "{exact}");
    assert_eq!(exact["list_unresolved_occurrence_count"], 0);
}

#[tokio::test]
async fn missing_inactive_and_unauthenticated_requests_are_rejected() {
    // These cases need the real PostgreSQL harness, not an in-memory stand-in.
    assert!(test_support::database_url().await.starts_with("postgres"));
    let fixture = setup().await;
    let state = &fixture.state;
    let (mut identity_ids, mut next) = (HashMap::new(), 5000);
    let source = ids("4500", 2);
    seed_source_list(
        state,
        500,
        "Inactive",
        "rev-i",
        &source,
        &mut identity_ids,
        &mut next,
    )
    .await;
    let conn = state.pool.get().await.unwrap();
    conn.execute(
        "UPDATE cbl_source_lists SET active = FALSE WHERE id = 500",
        &[],
    )
    .await
    .unwrap();
    drop(conn);

    let (status, _) = get(state, &fixture.token, URI_500).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = get(
        state,
        &fixture.token,
        "/api/v2/cblSources/999/readingListRelationships",
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = get(
        state,
        &fixture.token,
        "/api/v2/cblSources/abc/readingListRelationships",
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let (status, _) = get(state, "not-a-token", URI_500).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}
