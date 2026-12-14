//! Route registration for the `custom_cbl` family.
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`) live
//! together so adding or changing a route touches only this file; no shared
//! registry is edited.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        .merge(custom_cbl::contract_routes().split_for_parts().0)
        .route(
            "/api/v2/reading-lists/{list_id}/reading-plans/{plan_id}/applications",
            post(custom_cbl::apply_custom_cbl),
        )
}

pub fn ingress<D, T>(router: Router, native_dispatch: D) -> Router
where
    D: axum::handler::Handler<T, ()> + Clone + Send + Sync + 'static,
    T: 'static,
{
    router
        .route(
            "/api/v2/reading-lists/issue-candidates",
            get(native_dispatch.clone()),
        )
        .route(
            "/api/v2/reading-lists/{list_id}/export",
            get(native_dispatch.clone()),
        )
        .route(
            "/api/v2/reading-lists/{list_id}/reading-plans/{plan_id}/applications",
            post(native_dispatch.clone()),
        )
        .route(
            "/api/v2/reading-lists/{list_id}/overlap-decisions",
            get(native_dispatch.clone()),
        )
        .route(
            "/api/v2/reading-lists/{list_id}/overlap-decisions",
            put(native_dispatch.clone()),
        )
        .route(
            "/api/v2/reading-lists/{list_id}/overlap-decisions/{decision_id}",
            delete(native_dispatch.clone()),
        )
}
