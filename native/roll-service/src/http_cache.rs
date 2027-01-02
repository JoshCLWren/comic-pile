//! Explicit HTTP cache policy for authenticated API representations.
//! The default is fail-closed; only selected, read-only JSON responses opt in.
use axum::{
    body::{to_bytes, Body, HttpBody},
    extract::Request,
    http::{header, HeaderMap, HeaderValue, Method, StatusCode},
    middleware::Next,
    response::Response,
};
use sha2::{Digest, Sha256};

pub(crate) mod edge;
mod library_version;
#[cfg(test)]
mod public_tests;

const MAX_VALIDATED_BYTES: usize = 2 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Policy {
    NoStore,
    Revalidate,
    ProviderSearch,
    /// Identical for every reader (#7518): the edge CDN may store it.
    Public,
    /// Public and identical for every reader, but short-lived so a newly
    /// published row is visible to recovery without a DB-waking check on
    /// every no-op pass (#7623).
    PublicShort,
}

/// Edge freshness for public reads. The CDN serves a stored copy for a day
/// and refreshes it in the background for a week after that.
const PUBLIC_CACHE_CONTROL: &str = "public, s-maxage=86400, stale-while-revalidate=604800";

/// Short edge freshness for public recovery windows. Release-recovery checks
/// must not wake the production database on every no-op pass, but a plain day-
/// long cache can hide a row published moments before and make recovery select
/// the same source again. A one-minute edge TTL bounds that staleness while
/// keeping repeated checks off origin (#7623).
const PUBLIC_SHORT_CACHE_CONTROL: &str = "public, max-age=0, s-maxage=60, must-revalidate";

fn policy(method: &Method, path: &str) -> Policy {
    if method != Method::GET {
        return Policy::NoStore;
    }
    if path == "/api/v2/comicvine/search/series" {
        return Policy::ProviderSearch;
    }
    let numeric = |id: &str| id.parse::<i32>().is_ok_and(|id| id > 0);
    let segments: Vec<_> = path.trim_start_matches('/').split('/').collect();
    match segments.as_slice() {
        // #7518: the shared CBL catalog reads take no session.
        ["api", "v2", "cblSources" | "cblOccurrences"] => Policy::Public,
        ["api", "v2", "cblSources", id] if numeric(id) => Policy::Public,
        // #7623: recovery reads recorded source identities (including hidden
        // rows) without a DB-waking check on every no-op pass. Short edge TTL
        // so a publish moments before is visible quickly.
        ["api", "v2", "releases", "sourceIdentities"] => Policy::PublicShort,
        ["api", "v2", "threads" | "reading-lists" | "reading-graph" | "creators" | "readerManifest"] => {
            Policy::Revalidate
        }
        // The showcase handler owns its reader-day freshness; this policy only
        // lets the shared weak ETag/304 boundary run over its JSON body.
        ["api", "v2", "creators", "showcase"] => Policy::Revalidate,
        ["api", "v2", "threads" | "queue-entries" | "issues" | "reading-lists", id]
        | ["api", "v2", "threads", id, "issues" | "creatorCredits"]
        | ["api", "v2", "issues", id, "comicvine" | "reader-context"]
        | ["api", "v2", "reading-lists", id, "reader"]
        | ["api", "v2", "comicvine", "issues", id, "identity"]
        | ["api", "v2", "comicvine", "series", id, "issues"]
            if numeric(id) =>
        {
            Policy::Revalidate
        }
        ["api", "v2", "roll", "die-state" | "eligible-issue-ids"] => Policy::Revalidate,
        _ => Policy::NoStore,
    }
}

fn no_store(headers: &mut HeaderMap) {
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.remove(header::ETAG);
}

/// Cover ingress-only health, metrics, demo and dispatch failures without
/// overwriting a policy already set by the authenticated inner router.
pub async fn ingress_default(request: Request, next: Next) -> Response {
    let mut response = next.run(request).await;
    if !(response.status().is_success() || response.status() == StatusCode::NOT_MODIFIED)
        || response.headers().contains_key(header::SET_COOKIE)
        || !response.headers().contains_key(header::CACHE_CONTROL)
    {
        no_store(response.headers_mut());
    }
    response
}

pub(crate) fn matches_validator(headers: &HeaderMap, etag: &str) -> bool {
    let strong = etag.strip_prefix("W/").unwrap_or(etag);
    headers
        .get_all(header::IF_NONE_MATCH)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .any(|value| {
            let value = value.trim();
            value == "*" || value.strip_prefix("W/").unwrap_or(value) == strong
        })
}

