//! OpenAPI documentation for the global CBL definition operations (#6288).

use crate::global_cbl::api::{
    GlobalCblAdoption, GlobalCblDefinitionDetail, GlobalCblDefinitionEdit,
    GlobalCblDefinitionEntry, GlobalCblDefinitionList, GlobalCblDefinitionListQuery,
    GlobalCblDefinitionSummary, GlobalCblDefinitionWrite, GlobalCblEntryWrite,
    GlobalCblParticipationApplyRequest, GlobalCblParticipationApplyResponse,
    GlobalCblUnresolvedReference, ReadingListSharedDefinition,
};

/// Canonical v2 domain contract for global CBL definition operations.
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(
        list_global_cbl_definitions_docs,
        get_global_cbl_definition_docs,
        get_reading_list_shared_definition_docs,
        edit_global_cbl_definition_docs,
        adopt_global_cbl_definition_docs,
        remove_global_cbl_adoption_docs,
        apply_global_cbl_participation_docs
    ),
    components(schemas(
        GlobalCblDefinitionListQuery,
        GlobalCblDefinitionEntry,
        GlobalCblUnresolvedReference,
        GlobalCblDefinitionSummary,
        GlobalCblDefinitionDetail,
        GlobalCblDefinitionList,
        GlobalCblEntryWrite,
        GlobalCblDefinitionWrite,
        GlobalCblAdoption,
        GlobalCblDefinitionEdit,
        GlobalCblParticipationApplyRequest,
        GlobalCblParticipationApplyResponse,
        ReadingListSharedDefinition,
    )),
    modifiers(&GlobalCblSecurityAddon)
)]
pub struct GlobalCblDefinitionsApi;

struct GlobalCblSecurityAddon;
impl utoipa::Modify for GlobalCblSecurityAddon {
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
    path = "/api/v2/globalCblDefinitions",
    tag = "globalCblDefinitions",
    description = "Discover shared global CBL definitions with the caller's adoption state, bounded and paginated.",
    params(GlobalCblDefinitionListQuery),
    responses(
        (status = 200, description = "Shared definitions", body = GlobalCblDefinitionList),
        (status = 400, description = "Invalid pagination"),
        (status = 401, description = "Not authenticated"),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
pub fn list_global_cbl_definitions_docs() {}

#[utoipa::path(
    get,
    path = "/api/v2/globalCblDefinitions/{definition_id}",
    tag = "globalCblDefinitions",
    description = "Read one shared definition with authored entries, revision state, unresolved evidence, and the caller's pending references.",
    params(("definition_id" = i32, Path, description = "Shared definition identifier")),
    responses(
        (status = 200, description = "Shared definition", body = GlobalCblDefinitionDetail),
        (status = 401, description = "Not authenticated"),
        (status = 404, description = "Definition not found"),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
pub fn get_global_cbl_definition_docs() {}

#[utoipa::path(
    get,
    path = "/api/v2/reading-lists/{list_id}/shared-definition",
    tag = "reading-lists",
    description = "Resolve the shared definition linked to one owned Reading List participation by exact list id. Returns an explicit null definition for an owned list with no adoption; another reader's list returns 404.",
    params(("list_id" = i32, Path, description = "Owned Reading List (participation) identifier")),
    responses(
        (status = 200, description = "Linked shared definition summary, or explicit null when unlinked", body = ReadingListSharedDefinition),
        (status = 401, description = "Not authenticated"),
        (status = 404, description = "Reading List not found for this reader"),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
pub fn get_reading_list_shared_definition_docs() {}

#[utoipa::path(
    patch,
    path = "/api/v2/globalCblDefinitions/{definition_id}",
    tag = "globalCblDefinitions",
    description = "Trusted authored edit by the definition authority only. Propagates authored fields to every adopter's participation while preserving personal skipped entries and overlap decisions.",
    params(("definition_id" = i32, Path, description = "Shared definition identifier")),
    request_body = GlobalCblDefinitionWrite,
    responses(
        (status = 200, description = "Edited definition", body = GlobalCblDefinitionEdit),
        (status = 400, description = "Invalid authored fields or entries"),
        (status = 401, description = "Not authenticated"),
        (status = 403, description = "Caller is not the definition authority"),
        (status = 404, description = "Definition not found"),
        (status = 409, description = "Stale expected_revision"),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
pub fn edit_global_cbl_definition_docs() {}

#[utoipa::path(
    post,
    path = "/api/v2/globalCblDefinitions/{definition_id}/adoptions",
    tag = "globalCblDefinitions",
    description = "Adopt a shared definition. Creates only the caller's participation mapped to their own issues; unresolved entries become pending references. Idempotent per caller and definition.",
    params(("definition_id" = i32, Path, description = "Shared definition identifier")),
    responses(
        (status = 201, description = "Adoption created", body = GlobalCblAdoption),
        (status = 200, description = "Already adopted; existing participation returned", body = GlobalCblAdoption),
        (status = 401, description = "Not authenticated"),
        (status = 404, description = "Definition not found"),
        (status = 409, description = "Participation would cycle the reader's graph"),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
pub fn adopt_global_cbl_definition_docs() {}

#[utoipa::path(
    delete,
    path = "/api/v2/globalCblDefinitions/{definition_id}/adoptions/{adoption_id}",
    tag = "globalCblDefinitions",
    description = "Remove only the caller's adoption. The shared definition and other readers are unchanged.",
    params(
        ("definition_id" = i32, Path, description = "Shared definition identifier"),
        ("adoption_id" = i32, Path, description = "The caller's adoption identifier")
    ),
    responses(
        (status = 204, description = "Adoption removed"),
        (status = 401, description = "Not authenticated"),
        (status = 404, description = "Definition or caller's adoption not found"),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
pub fn remove_global_cbl_adoption_docs() {}

#[utoipa::path(
    post,
    path = "/api/v2/globalCblDefinitions/{definition_id}/adoptions/{adoption_id}/readingPlans/{plan_id}/applications",
    tag = "globalCblDefinitions",
    description = "Apply the caller's participation in a shared definition to a continuity plan. The participation's issues are merged into the plan's target lane (defaulting to the first lane). Cross-lane source issues are reused in place, not duplicated. Personal skipped/overlap state on the participation is preserved. Does not compile plan-owned continuity rules.",
    params(
        ("definition_id" = i32, Path, description = "Shared definition identifier"),
        ("adoption_id" = i32, Path, description = "The caller's adoption identifier"),
        ("plan_id" = i32, Path, description = "Continuity plan identifier")
    ),
    request_body = GlobalCblParticipationApplyRequest,
    responses(
        (status = 200, description = "Participation applied to plan", body = GlobalCblParticipationApplyResponse),
        (status = 400, description = "Invalid authored fields or entries"),
        (status = 401, description = "Not authenticated"),
        (status = 404, description = "Definition, adoption, or plan not found"),
        (status = 409, description = "Stale expected_updated_at or participation would cycle the reader's graph"),
        (status = 422, description = "Validation failed (empty CBL, unknown lane, duplicate plan issue)"),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
pub fn apply_global_cbl_participation_docs() {}
