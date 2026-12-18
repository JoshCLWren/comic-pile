//! Route registration for the `queue_exclusions` family.
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry (`api/native_api.rs`) delegates
//! `/api/*` requests directly to the inner router built from `mount_all`
//! (#6754); there is no second ingress registry to keep in sync.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        .merge(queue_exclusions::contract_routes().split_for_parts().0)
        .merge(stop_reading_series::contract_routes().split_for_parts().0)
}

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    let mut doc = crate::queue_exclusions::contract_routes().into_openapi();
    doc = doc.merge_from(crate::stop_reading_series::contract_routes().into_openapi());
    doc
}
