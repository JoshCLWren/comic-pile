//! Route registration for the `activity` family.
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry (`api/native_api.rs`) delegates
//! `/api/*` requests directly to the inner router built from `mount_all`
//! (#6754); there is no second ingress registry to keep in sync.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router.merge(activity::contract_routes().split_for_parts().0)
}

#[derive(utoipa::OpenApi)]
#[openapi(components(schemas(crate::activity::ActivityTypeFilter,)))]
struct ActivityDoc;

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    crate::activity::contract_routes()
        .into_openapi()
        .merge_from(<ActivityDoc as utoipa::OpenApi>::openapi())
}
