//! Route registration for the `comicvine_issue` family.
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`) live
//! together so adding or changing a route touches only this file; no shared
//! registry is edited.

use crate::*;
use utoipa::OpenApi;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router.route(
        "/api/v2/issues/{issue_id}/comicvine",
        get(comicvine_issue::issue_intelligence),
    )
}

pub fn ingress<D, T>(router: Router, native_dispatch: D) -> Router
where
    D: axum::handler::Handler<T, ()> + Clone + Send + Sync + 'static,
    T: 'static,
{
    router.route(
        "/api/v2/issues/{issue_id}/comicvine",
        get(native_dispatch.clone()),
    )
}

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    let doc = crate::comicvine_issue::ComicVineIssueApi::openapi();
    doc
}
