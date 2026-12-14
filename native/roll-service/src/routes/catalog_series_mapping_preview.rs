//! Route registration for the `catalog_series_mapping_preview` family.
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`) live
//! together so adding or changing a route touches only this file; no shared
//! registry is edited.

use crate::*;
use utoipa::OpenApi;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        // #5716/#5715: AIP-136 stateless collection custom methods are the
        // only live preview surfaces; #5958 retired their v1 aliases.
        .route(
            "/api/v2/seriesMappings:preview",
            post(catalog_series_mapping_preview::preview_series_mappings_v2),
        )
}

pub fn ingress<D, T>(router: Router, native_dispatch: D) -> Router
where
    D: axum::handler::Handler<T, ()> + Clone + Send + Sync + 'static,
    T: 'static,
{
    router
        // #5716: this Vercel entry owns a route table separate from the inner
        // service. Without the matching route a deployed v2 preview falls
        // through to native_not_found instead of reaching the Rust handler.
        .route(
            "/api/v2/seriesMappings:preview",
            post(native_dispatch.clone()),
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
