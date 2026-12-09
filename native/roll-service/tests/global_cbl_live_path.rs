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
