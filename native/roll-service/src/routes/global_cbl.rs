//! Route registration for the `global_cbl` family (#6288).
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry (`api/native_api.rs`) delegates
//! `/api/*` requests directly to the inner router built from `mount_all`
//! (#6754); there is no second ingress registry to keep in sync.

use crate::global_cbl::api as global_cbl_api;
use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        .route(
            "/api/v2/globalCblDefinitions",
            get(global_cbl_api::list_global_cbl_definitions),
        )
        .route(
            "/api/v2/globalCblDefinitions/{definition_id}",
            get(global_cbl_api::get_global_cbl_definition)
                .patch(global_cbl_api::edit_global_cbl_definition),
        )
        .route(
            "/api/v2/globalCblDefinitions/{definition_id}/reconciliation",
            get(global_cbl_api::get_global_cbl_definition_reconciliation),
        )
        .route(
            "/api/v2/globalCblDefinitions/{definition_id}/adoptions",
            post(global_cbl_api::adopt_global_cbl_definition),
        )
        .route(
            "/api/v2/globalCblDefinitions/{definition_id}/adoptions/{adoption_id}",
            delete(global_cbl_api::remove_global_cbl_adoption),
        )
        .route(
            "/api/v2/globalCblDefinitions/{definition_id}/adoptions/{adoption_id}/readingPlans/{plan_id}/applications",
            post(global_cbl_api::apply_global_cbl_participation),
        )
}
