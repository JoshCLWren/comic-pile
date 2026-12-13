#![allow(clippy::unwrap_used, clippy::expect_used)]
//! PostgreSQL-backed HTTP regressions for `GET /api/v2/ambientCovers`
//! (#6863): authentication, the bounded page size and parameter validation.
//! Pagination, URL dedupe, continuation and owner isolation live in
//! `ambient_covers_pagination_http.rs`. Requires `RUST_ROLL_TEST_DATABASE_URL`
//! and hard-fails without it.

#[allow(dead_code)]
mod ambient_covers_support;

use ambient_covers_support::*;
use axum::http::StatusCode;

async fn setup(prefix: &str) -> Session {
    let url = comicpile_roll_service::test_support::database_url().await;
    setup_user(prefix, &url).await
}

#[tokio::test]
async fn ambient_covers_requires_authentication() {
    let (state, _outbound, _token, _csrf, _user_id, _guard) = setup("ambient-auth").await;
    let (status, _body) = send(
        &state,
        axum::http::Request::builder()
            .method("GET")
            .uri("/api/v2/ambientCovers")
            .body(axum::body::Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn empty_collection_is_a_valid_empty_page() {
    let (state, _outbound, token, csrf, _user_id, _guard) = setup("ambient-empty").await;
    let (status, body) = send(&state, get("/api/v2/ambientCovers", &token, &csrf)).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["references"].as_array().unwrap().len(), 0);
    assert!(body["next_cursor"].is_null(), "{body:?}");
}

#[tokio::test]
async fn page_size_and_cursor_are_validated_before_sql() {
    let (state, _outbound, token, csrf, _user_id, _guard) = setup("ambient-bounds").await;
    for path in [
        "/api/v2/ambientCovers?limit=0",
        "/api/v2/ambientCovers?limit=65",
        "/api/v2/ambientCovers?limit=-1",
        "/api/v2/ambientCovers?cursor=not-base64!",
        "/api/v2/ambientCovers?seed=not-a-number",
    ] {
        let (status, body) = send(&state, get(path, &token, &csrf)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{path}: {body:?}");
    }
}
