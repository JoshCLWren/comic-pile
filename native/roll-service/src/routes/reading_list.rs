//! Route registration for the `reading_list` family (#5713).
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`) live
//! together so adding or changing a route touches only this file; no shared
//! registry is edited.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        // #5958: the test-only backdate route is retired; no product v2
        // successor exists and no shipped caller uses it.
        .route(
            "/api/v2/reading-lists",
            get(reading_list::list_reading_lists),
        )
        .route(
            "/api/v2/reading-lists",
            post(reading_list::create_reading_list),
        )
        .route(
            "/api/v2/reading-lists/memberships:check",
            post(reading_list::check_thread_memberships),
        )
        .route(
            "/api/v2/reading-lists/{list_id}",
            get(reading_list::get_reading_list),
        )
        .route(
            "/api/v2/reading-lists/{list_id}",
            put(reading_list::update_reading_list),
        )
        .route(
            "/api/v2/reading-lists/{list_id}",
            delete(reading_list::delete_reading_list),
        )
        .route(
            "/api/v2/reading-lists/{list_id}/reader",
            get(reading_list::read_reading_list),
        )
        // #5713/#6500: bounded candidates under the live reading-lists
        // resource; reuse the single handler instead of a duplicate copy.
        .route(
            "/api/v2/reading-lists/{list_id}/cblCandidates",
            get(issue_identity::find_cbl_candidates_for_reading_list),
        )
}

pub fn ingress<D, T>(router: Router, native_dispatch: D) -> Router
where
    D: axum::handler::Handler<T, ()> + Clone + Send + Sync + 'static,
    T: 'static,
{
    router
        .route("/api/v2/reading-lists", get(native_dispatch.clone()))
        .route("/api/v2/reading-lists", post(native_dispatch.clone()))
        .route(
            "/api/v2/reading-lists/memberships:check",
            post(native_dispatch.clone()),
        )
        .route(
            "/api/v2/reading-lists/{list_id}",
            get(native_dispatch.clone()),
        )
        .route(
            "/api/v2/reading-lists/{list_id}",
            delete(native_dispatch.clone()),
        )
        .route(
            "/api/v2/reading-lists/{list_id}",
            put(native_dispatch.clone()),
        )
        .route(
            "/api/v2/reading-lists/{list_id}/reader",
            get(native_dispatch.clone()),
        )
        .route(
            "/api/v2/reading-lists/{list_id}/cblCandidates",
            get(native_dispatch.clone()),
        )
}
