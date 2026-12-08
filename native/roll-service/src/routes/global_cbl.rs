//! Route registration for the canonical `global_cbl` family (#6288).
//!
//! Readers discover and adopt shared CBL definitions; authors edit definitions
//! with optimistic concurrency. The inner router (`mount`) and the Vercel
//! ingress allowlist (`ingress`) live together so adding a route touches only
//! this file.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        .route(
            "/api/v2/global-cbl-definitions",
            get(global_cbl::domain::list_global_cbl_definitions),
        )
        .route(
            "/api/v2/global-cbl-definitions/{definition_id}",
            get(global_cbl::domain::get_global_cbl_definition),
        )
        .route(
            "/api/v2/global-cbl-definitions/{definition_id}",
            patch(global_cbl::domain::edit_global_cbl_definition),
        )
        .route(
            "/api/v2/global-cbl-definitions/{definition_id}/adoptions",
            post(global_cbl::domain::adopt_global_cbl_definition),
        )
        .route(
            "/api/v2/global-cbl-definitions/{definition_id}/adoptions",
            delete(global_cbl::domain::remove_global_cbl_adoption),
        )
}

pub fn ingress<D, T>(router: Router, native_dispatch: D) -> Router
where
    D: axum::handler::Handler<T, ()> + Clone + Send + Sync + 'static,
    T: 'static,
{
    router
        .route(
            "/api/v2/global-cbl-definitions",
            get(native_dispatch.clone()),
        )
        .route(
            "/api/v2/global-cbl-definitions/{definition_id}",
            get(native_dispatch.clone()),
        )
        .route(
            "/api/v2/global-cbl-definitions/{definition_id}",
            patch(native_dispatch.clone()),
        )
        .route(
            "/api/v2/global-cbl-definitions/{definition_id}/adoptions",
            post(native_dispatch.clone()),
        )
        .route(
            "/api/v2/global-cbl-definitions/{definition_id}/adoptions",
            delete(native_dispatch.clone()),
        )
}
