//! #7518: public reads carry an edge-cacheable header and no credential Vary.
use super::*;
use axum::{response::IntoResponse, Json};

/// Every public GET route, as the path the request carries.
const PUBLIC_ROUTES: [&str; 3] = [
    "/api/v2/cblSources",
    "/api/v2/cblSources/26",
    "/api/v2/cblOccurrences",
];

fn json() -> Response {
    Json(serde_json::json!({"items": [1, 2]})).into_response()
}

#[test]
fn shared_catalog_reads_are_the_only_public_routes() {
    for path in PUBLIC_ROUTES {
        assert_eq!(policy(&Method::GET, path), Policy::Public, "{path}");
    }
    for path in [
        "/api/v2/cblSources/26/adoptionPreview",
        "/api/v2/cblSources/26/readingListRelationships",
        "/api/v2/cblSources/0",
        "/api/v2/comicvine/issues/12/identity",
        "/api/v2/issues/12/comicvine",
    ] {
        assert_ne!(policy(&Method::GET, path), Policy::Public, "{path}");
    }
    assert_eq!(
        policy(&Method::POST, "/api/v2/cblSources:compare"),
        Policy::NoStore
    );
    assert_eq!(
        policy(&Method::POST, "/api/v2/cblSources/26"),
        Policy::NoStore
    );
}

#[tokio::test]
async fn each_public_route_sends_the_edge_header_and_an_etag() {
    for path in PUBLIC_ROUTES {
        let selected = policy(&Method::GET, path);
        let response = apply_response(selected, &HeaderMap::new(), json()).await;
        assert_eq!(response.status(), StatusCode::OK, "{path}");
        assert_eq!(
            response.headers()[header::CACHE_CONTROL],
            "public, s-maxage=86400, stale-while-revalidate=604800",
            "{path}"
        );
        assert!(response.headers().contains_key(header::ETAG), "{path}");
        assert!(!response.headers().contains_key(header::VARY), "{path}");
        assert!(!response.headers().contains_key(header::SET_COOKIE), "{path}");
    }
}

#[tokio::test]
async fn a_public_etag_match_answers_not_modified() {
    let first = apply_response(Policy::Public, &HeaderMap::new(), json()).await;
    let mut conditional = HeaderMap::new();
    conditional.insert(header::IF_NONE_MATCH, first.headers()[header::ETAG].clone());
    let same = apply_response(Policy::Public, &conditional, json()).await;
    assert_eq!(same.status(), StatusCode::NOT_MODIFIED);
    assert_eq!(
        same.headers()[header::CACHE_CONTROL],
        "public, s-maxage=86400, stale-while-revalidate=604800"
    );
}

#[tokio::test]
async fn a_public_error_or_cookie_response_is_never_stored() {
    let mut cookie = json();
    cookie
        .headers_mut()
        .insert(header::SET_COOKIE, HeaderValue::from_static("a=b"));
    let stored = apply_response(Policy::Public, &HeaderMap::new(), cookie).await;
    assert_eq!(stored.headers()[header::CACHE_CONTROL], "no-store");

    let mut error = json();
    *error.status_mut() = StatusCode::SERVICE_UNAVAILABLE;
    let error = apply_response(Policy::Public, &HeaderMap::new(), error).await;
    assert_eq!(error.headers()[header::CACHE_CONTROL], "no-store");
}

#[test]
fn release_source_identity_window_is_public_short_cache() {
    assert_eq!(
        policy(&Method::GET, "/api/v2/releases/sourceIdentities"),
        Policy::PublicShort
    );
    assert_ne!(
        policy(&Method::POST, "/api/v2/releases/sourceIdentities"),
        Policy::PublicShort
    );
}

#[tokio::test]
async fn release_source_identity_window_uses_short_public_cache() {
    let selected = policy(&Method::GET, "/api/v2/releases/sourceIdentities");
    let response = apply_response(selected, &HeaderMap::new(), json()).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response.headers()[header::CACHE_CONTROL],
        "public, max-age=0, s-maxage=60, must-revalidate"
    );
    assert!(response.headers().contains_key(header::ETAG));
    assert!(!response.headers().contains_key(header::VARY));
    assert!(!response.headers().contains_key(header::SET_COOKIE));

    let mut conditional = HeaderMap::new();
    conditional.insert(header::IF_NONE_MATCH, response.headers()[header::ETAG].clone());
    let same = apply_response(Policy::PublicShort, &conditional, json()).await;
    assert_eq!(same.status(), StatusCode::NOT_MODIFIED);
    assert_eq!(
        same.headers()[header::CACHE_CONTROL],
        "public, max-age=0, s-maxage=60, must-revalidate"
    );
    assert!(!same.headers().contains_key(header::VARY));
}
