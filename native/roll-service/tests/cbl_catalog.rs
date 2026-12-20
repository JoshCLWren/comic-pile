#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Native HTTP regressions for the shared CBL catalog browse/folders endpoints.
//!
//! Exercises the mounted router against canonical disposable PostgreSQL rows:
//! root/nested folder navigation, literal LIKE metacharacter searches, missing
//! folder 404s, FastAPI-compatible 422 envelopes, and extreme pagination parity
//! (including page=2^63 echo with correct totals/empty page).

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{config::Config, router, test_support, AppState};
use serde_json::{json, Value};
use std::sync::Arc;
use tower::ServiceExt;

async fn setup() -> (Arc<AppState>, String, tokio::sync::MutexGuard<'static, ()>) {
    let url = comicpile_roll_service::test_support::database_url().await;
    let state = Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => {
                Some(comicpile_roll_service::test_support::TEST_JWT_SECRET.into())
            }
            "RUST_ROLL_POOL_SIZE" => Some("2".into()),
            // Fixture-only budget (cf. #7068): register runs a debug-build
            // bcrypt hash inside the request budget, which can exceed the
            // production timeouts under CI parallel load.
            "RUST_ROLL_POOL_TIMEOUT_MS" => Some("10000".into()),
            "RUST_ROLL_REQUEST_TIMEOUT_MS" => Some("30000".into()),
            _ => None,
        })
        .unwrap(),
    ));
    let guard = comicpile_roll_service::test_support::reset_for_test(&state).await;

    let suffix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let username = format!("cbl-catalog-{suffix}");
    let (token, _csrf, _id) =
        comicpile_roll_service::test_support::seeded_user::seed_user(&state, &username).await;

    seed_catalog(&state).await;
    (state, token, guard)
}

#[path = "cbl_catalog/support.rs"]
mod support;

use support::{get, seed_catalog};

#[tokio::test]
async fn folders_root_lists_active_children_with_breadcrumbs() {
    let (state, token, _guard) = setup().await;
    let (status, body) = get(&state, &token, "/api/v1/issue-identity/cbl-sources/folders").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["folder"], "");
    assert_eq!(
        body["breadcrumbs"],
        json!([{ "name": "All CBLs", "path": "" }])
    );
    assert_eq!(body["direct_list_count"], 1);
    let folder_names: Vec<_> = body["folders"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["name"].as_str().unwrap().to_string())
        .collect();
    assert!(folder_names.contains(&"DC".to_string()), "{folder_names:?}");
    assert!(
        folder_names.contains(&"Marvel".to_string()),
        "{folder_names:?}"
    );
    assert!(
        folder_names.contains(&"Special".to_string()),
        "{folder_names:?}"
    );
    assert!(
        !folder_names.contains(&"Archived Only".to_string()),
        "inactive-only folders must not appear: {folder_names:?}"
    );
}

