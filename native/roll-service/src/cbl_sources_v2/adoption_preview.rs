//! Documentation-only adoption preview OpenAPI docs (#6503).
//!
//! Reuses `issue_identity_adoption_preview` handler logic: canonical Option E
//! evaluator, no compiled legacy graph, repeatable and mutates nothing.

use super::*;

/// Documentation-only read-only adoption preview singleton on the canonical
/// `cblSources` collection (#6503).
#[utoipa::path(
    get,
    path = "/api/v2/cblSources/{source_id}/adoptionPreview",
    tag = "cbl-sources",
    params(
        ("source_id" = i32, Path, description = "Shared catalog source list id")
    ),
    responses(
        (status = 200, description = "Adoption preview for the active CBL list", body = crate::issue_identity::CblAdoptionPreviewResponse),
        (status = 401, description = "Not authenticated"),
        (status = 404, description = "Source not found or not active"),
        (status = 422, description = "Invalid source id"),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
pub fn get_cbl_source_adoption_preview_documentation() {}
