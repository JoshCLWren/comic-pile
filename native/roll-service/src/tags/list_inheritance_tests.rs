//! #6509: canonical Reading List tag inheritance (extracted from `tags.rs`
//! db_tests so that file stays within its ratcheted size cap).

use super::db_tests::fixture;
use super::*;
use crate::auth::AuthenticatedUser;
use axum::extract::{Path, State};

/// #6509: a tag on a canonical Reading List is inherited by its issues;
/// a foreign list is invisible (404) and legacy Plan rows never inherit.
#[tokio::test]
async fn reading_list_tag_inherits_to_member_issues_6509() {
    let (state, client, _db) = fixture().await;
    client
        .batch_execute(
            "INSERT INTO users (id, username) VALUES (2, 'reader-2'); \
             INSERT INTO issues (id, thread_id, issue_number, status, position, created_at) \
             VALUES (100, 10, '1', 'unread', 1, NOW()), (101, 10, '2', 'unread', 2, NOW()); \
             INSERT INTO custom_cbl_lists (id, user_id, name, mode, created_at, updated_at) \
             VALUES (50, 1, 'Ultimate reading order', 'loose', NOW(), NOW()), \
                    (51, 2, 'Foreign list', 'loose', NOW(), NOW()); \
             INSERT INTO custom_cbl_entries (list_id, issue_id, position, created_at) \
             VALUES (50, 100, 1, NOW()), (50, 101, 2, NOW()), (51, 100, 1, NOW()); \
             INSERT INTO continuity_plans \
               (id, user_id, name, ordering_mode, nodes_json, lanes_json, created_at, updated_at) \
             VALUES (60, 1, 'Legacy plan', 'informational', \
                     '[{\"id\":\"n1\",\"node_type\":\"issue\",\"ref_id\":100}]'::json, \
                     '[]'::json, NOW(), NOW()); \
             INSERT INTO reading_plan_issues \
               (plan_id, occurrence_id, issue_id, lane_id, display_position) \
             VALUES (60, 'occ-6509', 100, 'main', 0);",
        )
        .await
        .expect("seed lists and legacy plan");

    let Json(created) = create_tag(
        State(state.clone()),
        AuthenticatedUser::for_test(1),
        Json(CreateTagRequest {
            name: "Ultimate".into(),
            color: "red".into(),
            scope: "private".into(),
            include_near_matches: true,
        }),
    )
    .await
    .expect("create tag");
    let tag_id = created.tag.id;

    let Json(assigned) = assign_tag(
        State(state.clone()),
        AuthenticatedUser::for_test(1),
        Path(tag_id),
        Json(AssignTagRequest {
            target_type: "ReadingList".into(),
            target_id: 50,
        }),
    )
    .await
    .expect("assign to canonical list");
    assert_eq!(assigned.target_type, "ReadingList");

    let foreign = assign_tag(
        State(state.clone()),
        AuthenticatedUser::for_test(1),
        Path(tag_id),
        Json(AssignTagRequest {
            target_type: "ReadingList".into(),
            target_id: 51,
        }),
    )
    .await;
    assert_eq!(
        ApiError::status(&foreign.expect_err("foreign list must be hidden")),
        axum::http::StatusCode::NOT_FOUND
    );

    let Json(effective) = effective_for_issue(
        State(state.clone()),
        AuthenticatedUser::for_test(1),
        Path(100),
    )
    .await
    .expect("effective tags");
    assert!(
        effective.effective_tags.iter().any(|entry| {
            entry.tag.id == tag_id
                && entry.sources.iter().any(|source| {
                    source.target_type == "ReadingList"
                        && source.target_id == 50
                        && source.display_name == "Ultimate reading order"
                })
        }),
        "list tag must inherit to member issue: {effective:?}"
    );

    // Bulk unassign reports the issue as still inherited through the list.
    let Json(removed) = bulk_unassign_tag(
        State(state.clone()),
        AuthenticatedUser::for_test(1),
        Path(tag_id),
        Json(BulkAssignRequest {
            target_type: "Issue".into(),
            target_ids: vec![100],
        }),
    )
    .await
    .expect("bulk unassign issue");
    assert_eq!(removed.still_inherited_ids, vec![100]);

    // Legacy Plan membership alone never inherits the list's tag.
    client
        .execute(
            "INSERT INTO tag_assignments (tag_id, target_type, target_id, created_at) \
             VALUES ($1, 'ContinuityPlan', 60, NOW()) \
             ON CONFLICT (tag_id, target_type, target_id) DO NOTHING",
            &[&tag_id],
        )
        .await
        .expect("seed legacy assignment");
    let Json(thread_issues) = thread_issues_effective(
        State(state.clone()),
        AuthenticatedUser::for_test(1),
        Path(10),
    )
    .await
    .expect("thread issue tags");
    let second = thread_issues
        .issues
        .iter()
        .find(|entry| entry.target_id == 101)
        .expect("second issue entry");
    assert!(
        second.effective_tags.iter().any(|entry| {
            entry.tag.id == tag_id
                && entry
                    .sources
                    .iter()
                    .all(|source| source.target_type != "ContinuityPlan")
        }),
        "legacy plan source must not appear: {second:?}"
    );

    // #6509: new assignments cannot target a retired legacy Plan on either
    // the single or the bulk path, while a historical row stays removable.
    let legacy_assign = assign_tag(
        State(state.clone()),
        AuthenticatedUser::for_test(1),
        Path(tag_id),
        Json(AssignTagRequest {
            target_type: "ContinuityPlan".into(),
            target_id: 60,
        }),
    )
    .await;
    assert_eq!(
        ApiError::status(&legacy_assign.expect_err("legacy Plan assign must be refused")),
        axum::http::StatusCode::BAD_REQUEST
    );
    let legacy_bulk = bulk_assign_tag(
        State(state.clone()),
        AuthenticatedUser::for_test(1),
        Path(tag_id),
        Json(BulkAssignRequest {
            target_type: "ContinuityPlan".into(),
            target_ids: vec![60],
        }),
    )
    .await;
    assert_eq!(
        ApiError::status(&legacy_bulk.expect_err("legacy Plan bulk assign must be refused")),
        axum::http::StatusCode::BAD_REQUEST
    );
    let Json(removed_legacy) = unassign_tag(
        State(state.clone()),
        AuthenticatedUser::for_test(1),
        Path((tag_id, "ContinuityPlan".to_string(), 60)),
    )
    .await
    .expect("historical legacy assignment stays removable");
    assert_eq!(removed_legacy.target_type, "ContinuityPlan");
}
