//! Route registration for the `bug_reports` family.
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`) live
//! together so adding or changing a route touches only this file; no shared
//! registry is edited.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        .route("/api/bug-reports/", post(bug_reports::create))
        .route("/api/v1/bug-reports/", post(bug_reports::create))
}

pub fn ingress<D, T>(router: Router, native_dispatch: D) -> Router
where
    D: axum::handler::Handler<T, ()> + Clone + Send + Sync + 'static,
    T: 'static,
{
    router
        .route("/api/bug-reports/", post(native_dispatch.clone()))
        .route("/api/v1/bug-reports/", post(native_dispatch.clone()))
}
