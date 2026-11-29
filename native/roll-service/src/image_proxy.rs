//! Authenticated, allowlisted proxy for ComicVine cover art (#6104).
//!
//! `GET /api/v2/images/proxy?url=<cover url>` lets the frontend load a provider
//! cover as a WebGL texture. The browser fetches it same-origin with the normal
//! bearer token and turns the bytes into a blob URL, so no CORS header is
//! needed (or emitted).
//!
//! This is a server-side fetcher, so it is deliberately not a general proxy:
//!
//! * the caller must be an authenticated reader ([`AuthenticatedUser`]);
//! * the target must be `https://` on an exact host allowlist (no IP literals,
//!   no userinfo, no non-default port) under `/a/uploads/`;
//! * the outbound request is built from the re-serialised URL path only, goes
//!   through the injectable [`crate::outbound`] seam to the allowlisted host,
//!   and carries no cookies or authorisation headers;
//! * redirects are never followed (any 3xx is a failure);
//! * only raster `image/*` content types are accepted (never SVG);
//! * the body is capped at [`MAX_IMAGE_BYTES`], and the exchange has a
//!   deadline;
//! * concurrent upstream fetches are bounded process-wide.
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use axum::{
    extract::{Query, State},
    http::{header, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
};
use bytes::Bytes;
use http_body_util::BodyExt;
use serde::Deserialize;

use crate::auth::identity::AuthenticatedUser;
use crate::outbound::{OutboundHttp, OutboundRequest};
use crate::{ApiError, AppState};

/// Exact hosts that serve stored `cover_image_url` values.
pub const ALLOWED_HOSTS: &[&str] = &["comicvine.gamespot.com"];
/// Only the provider's upload tree is proxied.
const ALLOWED_PATH_PREFIX: &str = "/a/uploads/";
/// Maximum accepted image body.
pub const MAX_IMAGE_BYTES: usize = 10 * 1024 * 1024;
/// Deadline for connect + headers + body.
const FETCH_TIMEOUT: Duration = Duration::from_secs(15);
/// Maximum simultaneous upstream fetches, process-wide.
const MAX_IN_FLIGHT: usize = 16;
/// Raster types a texture can use. SVG is excluded: it can carry script.
const ALLOWED_CONTENT_TYPES: &[&str] = &[
    "image/jpeg",
    "image/png",
    "image/webp",
    "image/gif",
    "image/avif",
];

static IN_FLIGHT: AtomicUsize = AtomicUsize::new(0);

struct FlightPermit;

impl FlightPermit {
    fn acquire() -> Option<Self> {
        let previous = IN_FLIGHT.fetch_add(1, Ordering::AcqRel);
        if previous >= MAX_IN_FLIGHT {
            IN_FLIGHT.fetch_sub(1, Ordering::AcqRel);
            return None;
        }
        Some(Self)
    }
}

impl Drop for FlightPermit {
    fn drop(&mut self) {
        IN_FLIGHT.fetch_sub(1, Ordering::AcqRel);
    }
}

#[derive(Deserialize)]
pub struct ImageProxyQuery {
    url: String,
}

/// A validated upstream target: an allowlisted host and its origin-form path.
#[derive(Debug, PartialEq, Eq)]
pub struct ProxyTarget {
    pub host: &'static str,
    pub path: String,
}

/// Validate a caller-supplied cover URL against the exact allowlist.
pub fn validate_target(raw: &str) -> Result<ProxyTarget, ApiError> {
    let reject = |detail: &str| ApiError::BadRequest(detail.to_string());
    let parsed = url::Url::parse(raw).map_err(|_| reject("Invalid image URL"))?;
    if parsed.scheme() != "https" {
        return Err(reject("Only https image URLs are allowed"));
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(reject("Image URL must not carry credentials"));
    }
    if parsed.port().is_some() {
        return Err(reject("Image URL must use the default port"));
    }
    // `Host::Domain` only: IP literals can never match the allowlist.
    let host = match parsed.host() {
        Some(url::Host::Domain(host)) => host,
        _ => return Err(reject("Image host is not allowed")),
    };
    let host = ALLOWED_HOSTS
        .iter()
        .copied()
        .find(|allowed| *allowed == host)
        .ok_or_else(|| reject("Image host is not allowed"))?;
    if !parsed.path().starts_with(ALLOWED_PATH_PREFIX) {
        return Err(reject("Image path is not allowed"));
    }
    let mut path = parsed.path().to_owned();
    if let Some(query) = parsed.query() {
        path.push('?');
        path.push_str(query);
    }
    Ok(ProxyTarget { host, path })
}

/// A fetched, validated image.
#[derive(Debug)]
pub struct FetchedImage {
    pub content_type: &'static str,
    pub body: Bytes,
}

fn bad_gateway(detail: &str) -> ApiError {
    ApiError::Detail {
        status: StatusCode::BAD_GATEWAY,
        detail: detail.to_string(),
    }
}

fn canonical_content_type(headers: &http::HeaderMap) -> Option<&'static str> {
    let raw = headers.get(header::CONTENT_TYPE)?.to_str().ok()?;
    let essence = raw.split(';').next()?.trim().to_ascii_lowercase();
    ALLOWED_CONTENT_TYPES
        .iter()
        .copied()
        .find(|allowed| *allowed == essence)
}

