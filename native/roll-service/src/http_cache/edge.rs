//! Per-reader edge caching for a short allowlist of expensive private reads
//! (#8408).
//!
//! Vercel stores no response to a request that carries `Authorization`. An
//! allowlisted read may instead carry the same bearer value in
//! [`READER_CREDENTIAL_HEADER`], which the response names in `Vary`, so the edge
//! keeps one stored copy per credential. Every other route ignores the header.
//!
//! A stored copy is served without reaching this service, so a revoked token can
//! still read it for [`EDGE_CACHE_CONTROL`]'s lifetime. Nothing purges the tags
//! on writes yet (#8413), which is why the web client does not send the header.
use crate::{
    auth::{identity::authenticate_claims, VerifiedAccessClaims},
    AppState,
};
use axum::{
    extract::{FromRequestParts, Request, State},
    http::{header, HeaderMap, HeaderName, HeaderValue, Method, StatusCode},
    middleware::Next,
    response::Response,
};
use std::sync::Arc;

/// Request header that carries the reader's bearer value on allowlisted reads.
pub const READER_CREDENTIAL_HEADER: &str = "x-comicpile-reader";

/// Edge freshness for one reader's stored copy.
const EDGE_CACHE_CONTROL: &str = "max-age=60";

const CDN_CACHE_CONTROL: HeaderName = HeaderName::from_static("vercel-cdn-cache-control");
const CACHE_TAG: HeaderName = HeaderName::from_static("vercel-cache-tag");

/// The purge area of an allowlisted read, or `None` for every other request.
fn area(method: &Method, path: &str) -> Option<&'static str> {
    if method != Method::GET {
        return None;
    }
    let numeric = |id: &str| id.parse::<i32>().is_ok_and(|id| id > 0);
    let segments: Vec<_> = path.trim_start_matches('/').split('/').collect();
    match segments.as_slice() {
        ["api", "v2", "threads" | "reading-lists" | "reading-graph" | "readerManifest"] => {
            Some("library")
        }
        ["api", "v2", "reading-lists", id, "reader"] if numeric(id) => Some("library"),
        ["api", "v2", "creators"] => Some("creators"),
        ["api", "v2", "issues", id, "comicvine"]
        | ["api", "v2", "comicvine", "series", id, "issues"]
            if numeric(id) =>
        {
            Some("comicvine")
        }
        ["api", "v2", "roll", "die-state" | "eligible-issue-ids"] => Some("roll"),
        _ => None,
    }
}

/// The cache tag that names one reader's stored copies of one area.
fn reader_tag(user_id: i32, area: &str) -> String {
    format!("u{user_id}-{area}")
}

/// Marks a response as one verified reader's representation of one area.
#[derive(Clone, Copy)]
struct EdgeReader {
    user_id: i32,
    area: &'static str,
}

/// Runs inside the request deadline: let an allowlisted read authenticate from
/// the dedicated header, and record whose representation came back.
pub(crate) async fn accept_reader_credential(
    State(state): State<Arc<AppState>>,
    request: Request,
    next: Next,
) -> Response {
    let Some(area) = area(request.method(), request.uri().path()) else {
        return next.run(request).await;
    };
    let mut values = request.headers().get_all(READER_CREDENTIAL_HEADER).iter();
    let (Some(value), None) = (values.next(), values.next()) else {
        return next.run(request).await;
    };
    if request.headers().contains_key(header::AUTHORIZATION) {
        return next.run(request).await;
    }
    let mut credential = value.clone();
    credential.set_sensitive(true);

    let (mut parts, body) = request.into_parts();
    // Keep one copy of the credential, the one marked to stay out of logs.
    parts.headers.remove(READER_CREDENTIAL_HEADER);
    parts.headers.insert(header::AUTHORIZATION, credential);
    let claims = VerifiedAccessClaims::from_request_parts(&mut parts, &state).await;
    let mut response = next.run(Request::from_parts(parts, body)).await;
    // A refused credential gets the handler's own 401 and no reader mark.
    let Ok(claims) = claims else {
        return response;
    };
    if !matches!(response.status(), StatusCode::OK | StatusCode::NOT_MODIFIED) {
        return response;
    }
    // The tag needs the verified owner id; this also repeats the revocation
    // check before anything is marked for storage.
    match authenticate_claims(&state, &claims).await {
        Ok(reader) => {
            response.extensions_mut().insert(EdgeReader {
                user_id: reader.id(),
                area,
            });
        }
        Err(error) => tracing::debug!(
            error_kind = crate::error_kind(&error),
            "reader read left untagged"
        ),
    }
    response
}