/// Run version checks inside the request deadline/cancellation boundary, while
/// the outer cache layer still owns error and fallback body-cache policies.
pub(crate) async fn library_revalidation(
    axum::extract::State(state): axum::extract::State<std::sync::Arc<crate::AppState>>,
    request: Request,
    next: Next,
) -> Response {
    let request_headers = request.headers().clone();
    let (request, validator) = match library_version::prepare(state, request).await {
        Ok(prepared) => prepared,
        Err(error) => {
            let mut response = axum::response::IntoResponse::into_response(error);
            no_store(response.headers_mut());
            return response;
        }
    };
    if let Some(validator) = &validator {
        if matches_validator(&request_headers, validator) {
            return library_version::not_modified(validator);
        }
    }
    let mut response = next.run(request).await;
    if response.status() == StatusCode::OK && !response.headers().contains_key(header::SET_COOKIE) {
        if let Some(validator) = validator {
            library_version::set_validator(response.headers_mut(), &validator);
        }
    }
    response
}

/// Authenticate before evaluating any validator. Selected library reads can
/// skip materialization using the shared version; other reads hash the body.
/// No positive freshness window is used for editable or reader-specific data.
pub async fn apply(request: Request, next: Next) -> Response {
    let selected = policy(request.method(), request.uri().path());
    let request_headers = request.headers().clone();
    let response = next.run(request).await;
    apply_response(selected, &request_headers, response).await
}

