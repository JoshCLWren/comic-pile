//! Route registration for the `activity` family.
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`) live
//! together so adding or changing a route touches only this file; no shared
//! registry is edited.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router.merge(activity::contract_routes().split_for_parts().0)
}

pub fn ingress<D, T>(router: Router, native_dispatch: D) -> Router
where
    D: axum::handler::Handler<T, ()> + Clone + Send + Sync + 'static,
    T: 'static,
{
    router.route("/api/v2/activity", get(native_dispatch.clone()))
}

#[derive(utoipa::OpenApi)]
#[openapi(components(schemas(crate::activity::ActivityTypeFilter,)))]
struct ActivityDoc;

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    crate::activity::contract_routes()
        .into_openapi()
        .merge_from(<ActivityDoc as utoipa::OpenApi>::openapi())
}
