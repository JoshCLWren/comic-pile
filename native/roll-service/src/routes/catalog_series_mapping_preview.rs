//! Route registration for the `catalog_series_mapping_preview` family.
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry (`api/native_api.rs`) delegates
//! `/api/*` requests directly to the inner router built from `mount_all`
//! (#6754); there is no second ingress registry to keep in sync.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        // #5716/#5715: AIP-136 stateless collection custom methods are the
        // only live preview surfaces; #5958 retired their v1 aliases.
        .route(
            "/api/v2/seriesMappings:preview",
            post(catalog_series_mapping_preview::preview_series_mappings_v2),
        )
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(crate::catalog_series_mapping_preview::preview_series_mappings_v2_documentation,),
    components(schemas(
        crate::catalog_series_mapping_preview::SeriesMappingPreviewRequest,
        crate::catalog_series_mapping_preview::SeriesMappingPreviewResponse,
        crate::catalog_series_mapping_preview::SeriesMappingPreviewRow,
        crate::catalog_series_mapping_preview::SeriesMappingPreviewScope,
        crate::catalog_series_mapping_preview::SeriesMappingPreviewCounts,
        crate::catalog_series_mapping_preview::SeriesMappingPreviewProviderSeries,
    ))
)]
struct CatalogSeriesMappingPreviewDoc;

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    <CatalogSeriesMappingPreviewDoc as utoipa::OpenApi>::openapi()
}