async fn apply_response(
    selected: Policy,
    request_headers: &HeaderMap,
    mut response: Response,
) -> Response {
    // A revalidated handler may answer 304 itself from a cheap version, before
    // any body exists (#7501). Keep its validator and policy as they are.
    if selected == Policy::Revalidate
        && response.status() == StatusCode::NOT_MODIFIED
        && response.headers().contains_key(header::ETAG)
        && response.headers().contains_key(header::CACHE_CONTROL)
        && !response.headers().contains_key(header::SET_COOKIE)
    {
        return response;
    }
    if selected == Policy::NoStore
        || response.status() != StatusCode::OK
        || response.headers().contains_key(header::SET_COOKIE)
    {
        no_store(response.headers_mut());
        return response;
    }
    // A handler that sets its own validator owns revalidation for this
    // representation. Replacing it with the body digest would make the
    // handler's cheap conditional path unreachable: the browser could only
    // ever send the digest back, never the validator the handler compares
    // against (#7501).
    if response.headers().contains_key(header::ETAG)
        && response.headers().contains_key(header::CACHE_CONTROL)
    {
        return response;
    }
    // An explicit handler policy (for example the showcase's reader-day
    // freshness) wins over the default, but the shared ETag/304 boundary below
    // still applies to its JSON body.
    let handler_cache_control = response.headers().get(header::CACHE_CONTROL).cloned();
    let is_json = response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.split(';').next() == Some("application/json"));
    if !is_json
        || response.headers().contains_key(header::CONTENT_ENCODING)
        || !response
            .body()
            .size_hint()
            .upper()
            .is_some_and(|size| size <= MAX_VALIDATED_BYTES as u64)
    {
        no_store(response.headers_mut());
        return response;
    }

    let (mut parts, body) = response.into_parts();
    let Ok(bytes) = to_bytes(body, MAX_VALIDATED_BYTES).await else {
        let mut error = Response::new(Body::from("Internal Server Error"));
        *error.status_mut() = StatusCode::INTERNAL_SERVER_ERROR;
        no_store(error.headers_mut());
        return error;
    };
    let digest = Sha256::digest(&bytes);
    let hex: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
    let etag = format!("W/\"{hex}\"");
    let Ok(header_value) = HeaderValue::from_str(&etag) else {
        no_store(&mut parts.headers);
        return Response::from_parts(parts, Body::from(bytes));
    };

    // Provider search is independent of user mappings. Empty results can also
    // represent missing provider configuration, so only cache nonempty results.
    let fresh = selected == Policy::ProviderSearch
        && serde_json::from_slice::<serde_json::Value>(&bytes)
            .ok()
            .and_then(|value| {
                value
                    .get("results")
                    .and_then(|rows| rows.as_array())
                    .map(|rows| !rows.is_empty())
            })
            .unwrap_or(false);
    parts.headers.insert(
        header::CACHE_CONTROL,
        handler_cache_control.unwrap_or_else(|| {
            HeaderValue::from_static(match selected {
                Policy::Public => PUBLIC_CACHE_CONTROL,
                Policy::PublicShort => PUBLIC_SHORT_CACHE_CONTROL,
                _ if fresh => "private, max-age=300, must-revalidate",
                _ => "private, no-cache",
            })
        }),
    );
    // A public body never depends on the credential. Vercel stores no response
    // that varies on Cookie, so a public read sends no Vary at all (#7518).
    if !matches!(selected, Policy::Public | Policy::PublicShort) {
        parts.headers.append(
            header::VARY,
            HeaderValue::from_static("Authorization, Cookie"),
        );
    }
    parts.headers.insert(header::ETAG, header_value);

    if matches_validator(request_headers, &etag) {
        parts.status = StatusCode::NOT_MODIFIED;
        parts.headers.remove(header::CONTENT_LENGTH);
        parts.headers.remove(header::CONTENT_TYPE);
        return Response::from_parts(parts, Body::empty());
    }
    Response::from_parts(parts, Body::from(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{response::IntoResponse, Json};

    fn json(value: i32) -> Response {
        Json(serde_json::json!({"value": value})).into_response()
    }

    #[tokio::test]
    async fn conditional_read_revalidates_changed_content_and_isolates_credentials() {
        let headers = HeaderMap::new();
        let first = apply_response(Policy::Revalidate, &headers, json(1)).await;
        assert_eq!(first.headers()[header::CACHE_CONTROL], "private, no-cache");
        assert_eq!(first.headers()[header::VARY], "Authorization, Cookie");
        let mut conditional = HeaderMap::new();
        conditional.insert(header::IF_NONE_MATCH, first.headers()[header::ETAG].clone());
        let same = apply_response(Policy::Revalidate, &conditional, json(1)).await;
        assert_eq!(same.status(), StatusCode::NOT_MODIFIED);
        assert_eq!(same.headers()[header::ETAG], first.headers()[header::ETAG]);
        assert!(to_bytes(same.into_body(), 1024).await.unwrap().is_empty());
        let changed = apply_response(Policy::Revalidate, &conditional, json(2)).await;
        assert_eq!(changed.status(), StatusCode::OK);
        assert_ne!(
            changed.headers()[header::ETAG],
            first.headers()[header::ETAG]
        );
    }

    #[tokio::test]
    async fn handler_freshness_survives_the_shared_etag_boundary() {
        let headers = HeaderMap::new();
        let mut response = json(1);
        response.headers_mut().insert(
            header::CACHE_CONTROL,
            HeaderValue::from_static("private, max-age=120"),
        );
        response
            .headers_mut()
            .insert(header::VARY, HeaderValue::from_static("X-Reader-Timezone"));
        let first = apply_response(Policy::Revalidate, &headers, response).await;
        assert_eq!(
            first.headers()[header::CACHE_CONTROL],
            "private, max-age=120"
        );
        assert!(first.headers()[header::ETAG]
            .to_str()
            .unwrap_or_default()
            .starts_with("W/\""));
        let vary: Vec<&str> = first
            .headers()
            .get_all(header::VARY)
            .iter()
            .filter_map(|value| value.to_str().ok())
            .collect();
        assert_eq!(vary, ["X-Reader-Timezone", "Authorization, Cookie"]);

        let mut conditional = HeaderMap::new();
        conditional.insert(header::IF_NONE_MATCH, first.headers()[header::ETAG].clone());
        let same = apply_response(Policy::Revalidate, &conditional, json(1)).await;
        assert_eq!(same.status(), StatusCode::NOT_MODIFIED);
        assert_eq!(same.headers()[header::CACHE_CONTROL], "private, no-cache");
        let mut handler_response = json(1);
        handler_response.headers_mut().insert(
            header::CACHE_CONTROL,
            HeaderValue::from_static("private, max-age=120"),
        );
        let revalidated = apply_response(Policy::Revalidate, &conditional, handler_response).await;
        assert_eq!(revalidated.status(), StatusCode::NOT_MODIFIED);
        assert_eq!(
            revalidated.headers()[header::CACHE_CONTROL],
            "private, max-age=120"
        );
    }

    #[tokio::test]
    async fn never_cache_mutations_errors_or_cookie_setting_responses() {
        let mut conditional = HeaderMap::new();
        conditional.insert(header::IF_NONE_MATCH, HeaderValue::from_static("*"));
        let mut unauthorized = json(1);
        *unauthorized.status_mut() = StatusCode::UNAUTHORIZED;
        let mut cookie = json(1);
        cookie
            .headers_mut()
            .insert(header::SET_COOKIE, HeaderValue::from_static("test=value"));
        for (policy, response) in [
            (Policy::NoStore, json(1)),
            (Policy::Revalidate, unauthorized),
            (Policy::Revalidate, cookie),
        ] {
            let result = apply_response(policy, &conditional, response).await;
            assert_ne!(result.status(), StatusCode::NOT_MODIFIED);
            assert_eq!(result.headers()[header::CACHE_CONTROL], "no-store");
            assert!(!result.headers().contains_key(header::ETAG));
        }
    }

    #[tokio::test]
    async fn a_handler_304_with_its_own_validator_passes_through_only_when_revalidated() {
        let headers = HeaderMap::new();
        let handler_304 = || {
            let mut response = StatusCode::NOT_MODIFIED.into_response();
            response
                .headers_mut()
                .insert(header::ETAG, HeaderValue::from_static("W/\"pool\""));
            response.headers_mut().insert(
                header::CACHE_CONTROL,
                HeaderValue::from_static("private, no-cache"),
            );
            response
        };
        let kept = apply_response(Policy::Revalidate, &headers, handler_304()).await;
        assert_eq!(kept.status(), StatusCode::NOT_MODIFIED);
        assert_eq!(kept.headers()[header::ETAG], "W/\"pool\"");
        assert_eq!(kept.headers()[header::CACHE_CONTROL], "private, no-cache");
        let stripped = apply_response(Policy::NoStore, &headers, handler_304()).await;
        assert_eq!(stripped.headers()[header::CACHE_CONTROL], "no-store");
        assert!(!stripped.headers().contains_key(header::ETAG));
    }

    #[tokio::test]
    async fn a_handler_validator_is_never_replaced_by_the_body_digest() {
        let headers = HeaderMap::new();
        let handler_owned = || {
            let mut response = json(1);
            response
                .headers_mut()
                .insert(header::ETAG, HeaderValue::from_static("W/\"pool-version\""));
            response.headers_mut().insert(
                header::CACHE_CONTROL,
                HeaderValue::from_static("private, no-cache"),
            );
            response.headers_mut().append(
                header::VARY,
                HeaderValue::from_static("Authorization, Cookie"),
            );
            response
        };

        let kept = apply_response(Policy::Revalidate, &headers, handler_owned()).await;
        assert_eq!(kept.status(), StatusCode::OK);
        assert_eq!(kept.headers()[header::ETAG], "W/\"pool-version\"");
        assert_eq!(kept.headers()[header::CACHE_CONTROL], "private, no-cache");
        assert_eq!(kept.headers()[header::VARY], "Authorization, Cookie");

        // A body digest the handler did not emit must not turn its response
        // into a 304 behind the handler's back: the handler already decided
        // revalidation from its own cheap validator.
        let digested = apply_response(Policy::Revalidate, &headers, json(1)).await;
        let mut conditional = HeaderMap::new();
        conditional.insert(
            header::IF_NONE_MATCH,
            digested.headers()[header::ETAG].clone(),
        );
        let kept = apply_response(Policy::Revalidate, &conditional, handler_owned()).await;
        assert_eq!(kept.status(), StatusCode::OK);
        assert_eq!(kept.headers()[header::ETAG], "W/\"pool-version\"");
    }

    #[tokio::test]
    async fn provider_search_has_bounded_freshness_only_for_nonempty_results() {
        let headers = HeaderMap::new();
        let found = Json(serde_json::json!({"results": [{"id": 1}]})).into_response();
        let found = apply_response(Policy::ProviderSearch, &headers, found).await;
        assert_eq!(
            found.headers()[header::CACHE_CONTROL],
            "private, max-age=300, must-revalidate"
        );
        let empty = Json(serde_json::json!({"results": []})).into_response();
        let empty = apply_response(Policy::ProviderSearch, &headers, empty).await;
        assert_eq!(empty.headers()[header::CACHE_CONTROL], "private, no-cache");
    }

    #[test]
    fn only_reviewed_get_paths_opt_in() {
        assert_eq!(policy(&Method::GET, "/api/v2/threads"), Policy::Revalidate);
        assert_eq!(
            policy(&Method::GET, "/api/v2/readerManifest"),
            Policy::Revalidate
        );
        assert_eq!(
            policy(&Method::GET, "/api/v2/reading-lists/12/reader"),
            Policy::Revalidate
        );
        assert_eq!(
            policy(&Method::GET, "/api/v2/creators/showcase"),
            Policy::Revalidate
        );
        // The two read-only scoped Roll resources opt into private revalidation,
        // including the eligible-IDs query variants (the path carries no query).
        assert_eq!(
            policy(&Method::GET, "/api/v2/roll/die-state"),
            Policy::Revalidate
        );
        assert_eq!(
            policy(&Method::GET, "/api/v2/roll/eligible-issue-ids"),
            Policy::Revalidate
        );
        for path in [
            "/api/v2/auth/me",
            "/api/v2/cron/release-sync",
            "/api/v2/images/proxy",
            "/api/v2/threads/future-sensitive-operation",
        ] {
            assert_eq!(policy(&Method::GET, path), Policy::NoStore);
        }
        assert_eq!(policy(&Method::PATCH, "/api/v2/issues/2"), Policy::NoStore);
        assert_eq!(
            policy(&Method::POST, "/api/v2/issues/cards"),
            Policy::NoStore
        );
    }
}
