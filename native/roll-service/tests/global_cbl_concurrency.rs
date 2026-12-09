#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #6290: concurrent sibling writers on the shared global CBL definition layer.
//!
//! DB-backed HTTP tests proving two simultaneous Reading List updates fenced on
//! the same revision cannot both commit, and a concurrent edit/delete leaves no
//! partial propagation.

#[allow(dead_code)]
mod global_cbl_edit_common;

use axum::http::StatusCode;
use global_cbl_edit_common::*;
use serde_json::json;

#[tokio::test]
async fn concurrent_update_same_definition_one_wins_one_conflicts() {
    let (state, authority, _guard) = setup().await;
    let issue_ids = seed_issues(&state, authority.id).await;

    // Create initial list
    let (status, body) = authed(
        &state,
        "POST",
        "/api/v2/reading-lists",
        &authority,
        Some(json!({
            "name": "Concurrent Edit List",
            "issue_ids": issue_ids,
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let list_id = body["id"].as_i64().unwrap() as i32;
    let list_updated_at = body["updated_at"].as_str().unwrap().to_owned();

    // Fetch the definition revision
    let conn = state.pool.get().await.unwrap();
    let definition_id: i32 = conn
        .query_one(
            "SELECT definition_id FROM global_cbl_definition_adoptions WHERE custom_cbl_list_id = $1 AND user_id = $2",
            &[&list_id, &authority.id],
        )
        .await
        .unwrap()
        .get(0);
    let revision: String = conn
        .query_one(
            "SELECT updated_at::text FROM global_cbl_definitions WHERE id = $1",
            &[&definition_id],
        )
        .await
        .unwrap()
        .get(0);
    drop(conn);

    // Two concurrent updates with the same expected list updated_at
    // The first to commit will update the list's updated_at during propagation,
    // causing the second to fail with a stale write error (list-level) or
    // definition revision conflict (definition-level). Both are valid conflicts.
    let state1 = state.clone();
    let state2 = state.clone();
    let auth1 = authority.clone();
    let auth2 = authority.clone();
    let lid1 = list_id;
    let lid2 = list_id;
    let issue_ids_1 = issue_ids.clone();
    let issue_ids_2 = issue_ids.clone();
    let expected_updated_at_1 = list_updated_at.clone();
    let expected_updated_at_2 = list_updated_at.clone();

    let task1 = tokio::spawn(async move {
        authed(
            &state1,
            "PUT",
            &format!("/api/v2/reading-lists/{lid1}"),
            &auth1,
            Some(json!({
                "expected_updated_at": expected_updated_at_1,
                "name": "Updated by Task 1",
                "issue_ids": vec![issue_ids_1[0]],
            })),
        )
        .await
    });

    let task2 = tokio::spawn(async move {
        authed(
            &state2,
            "PUT",
            &format!("/api/v2/reading-lists/{lid2}"),
            &auth2,
            Some(json!({
                "expected_updated_at": expected_updated_at_2,
                "name": "Updated by Task 2",
                "issue_ids": vec![issue_ids_2[1]],
            })),
        )
        .await
    });

    let (res1, res2) = tokio::join!(task1, task2);
    let (status1, body1) = res1.unwrap();
    let (status2, body2) = res2.unwrap();

    // Exactly one should succeed (200), the other should get a conflict error (409)
    // The conflict can be either "reading_list_stale_write" (list-level) or
    // "global_cbl_definition_revision_conflict" (definition-level).
    let success_count = [status1, status2]
        .iter()
        .filter(|s| **s == StatusCode::OK)
        .count();
    let conflict_count = [status1, status2]
        .iter()
        .filter(|s| **s == StatusCode::CONFLICT)
        .count();
    assert_eq!(
        success_count, 1,
        "exactly one update succeeds, got: {body1} / {body2}"
    );
    assert_eq!(
        conflict_count, 1,
        "exactly one update gets a conflict error"
    );

    // Verify the definition was only updated once (by the winner)
    let conn = state.pool.get().await.unwrap();
    let final_revision: String = conn
        .query_one(
            "SELECT updated_at::text FROM global_cbl_definitions WHERE id = $1",
            &[&definition_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_ne!(
        final_revision, revision,
        "definition revision must have advanced"
    );

    // Verify no partial propagation: the winner's entries should be the only ones
    let entry_count: i64 = conn
        .query_one(
            "SELECT count(*) FROM global_cbl_definition_entries WHERE definition_id = $1",
            &[&definition_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        entry_count, 1,
        "definition has exactly one entry from the winner"
    );
    drop(conn);
}

#[tokio::test]
async fn concurrent_manual_create_same_user_idempotent() {
    let (state, authority, _guard) = setup().await;
    let issue_ids = seed_issues(&state, authority.id).await;

    // Two concurrent manual creates by the same user with the same issues
    // Should both succeed (idempotent at the list level, but create separate lists)
    // Each creates its own definition since manual creates don't share definitions
    let state1 = state.clone();
    let state2 = state.clone();
    let auth1 = authority.clone();
    let auth2 = authority.clone();
    let issue_ids_1 = issue_ids.clone();
    let issue_ids_2 = issue_ids.clone();

    let task1 = tokio::spawn(async move {
        authed(
            &state1,
            "POST",
            "/api/v2/reading-lists",
            &auth1,
            Some(json!({
                "name": "Concurrent Create 1",
                "issue_ids": issue_ids_1,
            })),
        )
        .await
    });

    let task2 = tokio::spawn(async move {
        authed(
            &state2,
            "POST",
            "/api/v2/reading-lists",
            &auth2,
            Some(json!({
                "name": "Concurrent Create 2",
                "issue_ids": issue_ids_2,
            })),
        )
        .await
    });

    let (res1, res2) = tokio::join!(task1, task2);
    let (status1, body1) = res1.unwrap();
    let (status2, body2) = res2.unwrap();

    // Both should succeed (201) - manual creates are independent
    assert_eq!(status1, StatusCode::CREATED, "create 1: {body1}");
    assert_eq!(status2, StatusCode::CREATED, "create 2: {body2}");

    let list1_id = body1["id"].as_i64().unwrap() as i32;
    let list2_id = body2["id"].as_i64().unwrap() as i32;
    assert_ne!(list1_id, list2_id, "two separate lists created");

    // Each should have its own definition (manual creates don't share)
    let conn = state.pool.get().await.unwrap();
    let def_count: i64 = conn
        .query_one(
            "SELECT count(*) FROM global_cbl_definitions WHERE authority_user_id = $1",
            &[&authority.id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(def_count, 2, "each manual create gets its own definition");

    let adoption_count: i64 = conn
        .query_one(
            "SELECT count(*) FROM global_cbl_definition_adoptions WHERE user_id = $1",
            &[&authority.id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(adoption_count, 2, "two adoptions for the two lists");
    drop(conn);
}

#[tokio::test]
async fn concurrent_delete_and_edit_no_partial_propagation() {
    let (state, authority, _guard) = setup().await;
    let issue_ids = seed_issues(&state, authority.id).await;

    // Create initial list
    let (status, body) = authed(
        &state,
        "POST",
        "/api/v2/reading-lists",
        &authority,
        Some(json!({
            "name": "Delete vs Edit List",
            "issue_ids": issue_ids,
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let list_id = body["id"].as_i64().unwrap() as i32;
    let updated_at = body["updated_at"].as_str().unwrap().to_owned();

    // Fetch the definition revision
    let conn = state.pool.get().await.unwrap();
    let definition_id: i32 = conn
        .query_one(
            "SELECT definition_id FROM global_cbl_definition_adoptions WHERE custom_cbl_list_id = $1 AND user_id = $2",
            &[&list_id, &authority.id],
        )
        .await
        .unwrap()
        .get(0);
    let revision: String = conn
        .query_one(
            "SELECT updated_at::text FROM global_cbl_definitions WHERE id = $1",
            &[&definition_id],
        )
        .await
        .unwrap()
        .get(0);
    drop(conn);

    // Concurrent: one task deletes the list, another tries to edit it
    let state1 = state.clone();
    let state2 = state.clone();
    let auth1 = authority.clone();
    let auth2 = authority.clone();
    let lid1 = list_id;
    let lid2 = list_id;
    let _rev1 = revision.clone();
    let rev2 = updated_at.clone(); // delete uses list's updated_at, edit uses definition revision
    let issue_ids_edit = issue_ids.clone();

    let task_delete = tokio::spawn(async move {
        authed(
            &state1,
            "DELETE",
            &format!("/api/v2/reading-lists/{lid1}"),
            &auth1,
            None,
        )
        .await
    });

    let task_edit = tokio::spawn(async move {
        authed(
            &state2,
            "PUT",
            &format!("/api/v2/reading-lists/{lid2}"),
            &auth2,
            Some(json!({
                "expected_updated_at": rev2, // Note: this is the list's updated_at, not definition revision
                "name": "Edited during delete",
                "issue_ids": vec![issue_ids_edit[0]],
            })),
        )
        .await
    });

    let (res_delete, res_edit) = tokio::join!(task_delete, task_edit);
    let (status_delete, _body_delete) = res_delete.unwrap();
    let (status_edit, _body_edit) = res_edit.unwrap();

    // One should succeed, the other should get 404 (list not found)
    // The exact outcome depends on timing, but neither should leave partial state
    let success_count = [status_delete, status_edit]
        .iter()
        .filter(|s| **s == StatusCode::OK || **s == StatusCode::NO_CONTENT)
        .count();
    let not_found_count = [status_delete, status_edit]
        .iter()
        .filter(|s| **s == StatusCode::NOT_FOUND)
        .count();
    assert!(success_count >= 1, "at least one operation succeeds");
    assert!(not_found_count >= 1, "at least one operation gets 404");

    // Verify definition state is consistent: either deleted (if no other adoptions) or intact
    let conn = state.pool.get().await.unwrap();
    let def_exists: bool = conn
        .query_one(
            "SELECT EXISTS(SELECT 1 FROM global_cbl_definitions WHERE id = $1)",
            &[&definition_id],
        )
        .await
        .unwrap()
        .get(0);
    let adoption_exists: bool = conn
        .query_one(
            "SELECT EXISTS(SELECT 1 FROM global_cbl_definition_adoptions WHERE definition_id = $1 AND custom_cbl_list_id = $2)",
            &[&definition_id, &list_id],
        )
        .await
        .unwrap()
        .get(0);
    // If adoption exists, definition should exist. If adoption gone, definition may be gone (if authority).
    if adoption_exists {
        assert!(def_exists, "definition must exist if adoption exists");
    }
    drop(conn);
}
