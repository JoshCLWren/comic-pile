//! Route registration for the `custom_cbl` family.
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry (`api/native_api.rs`) delegates
//! `/api/*` requests directly to the inner router built from `mount_all`
//! (#6754); there is no second ingress registry to keep in sync.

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
}
