//! Route registration for the `reader_stats` family.
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`) live
//! together so adding or changing a route touches only this file; no shared
//! registry is edited.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router.merge(reader_stats::contract_routes().split_for_parts().0)
}

pub fn ingress<D, T>(router: Router, native_dispatch: D) -> Router
where
    D: axum::handler::Handler<T, ()> + Clone + Send + Sync + 'static,
    T: 'static,
{
    router.route("/api/v2/readerStats", get(native_dispatch.clone()))
}

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    // Handler-derived contract: the handlers own their documentation,
    // so this family registers the same contract it mounts.
    crate::reader_stats::contract_routes().into_openapi()
}
