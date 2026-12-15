//! Route registration for the `reading_list_replacement` family.
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry (`api/native_api.rs`) delegates
//! `/api/*` requests directly to the inner router built from `mount_all`
//! (#6754); there is no second ingress registry to keep in sync.

use crate::*;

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

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    use utoipa::OpenApi;
    let mut doc = crate::reading_list_replacement::ReadingListReplacementApi::openapi();
    doc = doc.merge_from(
        crate::reading_list_replacement_snapshot::ReadingListReplacementSnapshotApi::openapi(),
    );
    doc
}
