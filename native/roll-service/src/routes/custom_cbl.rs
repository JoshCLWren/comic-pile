//! Route registration for the `custom_cbl` family.
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`) live
//! together so adding or changing a route touches only this file; no shared
//! registry is edited.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        .route(
            "/api/v2/reading-lists/issue-candidates",
            get(custom_cbl::search_custom_cbl_issues),
        )
        .route(
            "/api/v2/reading-lists/{list_id}/export",
            get(custom_cbl::export_custom_cbl),
        )
        .route(
            "/api/v2/reading-lists/{list_id}/reading-plans/{plan_id}/applications",
            post(custom_cbl::apply_custom_cbl),
        )
        .route(
            "/api/v2/reading-lists/{list_id}/overlap-decisions",
            get(custom_cbl::get_overlap_decisions),
        )
        .route(
            "/api/v2/reading-lists/{list_id}/overlap-decisions",
            put(custom_cbl::save_overlap_decision),
        )
        .route(
            "/api/v2/reading-lists/{list_id}/overlap-decisions/{decision_id}",
            delete(custom_cbl::delete_overlap_decision),
        )
        .route(
            "/api/v2/reading-lists/{list_id}/cblCandidates",
            get(custom_cbl::get_reading_list_cbl_candidates),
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
        .route(
            "/api/v2/reading-lists/{list_id}/cblCandidates",
            get(native_dispatch.clone()),
        )
}
