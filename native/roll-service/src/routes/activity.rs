//! Route registration for the `activity` family.
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`) live
//! together so adding or changing a route touches only this file; no shared
//! registry is edited.

use crate::*;
use utoipa::OpenApi;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router.route("/api/v2/activity", get(activity::list_activity))
}

pub fn ingress<D, T>(router: Router, native_dispatch: D) -> Router
where
    D: axum::handler::Handler<T, ()> + Clone + Send + Sync + 'static,
    T: 'static,
{
    router.route("/api/v2/activity", get(native_dispatch.clone()))
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(crate::activity::list_activity_documentation,),
    components(schemas(crate::activity::ActivityTypeFilter,))
)]
struct ActivityDoc;

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    <ActivityDoc as utoipa::OpenApi>::openapi()
}