#[tokio::test]
async fn folders_nested_and_missing_folder_404() {
    let (state, token, _guard) = setup().await;
    let (status, body) = get(
        &state,
        &token,
        "/api/v1/issue-identity/cbl-sources/folders?folder=DC/Mister%20Miracle%20(1989)",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["folder"], "DC/Mister Miracle (1989)");
    assert_eq!(body["direct_list_count"], 1);
    assert_eq!(body["folders"][0]["name"], "unsorted");

    let (status, body) = get(
        &state,
        &token,
        "/api/v1/issue-identity/cbl-sources/folders?folder=Does/Not/Exist",
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    assert_eq!(body["detail"]["code"], "folder_not_found");
}

#[tokio::test]
async fn browse_missing_folder_404_and_literal_like_search() {
    let (state, token, _guard) = setup().await;
    let (status, body) = get(
        &state,
        &token,
        "/api/v1/issue-identity/cbl-sources/browse?folder=Does/Not/Exist",
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    assert_eq!(body["detail"]["code"], "folder_not_found");

    let (status, body) = get(
        &state,
        &token,
        "/api/v1/issue-identity/cbl-sources/browse?q=Percent%25List",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["scope"], "search");
    assert_eq!(body["total"], 1);
    assert_eq!(body["items"][0]["name"], "Percent%List");

    let (status, body) = get(
        &state,
        &token,
        "/api/v1/issue-identity/cbl-sources/browse?q=Under_score",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["total"], 1);
    assert_eq!(body["items"][0]["name"], "Under_score");
}

#[tokio::test]
async fn browse_reports_filtered_and_whole_catalog_totals() {
    let (state, token, _guard) = setup().await;

    let (status, root) = get(&state, &token, "/api/v1/issue-identity/cbl-sources/browse").await;
    assert_eq!(status, StatusCode::OK, "{root}");
    assert_eq!(root["total"], 1);
    assert_eq!(root["catalog_total"], 8);

    let (status, filtered) = get(
        &state,
        &token,
        "/api/v1/issue-identity/cbl-sources/browse?q=Mister%20Miracle&page_size=1",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{filtered}");
    assert_eq!(filtered["total"], 2);
    assert_eq!(filtered["catalog_total"], 8);
    assert_eq!(filtered["items"].as_array().unwrap().len(), 1);

    let (_, zero) = get(
        &state,
        &token,
        "/api/v1/issue-identity/cbl-sources/browse?q=Archived",
    )
    .await;
    assert_eq!(zero["total"], 0);
    assert_eq!(zero["catalog_total"], 8);
    assert_eq!(zero["items"], json!([]));

    let (_, folder) = get(
        &state,
        &token,
        "/api/v1/issue-identity/cbl-sources/browse?folder=Special",
    )
    .await;
    assert_eq!(folder["total"], 2);
    assert_eq!(folder["catalog_total"], 8);
}

#[tokio::test]
async fn browse_invalid_pagination_returns_fastapi_422_envelope() {
    let (state, token, _guard) = setup().await;

    let (status, body) = get(
        &state,
        &token,
        "/api/v1/issue-identity/cbl-sources/browse?page=abc",
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(body["detail"][0]["type"], "int_parsing");
    assert_eq!(body["detail"][0]["loc"], json!(["query", "page"]));

    let (status, body) = get(
        &state,
        &token,
        "/api/v1/issue-identity/cbl-sources/browse?page=0",
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(body["detail"][0]["type"], "greater_than_equal");

    let (status, body) = get(
        &state,
        &token,
        "/api/v1/issue-identity/cbl-sources/browse?page_size=101",
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(body["detail"][0]["type"], "less_than_equal");
    assert_eq!(body["detail"][0]["loc"], json!(["query", "page_size"]));
}

#[tokio::test]
async fn browse_extreme_page_cursor_is_bounded_without_overflow() {
    let (state, token, _guard) = setup().await;
    let extreme = "9223372036854775808"; // 2^63
    let uri =
        format!("/api/v1/issue-identity/cbl-sources/browse?q=JLI&page={extreme}&page_size=100");
    let (status, body) = get(&state, &token, &uri).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["total"], 1);
    assert_eq!(body["total_pages"], 1);
    // The cursor is echoed unchanged; it is past every row so the page is empty.
    assert_eq!(body["page"], json!(9223372036854775808u64));
    assert_eq!(body["has_next"], false);
    assert_eq!(body["has_previous"], true);
    assert_eq!(body["items"], json!([]));
}

#[tokio::test]
async fn browse_cursor_past_first_row_returns_the_remaining_matches() {
    let (state, token, _guard) = setup().await;
    // Page 2 resumes after row id 1 (the Mister Miracle row). Both Secret Wars
    // matches sort later, so neither is lost and none is repeated.
    let uri = "/api/v1/issue-identity/cbl-sources/browse?q=Secret%20Wars&page=2&page_size=50";
    let (status, body) = get(&state, &token, uri).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["scope"], "search");
    assert_eq!(body["total"], 2);
    assert_eq!(body["total_pages"], 1);
    assert_eq!(body["has_next"], false);
    assert_eq!(body["has_previous"], true);
    let names: Vec<_> = body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        vec!["Secret Wars", "Secret Wars Crossovers"],
        "{body}"
    );
}

fn folder_item_names(body: &Value) -> Vec<String> {
    body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["name"].as_str().unwrap().to_string())
        .collect()
}

#[tokio::test]
async fn browse_folder_follows_the_returned_cursor_to_the_last_page() {
    let (state, token, _guard) = setup().await;
    // Folder mode (no `q`): "Special" has 2 direct lists; page_size=1 gives 2
    // pages. Page 1 returns the first row and the cursor to page 2.
    let first_uri = "/api/v1/issue-identity/cbl-sources/browse?folder=Special&page_size=1";
    let (status, first) = get(&state, &token, first_uri).await;
    assert_eq!(status, StatusCode::OK, "{first}");
    assert_eq!(first["scope"], "folder");
    assert_eq!(first["total"], 2);
    assert_eq!(first["total_pages"], 2);
    assert_eq!(first["has_next"], true);
    assert_eq!(first["has_previous"], false);
    assert_eq!(folder_item_names(&first), vec!["Percent%List"], "{first}");

    let second_uri = format!(
        "/api/v1/issue-identity/cbl-sources/browse?folder=Special&page_size=1&page={}",
        first["page"]
    );
    let (status, second) = get(&state, &token, &second_uri).await;
    assert_eq!(status, StatusCode::OK, "{second}");
    assert_eq!(second["has_next"], false);
    assert_eq!(second["has_previous"], true);
    assert_eq!(folder_item_names(&second), vec!["Under_score"], "{second}");
}

#[tokio::test]
async fn browse_folder_in_range_page_is_not_clamped() {
    let (state, token, _guard) = setup().await;
    let uri = "/api/v1/issue-identity/cbl-sources/browse?folder=Special&page=1&page_size=1";
    let (status, body) = get(&state, &token, uri).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    // The response page is the next cursor (last served id + 1), not an ordinal.
    assert_eq!(body["page"], 10);
    assert_eq!(body["has_next"], true);
    assert_eq!(body["has_previous"], false);
    assert_eq!(folder_item_names(&body), vec!["Percent%List"], "{body}");
}

#[tokio::test]
async fn browse_root_cursor_past_the_last_row_returns_an_empty_page() {
    let (state, token, _guard) = setup().await;
    let uri = "/api/v1/issue-identity/cbl-sources/browse?page=7&page_size=50";
    let (status, body) = get(&state, &token, uri).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["total"], 1);
    assert_eq!(body["has_next"], false);
    assert_eq!(body["has_previous"], true);
    assert_eq!(body["items"], json!([]));
}

/// Add a synthetic 130-list corpus on top of the small canonical catalog so
/// paging, totals and discovery parity are measured against more than 100
/// active source lists (#4171). The insert is one set-based statement.
async fn seed_large_corpus(state: &Arc<AppState>) {
    let conn = state.pool.get().await.unwrap();
    conn.execute(
        "INSERT INTO cbl_source_lists
            (source_id, source_path, name, declared_issue_count, content_hash,
             revision_sha, active, created_at, updated_at)
         SELECT 1,
                'DC/Bulk/Bulk List ' || lpad(n::text, 3, '0') || '.cbl',
                'Bulk List ' || lpad(n::text, 3, '0'),
                1, 'bulk-hash-' || n, 'abc123', TRUE, NOW(), NOW()
         FROM generate_series(1, 130) AS n",
        &[],
    )
    .await
    .unwrap();
}

#[tokio::test]
async fn large_corpus_has_stable_totals_and_a_real_second_page() {
    let (state, token, _guard) = setup().await;
    seed_large_corpus(&state).await;

    let (status, root) = get(&state, &token, "/api/v1/issue-identity/cbl-sources/browse").await;
    assert_eq!(status, StatusCode::OK, "{root}");
    // 8 canonical active lists + 130 synthetic lists, independent of paging.
    assert_eq!(root["catalog_total"], 138);
    assert_eq!(root["total"], 1);

    let (status, first) = get(
        &state,
        &token,
        "/api/v1/issue-identity/cbl-sources/browse?folder=DC/Bulk&page_size=50",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{first}");
    assert_eq!(first["total"], 130);
    assert_eq!(first["total_pages"], 3);
    assert_eq!(first["has_next"], true);
    assert_eq!(first["has_previous"], false);
    assert_eq!(first["items"].as_array().unwrap().len(), 50);
    assert_eq!(folder_item_names(&first)[0], "Bulk List 001");

    let (status, second) = get(
        &state,
        &token,
        &format!(
            "/api/v1/issue-identity/cbl-sources/browse?folder=DC/Bulk&page_size=50&page={}",
            first["page"]
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{second}");
    assert_eq!(second["scope"], "folder");
    assert_eq!(second["folder"], "DC/Bulk");
    assert_eq!(second["total"], 130);
    assert_eq!(second["catalog_total"], 138);
    assert_eq!(second["total_pages"], 3);
    assert_eq!(second["has_next"], true);
    assert_eq!(second["has_previous"], true);
    assert_eq!(second["items"].as_array().unwrap().len(), 50);
    assert_eq!(folder_item_names(&second)[0], "Bulk List 051");

    let (_, third) = get(
        &state,
        &token,
        &format!(
            "/api/v1/issue-identity/cbl-sources/browse?folder=DC/Bulk&page_size=50&page={}",
            second["page"]
        ),
    )
    .await;
    assert_eq!(third["total"], 130);
    assert_eq!(third["catalog_total"], 138);
    assert_eq!(third["has_next"], false);
    assert_eq!(third["items"].as_array().unwrap().len(), 30);
    assert_eq!(folder_item_names(&third)[0], "Bulk List 101");

    let (status, folders) = get(
        &state,
        &token,
        "/api/v1/issue-identity/cbl-sources/folders?folder=DC",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{folders}");
    assert_eq!(folders["total_list_count"], 133);
    let bulk = folders["folders"]
        .as_array()
        .unwrap()
        .iter()
        .find(|folder| folder["name"] == "Bulk")
        .unwrap();
    assert_eq!(bulk["direct_list_count"], 130);
    assert_eq!(bulk["total_list_count"], 130);
}

#[tokio::test]
async fn browse_cursor_is_stable_when_a_row_is_inserted_between_pages() {
    let (state, token, _guard) = setup().await;
    seed_large_corpus(&state).await;

    let (status, first) = get(
        &state,
        &token,
        "/api/v1/issue-identity/cbl-sources/browse?folder=DC/Bulk&page_size=50",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{first}");
    let first_ids: Vec<i64> = first["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["id"].as_i64().unwrap())
        .collect();
    assert_eq!(first_ids.len(), 50);

    let conn = state.pool.get().await.unwrap();
    conn.execute(
        "INSERT INTO cbl_source_lists
            (source_id, source_path, name, declared_issue_count, content_hash,
             revision_sha, active, created_at, updated_at)
         VALUES
            (1, 'DC/Bulk/Bulk List 000.cbl', 'Bulk List 000', 1, 'insert-before',
             'abc123', TRUE, NOW(), NOW()),
            (1, 'DC/Bulk/Bulk List 050a.cbl', 'Bulk List 050a', 1, 'insert-after',
             'abc123', TRUE, NOW(), NOW())",
        &[],
    )
    .await
    .unwrap();

    let (status, second) = get(
        &state,
        &token,
        &format!(
            "/api/v1/issue-identity/cbl-sources/browse?folder=DC/Bulk&page_size=50&page={}",
            first["page"]
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{second}");
    let second_names = folder_item_names(&second);
    assert!(
        second_names.contains(&"Bulk List 050a".to_string()),
        "a row inserted after the cursor must appear: {second_names:?}"
    );
    assert!(
        !second_names.contains(&"Bulk List 000".to_string()),
        "a row inserted before the cursor is not revisited: {second_names:?}"
    );
    let second_ids: Vec<i64> = second["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["id"].as_i64().unwrap())
        .collect();
    for id in &second_ids {
        assert!(
            !first_ids.contains(id),
            "page two repeated row {id}: {first_ids:?} then {second_ids:?}"
        );
    }
}

#[tokio::test]
async fn large_corpus_search_is_case_insensitive_and_matches_discovery() {
    let (state, token, _guard) = setup().await;
    seed_large_corpus(&state).await;

    let (status, partial) = get(
        &state,
        &token,
        "/api/v1/issue-identity/cbl-sources/browse?q=bulk%20list%20012",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{partial}");
    assert_eq!(partial["scope"], "search");
    assert_eq!(partial["total"], 1);
    assert_eq!(partial["catalog_total"], 138);
    assert_eq!(folder_item_names(&partial), vec!["Bulk List 012"]);

    let (status, browse) = get(
        &state,
        &token,
        "/api/v1/issue-identity/cbl-sources/browse?q=BULK%20LIST&page_size=25",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{browse}");
    assert_eq!(browse["total"], 130);
    assert_eq!(browse["catalog_total"], 138);
    assert_eq!(browse["total_pages"], 6);
    assert_eq!(browse["items"].as_array().unwrap().len(), 25);

    let (status, discovered) = get(
        &state,
        &token,
        "/api/v1/issue-identity/cbl-sources?q=BULK%20LIST&limit=25",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{discovered}");
    let browse_items = browse["items"].as_array().unwrap();
    let discovered_items = discovered.as_array().unwrap();
    assert_eq!(discovered_items.len(), browse_items.len());
    for (browse_item, discovered_item) in browse_items.iter().zip(discovered_items) {
        for field in ["id", "name", "source_path", "content_hash", "revision_sha"] {
            assert_eq!(
                browse_item[field], discovered_item[field],
                "discovery/browse parity failed for {field}: {browse_item} vs {discovered_item}"
            );
        }
    }
}
