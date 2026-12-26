//! #7518: the shared catalog reads are public and identical for every reader.
use super::setup;
use axum::{
    body::{to_bytes, Body},
    http::{header, HeaderMap, Request, StatusCode},
};
use comicpile_roll_service::{
    ingress::{ingress_app, BuildInfo},
    AppState,
};
use std::sync::Arc;
use tower::ServiceExt;

const BUILD: BuildInfo = BuildInfo {
    revision: "0123456789abcdef0123456789abcdef01234567",
    compiler: "rustc (test)",
    lock_sha256: "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
    package: env!("CARGO_PKG_NAME"),
    version: env!("CARGO_PKG_VERSION"),
};
const EDGE: &str = "public, s-maxage=86400, stale-while-revalidate=604800";

async fn read(state: &Arc<AppState>, token: Option<&str>, uri: &str) -> (HeaderMap, Vec<u8>) {
    let mut request = Request::builder().method("GET").uri(uri);
    if let Some(token) = token {
        request = request.header(header::AUTHORIZATION, format!("Bearer {token}"));
    }
    // The Vercel ingress, so the public reads are proved where they are served.
    let response = ingress_app(state.clone(), BUILD)
        .oneshot(request.body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK, "{uri}");
    let headers = response.headers().clone();
    let body = to_bytes(response.into_body(), 256 * 1024).await.unwrap();
    (headers, body.to_vec())
}

#[tokio::test]
async fn public_reads_match_for_two_readers_and_no_reader() {
    let (state, first_token, _guard) = setup().await;
    let (second_token, _csrf, _id) =
        comicpile_roll_service::test_support::seeded_user::seed_user(&state, "cbl-public-7518")
            .await;
    let (_, list) = read(&state, None, "/api/v2/cblSources?filter=all").await;
    let list: serde_json::Value = serde_json::from_slice(&list).unwrap();
    let source_id = list["items"][0]["id"].as_i64().expect("one catalog source");
    for uri in [
        "/api/v2/cblSources?filter=all".to_string(),
        format!("/api/v2/cblSources/{source_id}"),
        format!(
            "/api/v2/cblOccurrences?filter=comicvine_issue_id:{}",
            super::ISSUE_ID
        ),
    ] {
        let (first_headers, first) = read(&state, Some(&first_token), &uri).await;
        let (_, second) = read(&state, Some(&second_token), &uri).await;
        let (anonymous_headers, anonymous) = read(&state, None, &uri).await;
        assert_eq!(first, second, "{uri} differs between readers");
        assert_eq!(first, anonymous, "{uri} differs without a session");
        for headers in [&first_headers, &anonymous_headers] {
            assert_eq!(headers[header::CACHE_CONTROL], EDGE, "{uri}");
            assert!(headers.contains_key(header::ETAG), "{uri}");
            assert!(!headers.contains_key(header::VARY), "{uri}");
            assert!(!headers.contains_key(header::SET_COOKIE), "{uri}");
        }
        assert_eq!(first_headers[header::ETAG], anonymous_headers[header::ETAG]);
    }
}
