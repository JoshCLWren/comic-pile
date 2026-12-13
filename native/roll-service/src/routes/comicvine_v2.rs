//! Route registration for the `comicvine_v2` family.
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry (`api/native_api.rs`) delegates
//! `/api/*` requests directly to the inner router built from `mount_all`
//! (#6754); there is no second ingress registry to keep in sync.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        // Canonical native v2 ComicVine read routes (#4835, split chunk A).
        .route(
            "/api/v2/comicvine/search/series",
            get(comicvine_v2::search_series),
        )
        .route(
            "/api/v2/comicvine/resolve",
            get(comicvine_v2::resolve_input),
        )
        .route(
            "/api/v2/comicvine/series/{comicvine_volume_id}/issues",
            get(comicvine_v2::series_issues),
        )
        // Native v2 ComicVine routes (#4835, split chunk B).
        .route(
            "/api/v2/comicvine/issues/{issue_id}/identity",
            get(comicvine_v2::get_issue_identity).delete(comicvine_v2::remove_identity),
        )
        .route(
            "/api/v2/comicvine/issues/{issue_id}/metadata:corrections",
            get(comicvine_v2::list_corrections),
        )
        // Native v2 ComicVine routes (#4835, split chunk C).
        .route(
            "/api/v2/comicvine/issues/{issue_id}/identity:confirm",
            post(comicvine_v2::confirm_identity),
        )
        .route(
            "/api/v2/comicvine/issues/{issue_id}/identity:replace",
            post(comicvine_v2::replace_identity),
        )
        .route(
            "/api/v2/comicvine/issues/{issue_id}/metadata:correct",
            post(comicvine_v2::apply_correction),
        )
        .route(
            "/api/v2/comicvine/issues/{issue_id}/metadata:revert",
            post(comicvine_v2::revert_correction),
        )
        .route(
            "/api/v2/comicvine/issues/{issue_id}/metadata:refresh",
            post(comicvine_v2::refresh_metadata),
        )
        // Native v2 ComicVine routes (#4835, split chunk D).
        .route(
            "/api/v2/comicvine/issues:import",
            post(comicvine_v2::import_issue),
        )
        // Native v2 ComicVine routes (#4835, split chunk E).
        .route(
            "/api/v2/comicvine/series:import",
            post(comicvine_v2::import_series),
        )
        .route(
            "/api/v2/comicvine/series/{comicvine_volume_id}/import-status",
            get(comicvine_v2::series_import_status),
        )
}
