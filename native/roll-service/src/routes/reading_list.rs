//! Route registration for the `reading_list` family.
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry (`api/native_api.rs`) delegates
//! `/api/*` requests directly to the inner router built from `mount_all`
//! (#6754); there is no second ingress registry to keep in sync.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        // #5958: the test-only backdate route is retired; no product v2
        // successor exists and no shipped caller uses it.
        .route(
            "/api/v2/reading-lists",
            get(reading_list_summary::list_reading_lists),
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
        .route(
            "/api/v2/reading-lists/{list_id}/sharedDefinition",
            get(crate::global_cbl::api::get_reading_list_shared_definition),
        )
        .route(
            "/api/v2/reading-lists/{list_id}/abandonment-previews",
            post(reading_abandonment::preview_abandonment),
        )
        .route(
            "/api/v2/reading-lists/{list_id}/abandonments",
            get(reading_abandonment::list_abandonments)
                .post(reading_abandonment::commit_abandonment),
        )
        .route(
            "/api/v2/reading-lists/{list_id}/abandonments/{operation_id}",
            delete(reading_abandonment::restore_abandonment),
        )
}
