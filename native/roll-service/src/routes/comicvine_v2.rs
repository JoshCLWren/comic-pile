//! Route registration for the `comicvine_v2` family.
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry (`api/native_api.rs`) delegates
//! `/api/*` requests directly to the inner router built from `mount_all`
//! (#6754); there is no second ingress registry to keep in sync.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    // Canonical native v2 ComicVine routes (#4835), mounted from their
    // annotated handlers (#6761).
    router.merge(comicvine_v2::contract_routes().split_for_parts().0)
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
