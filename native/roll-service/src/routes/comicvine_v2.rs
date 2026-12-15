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

#[derive(utoipa::OpenApi)]
#[openapi(components(schemas(
    crate::comicvine_v2::ComicVineSeriesResult,
    crate::comicvine_v2::ComicVineSeriesSearchResponse,
    crate::comicvine_v2::ComicVineResolvedIssue,
    crate::comicvine_v2::ComicVineIssueCandidate,
    crate::comicvine_v2::ComicVineResolveResponse,
    crate::comicvine_v2::ComicVineSeriesIssuesResponse,
    crate::comicvine_v2::ImportSeriesRequest,
    crate::comicvine_v2::ImportSeriesIssueResult,
    crate::comicvine_v2::ImportSeriesResponse,
    crate::comicvine_v2::ImportIssueRequest,
    crate::comicvine_v2::ImportIssueResponse,
    crate::comicvine_v2::MetadataRefreshResponse,
    crate::comicvine_v2::ConfirmIdentityRequest,
    crate::comicvine_v2::ReplaceIdentityRequest,
    crate::comicvine_v2::MetadataCorrectionRequest,
    crate::comicvine_v2::MetadataCorrectionRevertRequest,
    crate::comicvine_v2::IssueIdentityMapping,
    crate::comicvine_v2::IssueIdentityResponse,
    crate::comicvine_v2::CanonicalCorrection,
    crate::comicvine_v2::MetadataCorrectionsResponse,
)))]
struct ComicvineV2Doc;

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    let mut doc = crate::comicvine_v2::contract_routes().into_openapi();
    doc = doc.merge_from(<ComicvineProviderDoc as utoipa::OpenApi>::openapi());
    doc = doc.merge_from(<ComicvineResolutionDoc as utoipa::OpenApi>::openapi());
    doc = doc.merge_from(<ComicvineV2Doc as utoipa::OpenApi>::openapi());
    doc
}
