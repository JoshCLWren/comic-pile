//! OpenAPI document for the canonical v2 CBL source catalog (#5712, #5714).

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(
        crate::cbl_sources_v2::list_cbl_sources_documentation,
        crate::cbl_sources_v2::get_cbl_source_documentation,
        crate::cbl_sources_v2::list_cbl_occurrences_documentation,
        crate::cbl_sources_v2::adoption::get_adoption_preview_documentation,
        crate::cbl_sources_v2::adoption::plan_adoption_documentation,
        crate::cbl_sources_v2::adoption::preview_reading_graph_documentation,
    ),
    components(schemas(
        crate::cbl_sources_v2::ListCblSourcesResponse,
        crate::cbl_sources_v2::ListCblOccurrencesResponse,
        crate::cbl_sources_v2::CBLCatalogListItem,
        crate::cbl_sources_v2::CBLSourceFolder,
        crate::cbl_sources_v2::CBLBreadcrumb,
        crate::issue_identity::CblSourceListDetail,
        crate::issue_identity::CblComicvineOccurrence,
        crate::issue_identity::CblAdoptionPreviewResponse,
        crate::issue_identity::CblAdoptionPlanRequest,
        crate::issue_identity_cbl_reading_graph_preview::ReadingGraphPreview,
        crate::issue_identity_cbl_reading_graph_preview::ReadingGraphPreviewRequest,
        crate::issue_identity_cbl_reading_graph_preview::ReadingGraphOverlapChoice,
        crate::issue_identity_cbl_reading_graph_preview::ReadingGraphSeriesNode,
        crate::issue_identity_cbl_reading_graph_preview::ReadingGraphBlocker,
        crate::issue_identity_cbl_reading_graph_preview::ReadingGraphIssueReference,
        crate::issue_identity_cbl_reading_graph_preview::ReadingGraphOverlap,
        crate::issue_identity_cbl_reading_graph_preview::ReadingGraphChoiceEffect,
        crate::issue_identity_cbl_reading_graph_preview::ReadingGraphCycleError,
        crate::issue_identity_cbl_reading_graph_preview::ReadingGraphSeriesReference,
    ))
)]
pub struct CblSourcesApi;
