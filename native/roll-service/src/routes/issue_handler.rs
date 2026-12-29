//! Route registration for the `issue_handler` family.
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry (`api/native_api.rs`) delegates
//! `/api/*` requests directly to the inner router built from `mount_all`
//! (#6754); there is no second ingress registry to keep in sync.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        .merge(issue_handler::contract_routes().split_for_parts().0)
        .merge(issue_on_sale_date::contract_routes().split_for_parts().0)
}

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    let mut doc = crate::issue_handler::contract_routes().into_openapi();
    doc = doc.merge_from(crate::issue_on_sale_date::contract_routes().into_openapi());
    doc
}
