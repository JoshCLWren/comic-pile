//! Image proxy for external cover images to enable CORS for WebGL textures.
use axum::{
    extract::Query,
    http::{HeaderMap, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    routing::get,
    Router,
};
use reqwest::Client;
use serde::Deserialize;
use tracing::{error, warn};

#[derive(Deserialize)]
pub struct ImageProxyQuery {
    url: String,
}

static HTTP_CLIENT: std::sync::OnceLock<Client> = std::sync::OnceLock::new();

fn get_client() -> &'static Client {
    HTTP_CLIENT.get_or_init(|| {
        Client::builder()
            .timeout(std::time::Duration::from_secs(10))
            .build()
            .unwrap_or_else(|e| panic!("Failed to create reqwest client: {e}"))
    })
}

pub async fn image_proxy(Query(params): Query<ImageProxyQuery>) -> Response {
    let url = params.url;

    // Validate URL - only allow HTTPS
    if !url.starts_with("https://") {
        warn!("Image proxy rejected non-HTTPS URL: {}", url);
        return (StatusCode::BAD_REQUEST, "Only HTTPS URLs are allowed").into_response();
    }

    // Basic SSRF protection - reject private IP ranges
    if let Ok(parsed) = url::Url::parse(&url) {
        if let Some(host) = parsed.host_str() {
            if is_private_host(host) {
                warn!("Image proxy rejected private host: {}", host);
                return (StatusCode::BAD_REQUEST, "Private hosts are not allowed").into_response();
            }
        }
    } else {
        warn!("Image proxy received invalid URL: {}", url);
        return (StatusCode::BAD_REQUEST, "Invalid URL").into_response();
    }

    let client = get_client();
    let response = match client.get(&url).send().await {
        Ok(r) => r,
        Err(e) => {
            error!("Image proxy request failed: {}", e);
            return (StatusCode::BAD_GATEWAY, "Failed to fetch image").into_response();
        }
    };

    let status = response.status();
    if !status.is_success() {
        warn!("Image proxy upstream returned {}: {}", status, url);
        return (StatusCode::BAD_GATEWAY, "Upstream image fetch failed").into_response();
    }

    let content_type = response
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("image/jpeg")
        .to_string();

    let bytes = match response.bytes().await {
        Ok(b) => b,
        Err(e) => {
            error!("Image proxy failed to read response body: {}", e);
            return (StatusCode::BAD_GATEWAY, "Failed to read image").into_response();
        }
    };

    let mut headers = HeaderMap::new();
    headers.insert(
        "content-type",
        HeaderValue::from_str(&content_type).unwrap_or(HeaderValue::from_static("image/jpeg")),
    );
    // Allow CORS for WebGL texture loading
    headers.insert("access-control-allow-origin", HeaderValue::from_static("*"));
    headers.insert(
        "access-control-allow-methods",
        HeaderValue::from_static("GET"),
    );
    headers.insert(
        "cache-control",
        HeaderValue::from_static("public, max-age=86400, immutable"),
    );

    (StatusCode::OK, headers, bytes).into_response()
}

fn is_private_host(host: &str) -> bool {
    // Remove port if present
    let host = host.split(':').next().unwrap_or(host);

    // Check for localhost
    if host == "localhost" || host == "127.0.0.1" || host == "::1" {
        return true;
    }

    // Check for private IP ranges (IPv4)
    if let Ok(ip) = host.parse::<std::net::Ipv4Addr>() {
        let octets = ip.octets();
        // 10.0.0.0/8
        if octets[0] == 10 {
            return true;
        }
        // 172.16.0.0/12
        if octets[0] == 172 && (16..=31).contains(&octets[1]) {
            return true;
        }
        // 192.168.0.0/16
        if octets[0] == 192 && octets[1] == 168 {
            return true;
        }
        // 169.254.0.0/16 (link-local)
        if octets[0] == 169 && octets[1] == 254 {
            return true;
        }
    }

    // Check for private IPv6 ranges
    if let Ok(ip) = host.parse::<std::net::Ipv6Addr>() {
        // ::1 (loopback)
        if ip == std::net::Ipv6Addr::LOCALHOST {
            return true;
        }
        // fe80::/10 (link-local)
        if (ip.segments()[0] & 0xffc0) == 0xfe80 {
            return true;
        }
        // fc00::/7 (unique local)
        if (ip.segments()[0] & 0xfe00) == 0xfc00 {
            return true;
        }
    }

    false
}

pub fn router() -> Router<()> {
    Router::new().route("/api/v2/images/proxy", get(image_proxy))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        body::Body,
        http::{Request, StatusCode},
    };
    use tower::ServiceExt;

    #[tokio::test]
    async fn rejects_non_https() {
        let app = router();
        let response = app
            .oneshot(
                Request::builder()
                    .uri("/api/v2/images/proxy?url=http://example.com/image.jpg")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn rejects_localhost() {
        let app = router();
        let response = app
            .oneshot(
                Request::builder()
                    .uri("/api/v2/images/proxy?url=https://localhost/image.jpg")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn rejects_private_ips() {
        for url in [
            "https://10.0.0.1/image.jpg",
            "https://192.168.1.1/image.jpg",
            "https://172.16.0.1/image.jpg",
            "https://169.254.1.1/image.jpg",
        ] {
            let app = router();
            let response = app
                .oneshot(
                    Request::builder()
                        .uri(format!("/api/v2/images/proxy?url={}", url))
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::BAD_REQUEST, "url: {}", url);
        }
    }

    #[tokio::test]
    async fn accepts_valid_public_url() {
        let app = router();
        // This will fail to connect but should not be rejected by validation
        let response = app
            .oneshot(
                Request::builder()
                    .uri("/api/v2/images/proxy?url=https://example.com/image.jpg")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        // Should get BAD_GATEWAY (connection failed) not BAD_REQUEST (validation failed)
        assert_eq!(response.status(), StatusCode::BAD_GATEWAY);
    }
}
