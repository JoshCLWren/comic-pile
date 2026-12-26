//! OpenAPI document for the canonical v2 CBL source catalog (#5712).
//!
//! The read and compare operations publish from their served handlers through
//! `cbl_sources_v2::contract_routes` (#6760). This module keeps only the two
//! colon-action contract entries served by the shared `{source_id}` dispatcher,
//! which cannot mount as its own Axum route, plus the shared component schemas.

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(
        crate::cbl_sources_v2::plan_cbl_source_adoption_documentation,
        crate::cbl_sources_v2::preview_cbl_source_reading_graph_documentation,
    ),
    components(schemas(
        crate::cbl_sources_v2::ListCblSourcesResponse,
        crate::cbl_sources_v2::ListCblOccurrencesResponse,
        crate::cbl_sources_v2::CBLCatalogListItem,
        crate::cbl_catalog_preview::CBLPreviewCover,
        crate::cbl_sources_v2::CBLSourceFolder,
        crate::cbl_sources_v2::CBLBreadcrumb,
        crate::issue_identity::CblSourceListDetail,
        crate::issue_identity::CblComicvineOccurrence,
        crate::issue_identity::CblSourceComparisonRequest,
        crate::issue_identity::CblSourceComparisonMatch,
        crate::issue_identity::CblSourceComparisonResponse,
        crate::issue_identity::CblAdoptionPreviewResponse,
        crate::issue_identity::CblAdoptionPlanRequest,
        crate::issue_identity_cbl_reading_graph_preview::ReadingGraphPreview,
        crate::issue_identity_cbl_reading_graph_preview::ReadingGraphPreviewRequest,
    ))
)]
pub struct CblSourcesApi;