/// Runs outside the private cache policy: allow the edge to store only a
/// representation that policy kept and that carries a verified reader mark.
pub(crate) async fn publish_reader_tags(request: Request, next: Next) -> Response {
    let mut response = next.run(request).await;
    let Some(reader) = response.extensions_mut().remove::<EdgeReader>() else {
        return response;
    };
    let status = response.status();
    let headers = response.headers_mut();
    let kept = headers
        .get(header::CACHE_CONTROL)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| !value.contains("no-store"));
    if !kept || headers.contains_key(header::SET_COOKIE) {
        return response;
    }
    vary_on_reader_header(headers);
    if status == StatusCode::OK {
        let Ok(tag) = HeaderValue::from_str(&reader_tag(reader.user_id, reader.area)) else {
            return response;
        };
        headers.insert(CACHE_TAG, tag);
        headers.insert(
            CDN_CACHE_CONTROL,
            HeaderValue::from_static(EDGE_CACHE_CONTROL),
        );
    }
    response
}

/// Vercel stores nothing that varies on `Cookie`, and this representation was
/// selected by the dedicated header alone.
fn vary_on_reader_header(headers: &mut HeaderMap) {
    let mut names: Vec<String> = headers
        .get_all(header::VARY)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .map(str::trim)
        .filter(|name| {
            !name.is_empty()
                && !name.eq_ignore_ascii_case("authorization")
                && !name.eq_ignore_ascii_case("cookie")
        })
        .map(str::to_owned)
        .collect();
    names.push(READER_CREDENTIAL_HEADER.to_owned());
    if let Ok(value) = HeaderValue::from_str(&names.join(", ")) {
        headers.insert(header::VARY, value);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_allowlisted_gets_have_an_area() {
        for (path, expected) in [
            ("/api/v2/threads", "library"),
            ("/api/v2/reading-lists", "library"),
            ("/api/v2/reading-lists/7/reader", "library"),
            ("/api/v2/reading-graph", "library"),
            ("/api/v2/readerManifest", "library"),
            ("/api/v2/creators", "creators"),
            ("/api/v2/issues/7/comicvine", "comicvine"),
            ("/api/v2/comicvine/series/7/issues", "comicvine"),
            ("/api/v2/roll/die-state", "roll"),
            ("/api/v2/roll/eligible-issue-ids", "roll"),
        ] {
            assert_eq!(area(&Method::GET, path), Some(expected), "{path}");
            for method in [Method::HEAD, Method::POST, Method::PATCH, Method::DELETE] {
                assert_eq!(area(&method, path), None, "{method} {path}");
            }
        }
        for path in [
            "/api/v2/auth/me",
            "/api/v2/threads/7",
            "/api/v2/threads/",
            "/api/v2/issues/7",
            "/api/v2/issues/abc/comicvine",
            "/api/v2/creators/showcase",
            "/api/v2/comicvine/search/series",
            "/api/v2/cblSources",
        ] {
            assert_eq!(area(&Method::GET, path), None, "{path}");
        }
    }

    #[test]
    fn tags_never_collide_across_readers_or_areas() {
        assert_eq!(reader_tag(12, "library"), "u12-library");
        assert_ne!(reader_tag(1, "library"), reader_tag(12, "library"));
        assert_ne!(reader_tag(12, "library"), reader_tag(12, "creators"));
    }

    #[test]
    fn vary_keeps_other_names_and_drops_credentials_the_edge_cannot_key_on() {
        let mut headers = HeaderMap::new();
        headers.append(
            header::VARY,
            HeaderValue::from_static("Authorization, Cookie"),
        );
        headers.append(header::VARY, HeaderValue::from_static("X-Reader-Timezone"));
        vary_on_reader_header(&mut headers);
        assert_eq!(
            headers[header::VARY],
            "X-Reader-Timezone, x-comicpile-reader"
        );
    }
}
