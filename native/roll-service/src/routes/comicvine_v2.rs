//! Route registration for the `comicvine_v2` family.
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`) live
//! together so adding or changing a route touches only this file; no shared
//! registry is edited.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    // Canonical native v2 ComicVine routes (#4835), mounted from their
    // annotated handlers (#6761).
    router.merge(comicvine_v2::contract_routes().split_for_parts().0)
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

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(),
    components(schemas(
        crate::comicvine_provider::MetadataHydration,
        crate::comicvine_provider::MetadataHydrationOutcome,
    ))
)]
struct ComicvineProviderDoc;

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(crate::comicvine_resolution::series_import_status_documentation,),
    components(schemas(crate::comicvine_resolution::SeriesImportStatusResponse,))
)]
struct ComicvineResolutionDoc;

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    // Handler-derived contract (#6761): the ComicVine v2 handlers own their
    // documentation, so this family registers the same contract it mounts.
    // The provider hydration schemas and the resolution import-status
    // operation are not handler-registered yet and stay as stub docs.
    let mut doc = crate::comicvine_v2::contract_routes().into_openapi();
    doc = doc.merge_from(<ComicvineProviderDoc as utoipa::OpenApi>::openapi());
    doc = doc.merge_from(<ComicvineResolutionDoc as utoipa::OpenApi>::openapi());
    doc
}
