//! Route registration for the `bug_reports` family.
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`) live
//! together so adding or changing a route touches only this file; no shared
//! registry is edited.

use crate::*;
use utoipa::OpenApi;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        // #5718: canonical AIP-133 Create; the browser posts here with no
        // trailing slash and no custom-method alias. #5956 retired the
        // `/api/bug-reports/` and `/api/v1/bug-reports/` aliases.
        .route("/api/v2/bugReports", post(bug_reports_create::create_v2))
}

pub fn ingress<D, T>(router: Router, native_dispatch: D) -> Router
where
    D: axum::handler::Handler<T, ()> + Clone + Send + Sync + 'static,
    T: 'static,
{
    // The Vercel entry has its own route table; without this outer
    // registration a deployed POST would terminate at the Rust JSON 404.
    router.route("/api/v2/bugReports", post(native_dispatch))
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
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap()
            .status()
    }

    /// The Vercel entry has its own route table; prove the canonical v2 Create
    /// reaches `native_dispatch` and the retired aliases (#5956) do not.
    #[tokio::test]
    async fn ingress_dispatches_only_the_v2_bug_report_create() {
        let router = ingress(Router::new(), || async { StatusCode::NO_CONTENT });
        assert_eq!(
            post_status(&router, "/api/v2/bugReports").await,
            StatusCode::NO_CONTENT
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

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    let doc = crate::bug_reports_create::bug_reports_v2_openapi();
    doc
}
