//! Documentation-only registration for the read-only library search resource.
//!
//! The mounted handlers and their request/response types are declared in the
//! parent module; this file only publishes them into the canonical OpenAPI
//! contract so the generated native client stays aligned with the live routes.

use utoipa::OpenApi;

use super::{
    FacetGroup, FacetValue, FacetsResponse, LibrarySearchItem, LibrarySearchResponse,
    SearchFacetRef, SearchTag,
};

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(library_facets_documentation, library_search_documentation),
    components(schemas(
        FacetValue,
        FacetGroup,
        FacetsResponse,
        SearchTag,
        SearchFacetRef,
        LibrarySearchItem,
        LibrarySearchResponse,
    )),
    modifiers(&LibrarySearchSecurityAddon)
)]
pub struct LibrarySearchApi;

struct LibrarySearchSecurityAddon;
impl utoipa::Modify for LibrarySearchSecurityAddon {
    fn modify(&self, openapi: &mut utoipa::openapi::OpenApi) {
        if let Some(components) = openapi.components.as_mut() {
            components.add_security_scheme(
                "HTTPBearer",
                utoipa::openapi::security::SecurityScheme::Http(
                    utoipa::openapi::security::Http::new(
                        utoipa::openapi::security::HttpAuthScheme::Bearer,
                    ),
                ),
            );
        }
    }
}

#[utoipa::path(
    get,
    path = "/api/v2/library/facets",
    tag = "library",
    description = "Owner-scoped ComicVine metadata facets plus the viewer's editable tags, kept in separate groups.",
    params(
        ("q" = Option<String>, Query, description = "Case-insensitive literal suggestion filter over facet and tag names"),
        ("limit" = Option<i64>, Query, description = "Maximum values per group (1-50)")
    ),
    responses(
        (status = 200, description = "Owner-scoped metadata facet and tag vocabulary", body = FacetsResponse),
        (status = 400, description = "Invalid facet filter"),
        (status = 401, description = "Not authenticated"),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
pub fn library_facets_documentation() {}

#[utoipa::path(
    get,
    path = "/api/v2/library/issueMatches",
    tag = "library",
    description = "Bounded, owner-scoped library or Queue search by title, effective tags and ComicVine metadata facets.",
    params(
        ("q" = Option<String>, Query, description = "Literal case-insensitive series title or issue number search"),
        ("scope" = Option<String>, Query, description = "library (all owned issues) or queue (active queued series)"),
        ("tag" = Option<String>, Query, description = "Comma-separated effective tag ids; values in this group are OR-ed"),
        ("character" = Option<String>, Query, description = "Comma-separated ComicVine character identity ids"),
        ("team" = Option<String>, Query, description = "Comma-separated ComicVine team identity ids"),
        ("creator" = Option<String>, Query, description = "Comma-separated ComicVine creator identity ids"),
        ("story_arc" = Option<String>, Query, description = "Comma-separated ComicVine story arc identity ids"),
        ("limit" = Option<i64>, Query, description = "Maximum rows per page (1-100)"),
        ("page_token" = Option<String>, Query, description = "Opaque continuation token")
    ),
    responses(
        (status = 200, description = "Bounded owner-scoped library page", body = LibrarySearchResponse),
        (status = 400, description = "Invalid filter or page token"),
        (status = 401, description = "Not authenticated"),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
pub fn library_search_documentation() {}
