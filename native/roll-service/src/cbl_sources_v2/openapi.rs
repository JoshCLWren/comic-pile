//! OpenAPI document for the canonical v2 CBL source catalog (#5712).

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(
        crate::cbl_sources_v2::list_cbl_sources_documentation,
        crate::cbl_sources_v2::get_cbl_source_documentation,
        crate::cbl_sources_v2::list_cbl_occurrences_documentation,
        // #5713: AIP-136 compare custom method on this collection.
        crate::issue_identity::compare_cbl_sources_v2_documentation,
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
    ))
)]
pub struct CblSourcesApi;
