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
struct ActivitySchemas;

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    // Handler-derived contract (#6764): the handlers own their documentation,
    // so this family registers the same contract it mounts. The query-param
    // enum is referenced by the handler annotation but not emitted by it, so
    // the family registers its schema alongside.
    crate::activity::contract_routes()
        .into_openapi()
        .merge_from(<ActivitySchemas as utoipa::OpenApi>::openapi())
}
