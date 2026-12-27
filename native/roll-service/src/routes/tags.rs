//! Route registration for the `tags` family.
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry (`api/native_api.rs`) delegates
//! `/api/*` requests directly to the inner router built from `mount_all`
//! (#6754); there is no second ingress registry to keep in sync.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    let (insights, _) = tag_insights::contract_routes().split_for_parts();
    router
        .merge(tags::contract_routes().split_for_parts().0)
        .merge(insights)
}

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    // Handler-derived contract (#6764): the handlers own their documentation,
    // so this family registers the same contract it mounts.
    let mut document = crate::tags::contract_routes().into_openapi();
    document = document.merge_from(crate::tag_insights::contract_routes().into_openapi());
    document
}
