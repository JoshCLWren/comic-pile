//! OpenAPI document for the canonical v2 CBL source catalog (#5712).

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(
        crate::cbl_sources_v2::list_cbl_sources_documentation,
        crate::cbl_sources_v2::get_cbl_source_documentation,
        crate::cbl_sources_v2::list_cbl_occurrences_documentation,
        crate::cbl_sources_v2::compare_cbl_sources_v2_documentation,
        crate::cbl_sources_v2::get_cbl_source_adoption_preview_documentation,
<<<<<<< HEAD
=======
        crate::cbl_sources_v2::plan_cbl_source_adoption_documentation,
        crate::cbl_sources_v2::preview_cbl_source_reading_graph_documentation,
>>>>>>> origin/main
    ),
    components(schemas(
        crate::cbl_sources_v2::ListCblSourcesResponse,
        crate::cbl_sources_v2::ListCblOccurrencesResponse,
        crate::cbl_sources_v2::CBLCatalogListItem,
        crate::cbl_sources_v2::CBLSourceFolder,
        crate::cbl_sources_v2::CBLBreadcrumb,
        crate::issue_identity::CblSourceListDetail,
        crate::issue_identity::CblComicvineOccurrence,
        crate::issue_identity::CblSourceComparisonRequest,
        crate::issue_identity::CblSourceComparisonMatch,
        crate::issue_identity::CblSourceComparisonResponse,
        crate::issue_identity::CblAdoptionPreviewResponse,
<<<<<<< HEAD
=======
        crate::issue_identity::CblAdoptionPlanRequest,
        crate::issue_identity_cbl_reading_graph_preview::ReadingGraphPreview,
        crate::issue_identity_cbl_reading_graph_preview::ReadingGraphPreviewRequest,
>>>>>>> origin/main
    ))
)]
pub struct CblSourcesApi;
