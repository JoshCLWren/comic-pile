//! Route registration for the `bug_reports` family.
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry (`api/native_api.rs`) delegates
//! `/api/*` requests directly to the inner router built from `mount_all`
//! (#6754); there is no second ingress registry to keep in sync.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        // #5718: canonical AIP-133 Create; the browser posts here with no
        // trailing slash and no custom-method alias. #5956 retired the
        // `/api/bug-reports/` and `/api/v1/bug-reports/` aliases.
        .route("/api/v2/bugReports", post(bug_reports_create::create_v2))
}

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    crate::bug_reports_create::bug_reports_v2_openapi()
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        body::Body,
        http::{Request, StatusCode},
    };
    use tower::ServiceExt;

    async fn post_status(router: &Router, uri: &str) -> StatusCode {
        router
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri(uri)
                    .header("content-type", "application/json")
                    .header("cookie", "csrf_token=synthetic-test-csrf")
                    .header("x-csrf-token", "synthetic-test-csrf")
                    .body(Body::from(r#"{"title":"Bug","description":"Details"}"#))
                    .unwrap(),
            )
            .await
            .unwrap()
            .status()
    }

    /// Post-#6754 the ingress delegates every `/api/*` path to the inner
    /// router, so the retired aliases (#5956) are answered by the inner
    /// router's 404 rather than by an ingress allowlist. Exercise the
    /// real ingress stack (not a stub dispatch, which would accept every
    /// delegated path): the canonical v2 Create reaches its handler and
    /// rejects the unauthenticated request before any database access,
    /// while both retired aliases answer 404. Mirrors the DB-backed
    /// `bug_report_ingress_serves_only_the_v2_create` integration test.
    #[tokio::test]
    async fn ingress_dispatches_only_the_v2_bug_report_create() {
        let config = crate::config::Config::from_lookup(|name| match name {
            "RUST_ROLL_DATABASE_URL" => Some("postgresql://localhost/unused".into()),
            "RUST_ROLL_JWT_SECRET" => Some("synthetic-secret".into()),
            _ => None,
        })
        .unwrap();
        let router = ingress::ingress_app(
            Arc::new(AppState::new(config).unwrap()),
            ingress::BuildInfo {
                revision: "test",
                compiler: "test",
                lock_sha256: "test",
                package: "comicpile-roll-service",
                version: "test",
            },
        );
        assert_eq!(
            post_status(&router, "/api/v2/bugReports").await,
            StatusCode::UNAUTHORIZED
        );
        for uri in ["/api/bug-reports/", "/api/v1/bug-reports/"] {
            assert_eq!(
                post_status(&router, uri).await,
                StatusCode::NOT_FOUND,
                "{uri}"
            );
        }
    }
}
