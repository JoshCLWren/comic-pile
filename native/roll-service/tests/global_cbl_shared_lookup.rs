#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #6943: exact-ID shared-definition lookup by participation (Reading List) ID.

#[allow(dead_code)]
mod global_cbl_common;

use axum::{body::Body, http::Request, http::StatusCode};
use comicpile_roll_service::{config::Config, test_support, AppState};
use global_cbl_common::*;
use serde_json::Value;
use std::sync::Arc;

async fn setup() -> (Arc<AppState>, tokio::sync::MutexGuard<'static, ()>) {
    let url = test_support::database_url().await;
    let state = Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some(test_support::TEST_JWT_SECRET.into()),
            "RUST_ROLL_POOL_SIZE" => Some("4".into()),
            // Fixture-only budget (cf. #7068): register runs a debug-build
            // bcrypt hash inside the request budget, which can exceed the
            // production timeouts under CI parallel load.
            "RUST_ROLL_POOL_TIMEOUT_MS" => Some("10000".into()),
            "RUST_ROLL_REQUEST_TIMEOUT_MS" => Some("30000".into()),
            _ => None,
        })
        .unwrap(),
    ));
    let guard = test_support::reset_for_test(&state).await;
    (state, guard)
}

/// #6943: resolve a participation's shared definition by exact list ID,
/// without scanning catalog pages. The linked definition sorts beyond the
/// first 150 catalog rows (160 `A filler` definitions precede it by name),
/// another reader's participation is a 404, and an owned unlinked legacy
/// list answers an explicit null instead of a fabricated identity.
#[tokio::test]
async fn shared_definition_lookup_by_participation_id_beyond_catalog_pages() {
    let (state, _guard) = setup().await;
    let authority = register(&state, "global-lookup-authority").await;
    let reader_b = register(&state, "global-lookup-reader").await;
    let reader_c = register(&state, "global-lookup-other").await;
    seed_world(&state, authority.id, reader_b.id, reader_c.id).await;

    // Push 160 definitions ahead of "Shared Source Event" in catalog order
    // (lower(name), id): beyond the old three-page/150-row scan window.
    let conn = state.pool.get().await.unwrap();
    conn.execute(
        "INSERT INTO global_cbl_definitions \
            (definition_key, name, description, mode, authority_user_id, created_at, updated_at) \
         SELECT 'filler-' || g, 'A filler ' || lpad(g::text, 3, '0'), NULL, 'loose', $1, NOW(), NOW() \
         FROM generate_series(1, 160) g",
        &[&authority.id],
    )
    .await
    .unwrap();

    // Reader B adopts: their participation list id must resolve exactly.
    let (status, adopted) = authed(
        &state,
        "POST",
        &format!("/api/v2/globalCblDefinitions/{SOURCE_DEF}/adoptions"),
        &reader_b,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{adopted}");
    let b_list_id = adopted["custom_cbl_list_id"].as_i64().unwrap() as i32;
    let b_adoption_id = adopted["adoption_id"].as_i64().unwrap() as i32;

    // The authority's seeded participation resolves past the 150-row window.
    let (status, body) = authed(
        &state,
        "GET",
        "/api/v2/reading-lists/9501/sharedDefinition",
        &authority,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["definition"]["id"], SOURCE_DEF);
    assert_eq!(body["definition"]["my_custom_cbl_list_id"], 9501);
    assert!(body["definition"]["my_adoption_id"].as_i64().is_some());

    // B resolves their own participation to the same definition.
    let (status, body) = authed(
        &state,
        "GET",
        &format!("/api/v2/reading-lists/{b_list_id}/sharedDefinition"),
        &reader_b,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["definition"]["id"], SOURCE_DEF);
    assert_eq!(body["definition"]["my_adoption_id"], b_adoption_id);
    assert_eq!(body["definition"]["my_custom_cbl_list_id"], b_list_id);

    // Another reader's participation is indistinguishable from missing: 404.
    for (reader, list_id) in [(&reader_c, b_list_id), (&reader_b, 9501)] {
        let (status, body) = authed(
            &state,
            "GET",
            &format!("/api/v2/reading-lists/{list_id}/sharedDefinition"),
            reader,
            None,
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{body} list {list_id}");
    }
    let (status, _) = authed(
        &state,
        "GET",
        "/api/v2/reading-lists/999999/sharedDefinition",
        &reader_b,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Unauthenticated lookup is rejected.
    let (status, ..) = send(
        &state,
        Request::builder()
            .method("GET")
            .uri("/api/v2/reading-lists/9501/sharedDefinition")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // An owned legacy list with no adoption row: explicit absence, no
    // fabricated definition identity.
    conn.execute(
        "INSERT INTO custom_cbl_lists (id, user_id, name, description, mode, created_at, updated_at) \
         VALUES (9801, $1, 'Legacy unlinked', NULL, 'loose', NOW(), NOW())",
        &[&reader_b.id],
    )
    .await
    .unwrap();
    let (status, body) = authed(
        &state,
        "GET",
        "/api/v2/reading-lists/9801/sharedDefinition",
        &reader_b,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["definition"], Value::Null, "{body}");

    // Normal owned list loads stay bounded and intact alongside the lookup.
    let (status, body) = authed(
        &state,
        "GET",
        &format!("/api/v2/reading-lists/{b_list_id}"),
        &reader_b,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["name"], "Shared Source Event");
    assert_eq!(entry_issue_ids(&body), vec![7201, 7202, 7203]);
}
