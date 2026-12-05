//! Route registration for the `bug_reports` family.
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`) live
//! together so adding or changing a route touches only this file; no shared
//! registry is edited.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        .route("/api/bug-reports/", post(bug_reports_create::create))
        .route("/api/v1/bug-reports/", post(bug_reports_create::create))
        // #5718: canonical AIP-133 Create; the browser posts here with no
        // trailing slash and no custom-method alias. The v1/unversioned
        // handlers above stay mounted until production proof retires them.
        .route("/api/v2/bugReports", post(bug_reports_create::create_v2))
}

pub fn ingress<D, T>(router: Router, native_dispatch: D) -> Router
where
    D: axum::handler::Handler<T, ()> + Clone + Send + Sync + 'static,
    T: 'static,
{
    router
        .route("/api/bug-reports/", post(native_dispatch.clone()))
        .route("/api/v1/bug-reports/", post(native_dispatch.clone()))
        // The Vercel entry has its own route table; without this outer
        // registration a deployed POST would terminate at the Rust JSON 404.
        .route("/api/v2/bugReports", post(native_dispatch))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        body::Body,
        http::{Request, StatusCode},
    };
    use tower::ServiceExt;

    /// The Vercel entry has its own route table; prove every bug-report path,
    /// including the canonical v2 Create, reaches `native_dispatch` instead of
    /// the Rust JSON 404.
    #[tokio::test]
    async fn ingress_dispatches_every_bug_report_path() {
        let router = ingress(Router::new(), || async { StatusCode::NO_CONTENT });
        for uri in [
            "/api/bug-reports/",
            "/api/v1/bug-reports/",
            "/api/v2/bugReports",
        ] {
            let response = router
                .clone()
                .oneshot(
                    Request::builder()
                        .method("POST")
                        .uri(uri)
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::NO_CONTENT, "{uri}");
        }
    }
}
