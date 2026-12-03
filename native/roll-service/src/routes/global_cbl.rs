//! Route registration for the global CBL definition family (#6202).
//!
//! Inner routes and matching Vercel ingress routes live together, so adding a
//! definition operation touches only this file and its route fragment.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        .route(
            "/api/v2/cbl/definitions",
            get(global_cbl_api::list_definitions_handler),
        )
        .route(
            "/api/v2/cbl/definitions/{definition_key}",
            get(global_cbl_api::get_definition_handler)
                .patch(global_cbl_api::edit_definition_handler),
        )
        .route(
            "/api/v2/cbl/definitions/{definition_key}/adoption",
            post(global_cbl_api::adopt_definition_handler)
                .delete(global_cbl_api::remove_adoption_handler),
        )
        .route(
            "/api/v2/cbl/definitions/{definition_key}/reconciliation",
            get(global_cbl_api::reconciliation_handler),
        )
}

pub fn ingress<D, T>(router: Router, native_dispatch: D) -> Router
where
    D: axum::handler::Handler<T, ()> + Clone + Send + Sync + 'static,
    T: 'static,
{
    router
        .route(
            "/api/v2/cbl/definitions",
            get(native_dispatch.clone()),
        )
        .route(
            "/api/v2/cbl/definitions/{definition_key}",
            get(native_dispatch.clone()).patch(native_dispatch.clone()),
        )
        .route(
            "/api/v2/cbl/definitions/{definition_key}/adoption",
            post(native_dispatch.clone()).delete(native_dispatch.clone()),
        )
        .route(
            "/api/v2/cbl/definitions/{definition_key}/reconciliation",
            get(native_dispatch),
        )
}
