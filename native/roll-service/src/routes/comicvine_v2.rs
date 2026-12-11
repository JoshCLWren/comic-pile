//! Route registration for the `comicvine_v2` family.
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`) live
//! together so adding or changing a route touches only this file; no shared
//! registry is edited.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        // Canonical native v2 ComicVine read routes (#4835, split chunk A).
        .route(
            "/api/v2/comicvine/search/series",
            get(comicvine_v2::search_series),
        )
        .route(
            "/api/v2/comicvine/search/series/explainable",
            get(comicvine_v2::explainable_search_series),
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

pub fn ingress<D, T>(router: Router, native_dispatch: D) -> Router
where
    D: axum::handler::Handler<T, ()> + Clone + Send + Sync + 'static,
    T: 'static,
{
    router
        // #5958: the v1 import-status alias is retired; the v2 route below is
        // the only live import-status surface.
        // Canonical native v2 ComicVine read routes (#4835, split chunk A).
        .route(
            "/api/v2/comicvine/search/series",
            get(native_dispatch.clone()),
        )
        .route(
            "/api/v2/comicvine/search/series/explainable",
            get(native_dispatch.clone()),
        )
        .route("/api/v2/comicvine/resolve", get(native_dispatch.clone()))
        .route(
            "/api/v2/comicvine/series/{comicvine_volume_id}/issues",
            get(native_dispatch.clone()),
        )
        // Native v2 ComicVine routes (#4835, split chunk B).
        .route(
            "/api/v2/comicvine/issues/{issue_id}/identity",
            get(native_dispatch.clone()).delete(native_dispatch.clone()),
        )
        .route(
            "/api/v2/comicvine/issues/{issue_id}/metadata:corrections",
            get(native_dispatch.clone()),
        )
        // Native v2 ComicVine routes (#4835, split chunk C).
        .route(
            "/api/v2/comicvine/issues/{issue_id}/identity:confirm",
            post(native_dispatch.clone()),
        )
        .route(
            "/api/v2/comicvine/issues/{issue_id}/identity:replace",
            post(native_dispatch.clone()),
        )
        .route(
            "/api/v2/comicvine/issues/{issue_id}/metadata:correct",
            post(native_dispatch.clone()),
        )
        .route(
            "/api/v2/comicvine/issues/{issue_id}/metadata:revert",
            post(native_dispatch.clone()),
        )
        .route(
            "/api/v2/comicvine/issues/{issue_id}/metadata:refresh",
            post(native_dispatch.clone()),
        )
        // Native v2 ComicVine routes (#4835, split chunk D).
        .route(
            "/api/v2/comicvine/issues:import",
            post(native_dispatch.clone()),
        )
        // Native v2 ComicVine routes (#4835, split chunk E).
        .route(
            "/api/v2/comicvine/series:import",
            post(native_dispatch.clone()),
        )
        .route(
            "/api/v2/comicvine/series/{comicvine_volume_id}/import-status",
            get(native_dispatch.clone()),
        )
}