/// Fetch a validated target through the outbound seam. Never follows
/// redirects, never forwards caller credentials.
pub async fn fetch_image(
    outbound: &dyn OutboundHttp,
    target: &ProxyTarget,
) -> Result<FetchedImage, ApiError> {
    let request = OutboundRequest::get(
        target.path.clone(),
        vec![
            ("user-agent".to_string(), "ComicPile/1.0".to_string()),
            ("accept".to_string(), "image/*".to_string()),
            ("accept-encoding".to_string(), "identity".to_string()),
            ("connection".to_string(), "close".to_string()),
        ],
    );
    let exchange = async {
        let response = outbound
            .send(target.host, request)
            .await
            .map_err(|_| bad_gateway("Failed to fetch image"))?;
        // Redirects (3xx) are not success: an off-allowlist Location is never
        // followed.
        if !response.status.is_success() {
            return Err(bad_gateway("Upstream image fetch failed"));
        }
        let content_type = canonical_content_type(&response.headers)
            .ok_or_else(|| bad_gateway("Upstream response is not an allowed image type"))?;
        let declared = response
            .headers
            .get(header::CONTENT_LENGTH)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.parse::<usize>().ok());
        if declared.is_some_and(|length| length > MAX_IMAGE_BYTES) {
            return Err(bad_gateway("Upstream image is too large"));
        }
        let mut data: Vec<u8> = Vec::new();
        let mut body = response.body;
        while let Some(frame) = body.frame().await {
            let frame = frame.map_err(|_| bad_gateway("Failed to read image"))?;
            if let Ok(chunk) = frame.into_data() {
                if data.len() + chunk.len() > MAX_IMAGE_BYTES {
                    return Err(bad_gateway("Upstream image is too large"));
                }
                data.extend_from_slice(&chunk);
            }
        }
        if data.is_empty() {
            return Err(bad_gateway("Upstream image is empty"));
        }
        Ok(FetchedImage {
            content_type,
            body: Bytes::from(data),
        })
    };
    tokio::time::timeout(FETCH_TIMEOUT, exchange)
        .await
        .map_err(|_| bad_gateway("Image fetch timed out"))?
}

/// `GET /api/v2/images/proxy` — authenticated cover fetch.
pub async fn image_proxy(
    State(state): State<Arc<AppState>>,
    _user: AuthenticatedUser,
    Query(params): Query<ImageProxyQuery>,
) -> Result<Response, ApiError> {
    let target = validate_target(&params.url)?;
    let _permit = FlightPermit::acquire().ok_or_else(|| ApiError::Detail {
        status: StatusCode::TOO_MANY_REQUESTS,
        detail: "Too many image requests in flight".to_string(),
    })?;
    let image = fetch_image(state.outbound.as_ref(), &target).await?;
    let mut response = (StatusCode::OK, image.body).into_response();
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static(image.content_type),
    );
    // Authenticated response: private cache only. Cover URLs are immutable.
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, max-age=31536000, immutable"),
    );
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    Ok(response)
}

