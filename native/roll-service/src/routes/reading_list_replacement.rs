//! Route registration for the `reading_list_replacement` family.
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`) live
//! together so adding or changing a route touches only this file; no shared
//! registry is edited.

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
        // #6333: durable lookup of the one still-valid Undo token so the
        // affordance survives leaving the editor or a full page reload.
        .route(
            "/api/v2/reading-lists/{list_id}/replacement-snapshots/latest",
            get(crate::reading_list_replacement_snapshot::latest_replacement_snapshot),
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
        .route(
            "/api/v2/reading-lists/{list_id}/replacement-snapshots/latest",
            get(native_dispatch.clone()),
        )
}
