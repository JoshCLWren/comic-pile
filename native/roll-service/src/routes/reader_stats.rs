//! Route registration for the `reader_stats` family.
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`) live
//! together so adding or changing a route touches only this file; no shared
//! registry is edited.

use crate::*;
use utoipa::OpenApi;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router.route("/api/v2/readerStats", get(reader_stats::reader_stats))
}

pub fn ingress<D, T>(router: Router, native_dispatch: D) -> Router
where
    D: axum::handler::Handler<T, ()> + Clone + Send + Sync + 'static,
    T: 'static,
{
    router.route("/api/v2/readerStats", get(native_dispatch.clone()))
}

#[derive(utoipa::OpenApi)]
#[openapi(paths(crate::reader_stats::reader_stats_documentation,))]
struct ReaderStatsDoc;

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    <ReaderStatsDoc as utoipa::OpenApi>::openapi()
}
