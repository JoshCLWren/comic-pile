#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #6290: live v2 Reading List path through the shared definition layer.
//!
//! Proves the existing create -> read -> update route surface keeps its wire
//! contract while writing one shared definition plus the caller's adoption.

#[allow(dead_code)]
mod global_cbl_edit_common;

use axum::http::StatusCode;
use global_cbl_edit_common::*;
use serde_json::json;

#[tokio::test]
async fn create_read_update_live_v2_path_uses_one_shared_definition() {
    let (state, reader, _guard) = setup().await;
    let issue_ids = seed_issues(&state, reader.id).await;

    let (status, created) = authed(
        &state,
        "POST",
        "/api/v2/reading-lists",
        &reader,
        Some(json!({
            "name": "Live Path List",
            "issue_ids": issue_ids,
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let list_id = created["id"].as_i64().unwrap() as i32;
    let updated_at = created["updated_at"].as_str().unwrap().to_owned();

    let (status, fetched) = authed(
        &state,
        "GET",
        &format!("/api/v2/reading-lists/{list_id}"),
        &reader,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{fetched}");
    assert_eq!(fetched["issue_count"], 3, "{fetched}");

    let (status, updated) = authed(
        &state,
        "PUT",
        &format!("/api/v2/reading-lists/{list_id}"),
        &reader,
        Some(json!({
            "name": "Live Path List Edited",
            "expected_updated_at": updated_at,
            "issue_ids": vec![issue_ids[0], issue_ids[2]],
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{updated}");
    assert_eq!(updated["name"], "Live Path List Edited");
    assert_eq!(updated["issue_count"], 2, "{updated}");

    let conn = state.pool.get().await.unwrap();
    let definition_count: i64 = conn
        .query_one(
            "SELECT count(*)::bigint FROM global_cbl_definitions WHERE authority_user_id = $1",
            &[&reader.id],
        )
        .await
        .unwrap()
        .get(0);
    let adoption_count: i64 = conn
        .query_one(
            "SELECT count(*)::bigint FROM global_cbl_definition_adoptions \
             WHERE custom_cbl_list_id = $1 AND user_id = $2",
            &[&list_id, &reader.id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(definition_count, 1, "one shared definition");
    assert_eq!(adoption_count, 1, "one caller adoption");
}

#[tokio::test]
async fn update_clears_callers_personal_skip_without_changing_the_definition() {
    let (state, reader, _guard) = setup().await;
    let issue_ids = seed_issues(&state, reader.id).await;
    let skipped_key = issue_ids[1].to_string();

    let (status, created) = authed(
        &state,
        "POST",
        "/api/v2/reading-lists",
        &reader,
        Some(json!({
            "name": "Skip Round Trip",
            "issue_ids": issue_ids,
            "entry_intents": {
                skipped_key.clone(): {"gate": "none", "skipped": true}
            },
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let list_id = created["id"].as_i64().unwrap() as i32;
    let updated_at = created["updated_at"].as_str().unwrap().to_owned();
    let skipped_entry = created["entries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["issue_id"] == issue_ids[1])
        .unwrap();
    assert_eq!(skipped_entry["skipped"], true, "{created}");

    let (status, updated) = authed(
        &state,
        "PUT",
        &format!("/api/v2/reading-lists/{list_id}"),
        &reader,
        Some(json!({
            "name": "Skip Round Trip",
            "expected_updated_at": updated_at,
            "issue_ids": issue_ids,
            "entry_intents": {
                skipped_key: {"gate": "none", "skipped": false}
            },
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{updated}");
    let cleared_entry = updated["entries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["issue_id"] == issue_ids[1])
        .unwrap();
    assert_eq!(cleared_entry["skipped"], false, "{updated}");

    let conn = state.pool.get().await.unwrap();
    let skipped: bool = conn
        .query_one(
            "SELECT skipped FROM custom_cbl_entries WHERE list_id = $1 AND issue_id = $2",
            &[&list_id, &issue_ids[1]],
        )
        .await
        .unwrap()
        .get(0);
    assert!(!skipped, "personal skip cleared");
    let definition_id: i32 = conn
        .query_one(
            "SELECT definition_id FROM global_cbl_definition_adoptions WHERE custom_cbl_list_id = $1",
            &[&list_id],
        )
        .await
        .unwrap()
        .get(0);
    let definition_skip_columns: i64 = conn
        .query_one(
            "SELECT count(*)::bigint FROM information_schema.columns \
             WHERE table_name = 'global_cbl_definition_entries' AND column_name = 'skipped'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        definition_skip_columns, 0,
        "definition entries carry no personal skip column (definition {definition_id})"
    );
}
