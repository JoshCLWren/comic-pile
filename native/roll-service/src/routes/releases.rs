//! Route registration for the `releases` family.
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`) live
//! together so adding or changing a route touches only this file; no shared
//! registry is edited.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        // #5958: the release-writer v1 endpoints are retired; the canonical
        // v2 releases list is the only live release read. Release writing is
        // performed by the dedicated release-writer workflow, not an alias.
        .merge(releases::contract_routes().split_for_parts().0)
}

pub fn ingress<D, T>(router: Router, native_dispatch: D) -> Router
where
    D: axum::handler::Handler<T, ()> + Clone + Send + Sync + 'static,
    T: 'static,
{
    router.route("/api/v2/releases", get(native_dispatch.clone()))
}

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    // The live public releases read is documented from its handler (#6963, via
    // `contract_routes`); the retired v1 release writers stay unpublished.
    crate::releases::contract_routes().into_openapi()
}
