#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #6290: Reading List create/update through the shared global CBL definition
//! layer.
//!
//! DB-backed HTTP tests proving that create and update on the v2 Reading List
//! surface write one shared definition plus the caller's participation, that
//! the authority's edit advances the definition revision, and that a reader
//! cannot overwrite another reader's definition.

#[allow(dead_code)]
mod global_cbl_edit_common;

use axum::http::StatusCode;
use global_cbl_edit_common::*;
use serde_json::json;

#[tokio::test]
async fn create_reading_list_writes_one_shared_definition_and_adoption() {
    let (state, reader, _guard) = setup().await;
    let issue_ids = seed_issues(&state, reader.id).await;

    let (status, body) = authed(
        &state,
        "POST",
        "/api/v2/reading-lists",
        &reader,
        Some(json!({
            "name": "Shared Definition List",
            "issue_ids": issue_ids,
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let list_id = body["id"].as_i64().unwrap() as i32;

    let conn = state.pool.get().await.unwrap();
    let def_count: i64 = conn
        .query_one(
            "SELECT count(*) FROM global_cbl_definitions WHERE authority_user_id = $1",
            &[&reader.id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(def_count, 1, "one shared definition per manual create");

    let adoption_count: i64 = conn
        .query_one(
            "SELECT count(*) FROM global_cbl_definition_adoptions WHERE user_id = $1 AND custom_cbl_list_id = $2",
            &[&reader.id, &list_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(adoption_count, 1, "caller adopts the shared definition");

    let entry_count: i64 = conn
        .query_one(
            "SELECT count(*) FROM global_cbl_definition_entries WHERE definition_id = (SELECT id FROM global_cbl_definitions WHERE authority_user_id = $1)",
            &[&reader.id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        entry_count,
        issue_ids.len() as i64,
        "definition entries mirror the list"
    );
}

#[tokio::test]
async fn update_reading_list_edits_shared_definition_and_propagates() {
    let (state, reader, _guard) = setup().await;
    let issue_ids = seed_issues(&state, reader.id).await;

    let (status, body) = authed(
        &state,
        "POST",
        "/api/v2/reading-lists",
        &reader,
        Some(json!({
            "name": "Editable List",
            "issue_ids": issue_ids,
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let list_id = body["id"].as_i64().unwrap() as i32;
    let updated_at = body["updated_at"].as_str().unwrap().to_owned();
    let conn = state.pool.get().await.unwrap();
    let definition_id: i32 = conn
        .query_one(
            "SELECT definition_id FROM global_cbl_definition_adoptions WHERE custom_cbl_list_id = $1 AND user_id = $2",
            &[&list_id, &reader.id],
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

    let (status, body) = authed(
        &state,
        "PUT",
        &format!("/api/v2/reading-lists/{list_id}"),
        &reader,
        Some(json!({
            "expected_updated_at": updated_at,
            "name": "Renamed List",
            "issue_ids": vec![issue_ids[0]],
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["name"], "Renamed List", "{body}");

    let conn = state.pool.get().await.unwrap();
    let new_revision: String = conn
        .query_one(
            "SELECT updated_at::text FROM global_cbl_definitions WHERE id = $1",
            &[&definition_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_ne!(
        new_revision, revision,
        "edit must advance the definition revision"
    );
    let entry_count: i64 = conn
        .query_one(
            "SELECT count(*) FROM global_cbl_definition_entries WHERE definition_id = $1",
            &[&definition_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(entry_count, 1, "definition now has one entry");
}

#[tokio::test]
async fn non_authority_cannot_overwrite_another_readers_definition() {
    let (state, authority, _guard) = setup().await;
    let issue_ids = seed_issues(&state, authority.id).await;

    let (status, body) = authed(
        &state,
        "POST",
        "/api/v2/reading-lists",
        &authority,
        Some(json!({
            "name": "Authority List",
            "issue_ids": issue_ids,
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let list_id = body["id"].as_i64().unwrap() as i32;
    let updated_at = body["updated_at"].as_str().unwrap().to_owned();

    let outsider = register(&state, "rcbl-outsider").await;

    let (status, body) = authed(
        &state,
        "PUT",
        &format!("/api/v2/reading-lists/{list_id}"),
        &outsider,
        Some(json!({
            "expected_updated_at": updated_at,
            "name": "Hijacked",
            "issue_ids": issue_ids.clone(),
        })),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");

    let (status, _) = authed(
        &state,
        "DELETE",
        &format!("/api/v2/reading-lists/{list_id}"),
        &outsider,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let conn = state.pool.get().await.unwrap();
    let def_count: i64 = conn
        .query_one(
            "SELECT count(*) FROM global_cbl_definitions WHERE authority_user_id = $1",
            &[&authority.id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        def_count, 1,
        "outsider could not remove the authority's definition"
    );
}