/// OpenAPI declaration.
#[utoipa::path(
    get,
    path = "/api/v2/images/proxy",
    tag = "images",
    params(("url" = String, Query, description = "Allowlisted ComicVine https cover URL")),
    responses(
        (status = 200, description = "Cover image bytes", content_type = "image/*"),
        (status = 400, description = "URL is not an allowlisted https cover URL"),
        (status = 401, description = "Not authenticated"),
        (status = 429, description = "Too many image fetches in flight"),
        (status = 502, description = "Upstream failed, redirected, was not an image or was too large")
    ),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
pub fn image_proxy_documentation() {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::outbound::RecordingFakeOutbound;
    use axum::body::Body;
    use axum::http::Request;
    use tower::ServiceExt;

    const COVER: &str = "https://comicvine.gamespot.com/a/uploads/scale_large/0/40/1-a.jpg";

    fn image_headers(content_type: &str) -> http::HeaderMap {
        let mut headers = http::HeaderMap::new();
        headers.insert(
            header::CONTENT_TYPE,
            HeaderValue::from_str(content_type).unwrap(),
        );
        headers
    }

    fn target() -> ProxyTarget {
        validate_target(COVER).unwrap()
    }

    #[test]
    fn allowed_host_validates_and_keeps_path_and_query() {
        let target =
            validate_target("https://comicvine.gamespot.com/a/uploads/original/1/2/3-x.jpg?v=2")
                .unwrap();
        assert_eq!(target.host, "comicvine.gamespot.com");
        assert_eq!(target.path, "/a/uploads/original/1/2/3-x.jpg?v=2");
    }

    #[test]
    fn rejected_targets() {
        for url in [
            "http://comicvine.gamespot.com/a/uploads/x.jpg",
            "https://example.com/a/uploads/x.jpg",
            "https://evil.comicvine.gamespot.com/a/uploads/x.jpg",
            "https://comicvine.gamespot.com.evil.test/a/uploads/x.jpg",
            "https://comicvine.gamespot.com@evil.test/a/uploads/x.jpg",
            "https://user:pw@comicvine.gamespot.com/a/uploads/x.jpg",
            "https://comicvine.gamespot.com:8443/a/uploads/x.jpg",
            "https://127.0.0.1/a/uploads/x.jpg",
            "https://10.0.0.1/a/uploads/x.jpg",
            "https://169.254.169.254/a/uploads/x.jpg",
            "https://[::1]/a/uploads/x.jpg",
            "https://localhost/a/uploads/x.jpg",
            "https://comicvine.gamespot.com/api/issue/4000-1/",
            "https://comicvine.gamespot.com/a/uploads/../../api/x",
            "file:///etc/passwd",
            "not a url",
        ] {
            assert!(validate_target(url).is_err(), "must reject {url}");
        }
    }

    #[tokio::test]
    async fn allowed_host_fetch_succeeds_without_credentials() {
        let fake = RecordingFakeOutbound::new();
        fake.push_ok(
            StatusCode::OK,
            image_headers("image/jpeg"),
            Bytes::from_static(b"\xff\xd8jpeg"),
        );
        let image = fetch_image(&fake, &target()).await.unwrap();
        assert_eq!(image.content_type, "image/jpeg");
        assert_eq!(image.body.as_ref(), b"\xff\xd8jpeg");
        let calls = fake.calls();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].host, "comicvine.gamespot.com");
        assert_eq!(calls[0].path, "/a/uploads/scale_large/0/40/1-a.jpg");
        for (name, _) in &calls[0].headers {
            let name = name.to_ascii_lowercase();
            assert!(
                !matches!(
                    name.as_str(),
                    "cookie" | "authorization" | "x-csrf-token" | "proxy-authorization"
                ),
                "outbound request must not carry {name}"
            );
        }
    }

    #[tokio::test]
    async fn redirect_off_allowlist_is_not_followed() {
        let fake = RecordingFakeOutbound::new();
        let mut headers = image_headers("image/jpeg");
        headers.insert(
            header::LOCATION,
            HeaderValue::from_static("https://evil.test/x"),
        );
        fake.push_ok(StatusCode::FOUND, headers, Bytes::from_static(b"x"));
        assert!(fetch_image(&fake, &target()).await.is_err());
        assert_eq!(fake.calls().len(), 1, "no second request to the redirect");
    }

    #[tokio::test]
    async fn non_image_types_are_rejected() {
        for content_type in ["text/html", "application/json", "image/svg+xml", ""] {
            let fake = RecordingFakeOutbound::new();
            fake.push_ok(
                StatusCode::OK,
                image_headers(content_type),
                Bytes::from_static(b"<svg/>"),
            );
            assert!(
                fetch_image(&fake, &target()).await.is_err(),
                "must reject {content_type:?}"
            );
        }
    }

    #[tokio::test]
    async fn oversize_bodies_are_rejected() {
        let fake = RecordingFakeOutbound::new();
        fake.push_ok(
            StatusCode::OK,
            image_headers("image/png"),
            Bytes::from(vec![0u8; MAX_IMAGE_BYTES + 1]),
        );
        assert!(fetch_image(&fake, &target()).await.is_err());

        let fake = RecordingFakeOutbound::new();
        let mut headers = image_headers("image/png");
        headers.insert(
            header::CONTENT_LENGTH,
            HeaderValue::from_str(&(MAX_IMAGE_BYTES + 1).to_string()).unwrap(),
        );
        fake.push_ok(StatusCode::OK, headers, Bytes::from_static(b"x"));
        assert!(fetch_image(&fake, &target()).await.is_err());
    }

    #[tokio::test]
    async fn at_the_cap_is_accepted() {
        let fake = RecordingFakeOutbound::new();
        fake.push_ok(
            StatusCode::OK,
            image_headers("image/webp; charset=binary"),
            Bytes::from(vec![1u8; MAX_IMAGE_BYTES]),
        );
        let image = fetch_image(&fake, &target()).await.unwrap();
        assert_eq!(image.content_type, "image/webp");
    }

    #[tokio::test]
    async fn upstream_errors_map_to_bad_gateway() {
        let fake = RecordingFakeOutbound::new();
        fake.push_ok(
            StatusCode::NOT_FOUND,
            image_headers("image/png"),
            Bytes::new(),
        );
        assert!(fetch_image(&fake, &target()).await.is_err());
        // Unscripted fake fails closed like an unreachable network.
        assert!(fetch_image(&fake, &target()).await.is_err());
    }

    #[tokio::test]
    async fn unauthenticated_requests_are_rejected_before_any_fetch() {
        let config = crate::config::Config::from_lookup(|name| match name {
            "RUST_ROLL_DATABASE_URL" => Some("postgresql://localhost/unused".into()),
            "RUST_ROLL_JWT_SECRET" => Some("synthetic-secret".into()),
            _ => None,
        })
        .unwrap();
        let fake = Arc::new(RecordingFakeOutbound::new());
        let state = Arc::new(AppState::with_outbound(config, fake.clone()).unwrap());
        let uri = format!("/api/v2/images/proxy?url={}", urlencoding_free(COVER));
        for request in [
            Request::builder().uri(&uri).body(Body::empty()).unwrap(),
            Request::builder()
                .uri(&uri)
                .header(header::AUTHORIZATION, "Bearer not-a-real-token")
                .body(Body::empty())
                .unwrap(),
        ] {
            let response = crate::router(state.clone()).oneshot(request).await.unwrap();
            assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        }
        assert!(
            fake.calls().is_empty(),
            "no upstream fetch when unauthenticated"
        );
    }

    fn urlencoding_free(url: &str) -> String {
        form_urlencoded::byte_serialize(url.as_bytes()).collect()
    }

    #[test]
    fn flight_permits_are_bounded_and_released() {
        let permits: Vec<_> = (0..MAX_IN_FLIGHT)
            .map(|_| FlightPermit::acquire().unwrap())
            .collect();
        assert!(FlightPermit::acquire().is_none());
        drop(permits);
        assert!(FlightPermit::acquire().is_some());
    }
}
