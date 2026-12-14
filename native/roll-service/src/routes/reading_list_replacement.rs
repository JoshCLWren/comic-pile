//! Route registration for the `reading_list_replacement` family.
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`) live
//! together so adding or changing a route touches only this file; no shared
//! registry is edited.

use crate::*;
use utoipa::OpenApi;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        // #4026: explicit-target, source-aware replacement with a reversible
        // list-only snapshot. Custom-method spellings follow AIP-136; the
        // existing `reading-lists` collection spelling is retained for callers.
        .route(
            "/api/v2/reading-lists/{list_id}/replacements:preview",
            post(reading_list_replacement::preview_replacement),
        )
        .route(
            "/api/v2/reading-lists/{list_id}/replacements",
            post(reading_list_replacement::commit_replacement),
        )
        .route(
            "/api/v2/reading-lists/{list_id}/replacements:undo",
            post(reading_list_replacement::undo_replacement),
        )
        // #6436: latest reversible snapshot lookup so editors can offer Undo
        // after a reload/cache eviction without guessing server state.
        .route(
            "/api/v2/reading-lists/{list_id}/replacement-snapshots/latest",
            get(reading_list_replacement_snapshot::get_latest_replacement_snapshot),
        )
}

pub fn ingress<D, T>(router: Router, native_dispatch: D) -> Router
where
    D: axum::handler::Handler<T, ()> + Clone + Send + Sync + 'static,
    T: 'static,
{
    router
        // #4026: the explicit-target replacement operations must be registered
        // here too. Without these entries Vercel's catch-all returns the bare
        // Rust JSON 404 before the inner handler ever runs.
        .route(
            "/api/v2/reading-lists/{list_id}/replacements:preview",
            post(native_dispatch.clone()),
        )
        .route(
            "/api/v2/reading-lists/{list_id}/replacements",
            post(native_dispatch.clone()),
        )
        .route(
            "/api/v2/reading-lists/{list_id}/replacements:undo",
            post(native_dispatch.clone()),
        )
        // #6436: latest reversible snapshot lookup.
        .route(
            "/api/v2/reading-lists/{list_id}/replacement-snapshots/latest",
            get(native_dispatch.clone()),
        )
}

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    let mut doc = crate::reading_list_replacement::ReadingListReplacementApi::openapi();
    doc = doc.merge_from(
        crate::reading_list_replacement_snapshot::ReadingListReplacementSnapshotApi::openapi(),
    );
    doc
}
