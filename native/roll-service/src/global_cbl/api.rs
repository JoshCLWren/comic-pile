//! Request/response DTOs and OpenAPI documentation for global CBL definitions.
//!
//! All types are shared between the mounted handlers and the generated v2
//! contract, so the wire shape stays in one place. Each documentation function
//! is empty by design: `#[utoipa::path]` carries the operation declaration and
//! openapi.rs registers these functions in the canonical contract.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// One shared CBL definition in the discovery list.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct GlobalCblDefinitionListItem {
    pub id: i32,
    pub definition_key: String,
    pub name: String,
    pub description: Option<String>,
    pub mode: String,
    /// Whether the definition is backed by a public CBL source list.
    pub source_backed: bool,
    pub source_name: Option<String>,
    pub updated_at: String,
    /// Whether the calling reader has already adopted this definition.
    pub adopted_by_me: bool,
}

/// Full detail of one shared CBL definition, including its authored entries.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct GlobalCblDefinitionDetail {
    pub id: i32,
    pub definition_key: String,
    pub name: String,
    pub description: Option<String>,
    pub mode: String,
    pub authority_user_id: i32,
    /// The caller's adoption of this definition, if any.
    pub my_adoption: Option<GlobalCblAdoptionView>,
    /// Canonical revision stamp used for optimistic-concurrency edits.
    pub revision: String,
    pub entries: Vec<GlobalCblDefinitionEntry>,
    #[serde(default)]
    pub source_links: Vec<GlobalCblDefinitionSourceLink>,
}

/// One authored entry of a shared definition.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct GlobalCblDefinitionEntry {
    pub position: i32,
    pub issue_id: Option<i32>,
    /// Canonical comic reference when the entry maps to a known issue identity.
    pub external_issue_identity_id: Option<i32>,
    pub series_name: Option<String>,
    pub issue_number: Option<String>,
    pub is_checkpoint: bool,
    pub checkpoint_target_issue_ids: Vec<i32>,
    pub gate: String,
    /// Whether the entry resolved to a known issue (false = unresolved reference).
    pub resolved: bool,
}

/// One source link tying a definition to a public CBL source list.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct GlobalCblDefinitionSourceLink {
    pub cbl_source_list_id: i32,
    pub source_revision_sha: String,
    pub source_content_hash: String,
}

/// A reader's adoption of a shared definition.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct GlobalCblAdoptionView {
    pub id: i32,
    pub custom_cbl_list_id: i32,
    pub adopted_at: String,
}

/// The reader's personal participation projection produced by an adoption.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct GlobalCblParticipationView {
    pub definition_id: i32,
    pub adoption_id: i32,
    pub custom_cbl_list_id: i32,
    /// Definition entries mapped to the reader's issues.
    pub mapped_entry_count: i32,
    /// Unresolved definition entries recorded as durable reader-specific
    /// pending references.
    pub unresolved_count: i32,
}

/// `POST /api/v2/globalCblDefinitions/{definition_id}/adoptions`
///
/// The request carries no fields: the participation list always takes the
/// authored definition name, description and mode so later definition edits can
/// propagate them consistently.
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct AdoptGlobalCblDefinitionRequest {}

/// `POST /api/v2/globalCblDefinitions/{definition_id}/adoptions` response.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct AdoptGlobalCblDefinitionResponse {
    pub definition_id: i32,
    pub adoption: GlobalCblAdoptionView,
    pub participation: GlobalCblParticipationView,
}

/// `DELETE /api/v2/global-cbl-definitions/{definition_id}/adoptions` response.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct RemoveGlobalCblAdoptionResponse {
    pub definition_id: i32,
    pub removed: bool,
}

/// `PATCH /api/v2/global-cbl-definitions/{definition_id}` request.
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct EditGlobalCblDefinitionRequest {
    pub name: Option<String>,
    pub description: Option<String>,
    pub mode: Option<String>,
    /// Expected `revision` (`updated_at`) the caller last observed. Stale or
    /// missing revisions are rejected with 409.
    pub expected_revision: Option<String>,
}

/// `PATCH /api/v2/global-cbl-definitions/{definition_id}` response.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct EditGlobalCblDefinitionResponse {
    pub id: i32,
    pub name: String,
    pub description: Option<String>,
    pub mode: String,
    pub revision: String,
}

/// `GET /api/v2/global-cbl-definitions`
#[utoipa::path(
    get,
    path = "/api/v2/global-cbl-definitions",
    tag = "global-cbl",
    responses(
        (status = 200, description = "Shared CBL definitions visible to the reader, each annotated with the caller's adoption status", body = Vec<GlobalCblDefinitionListItem>),
        (status = 401, description = "Not authenticated"),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
pub fn list_global_cbl_definitions_documentation() {}

/// `GET /api/v2/global-cbl-definitions/{definition_id}`
#[utoipa::path(
    get,
    path = "/api/v2/global-cbl-definitions/{definition_id}",
    tag = "global-cbl",
    params(("definition_id" = i32, Path, description = "Shared CBL definition identifier")),
    responses(
        (status = 200, description = "Full detail of one shared CBL definition", body = GlobalCblDefinitionDetail),
        (status = 401, description = "Not authenticated"),
        (status = 404, description = "Definition not found"),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
pub fn get_global_cbl_definition_documentation() {}

/// `POST /api/v2/global-cbl-definitions/{definition_id}/adoptions`
#[utoipa::path(
    post,
    path = "/api/v2/global-cbl-definitions/{definition_id}/adoptions",
    tag = "global-cbl",
    params(("definition_id" = i32, Path, description = "Shared CBL definition identifier")),
    request_body = AdoptGlobalCblDefinitionRequest,
    responses(
        (status = 201, description = "Definition adopted and participation projected", body = AdoptGlobalCblDefinitionResponse),
        (status = 401, description = "Not authenticated"),
        (status = 404, description = "Definition not found"),
        (status = 409, description = "Reader already adopted this definition"),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
pub fn adopt_global_cbl_definition_documentation() {}

/// `DELETE /api/v2/global-cbl-definitions/{definition_id}/adoptions`
#[utoipa::path(
    delete,
    path = "/api/v2/global-cbl-definitions/{definition_id}/adoptions",
    tag = "global-cbl",
    params(("definition_id" = i32, Path, description = "Shared CBL definition identifier")),
    responses(
        (status = 200, description = "Reader's own adoption removed", body = RemoveGlobalCblAdoptionResponse),
        (status = 401, description = "Not authenticated"),
        (status = 404, description = "Definition or adoption not found"),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
pub fn remove_global_cbl_adoption_documentation() {}

/// `PATCH /api/v2/global-cbl-definitions/{definition_id}`
#[utoipa::path(
    patch,
    path = "/api/v2/global-cbl-definitions/{definition_id}",
    tag = "global-cbl",
    params(("definition_id" = i32, Path, description = "Shared CBL definition identifier")),
    request_body = EditGlobalCblDefinitionRequest,
    responses(
        (status = 200, description = "Authored fields propagated; every adopter's personal skipped and overlap state preserved", body = EditGlobalCblDefinitionResponse),
        (status = 401, description = "Not authenticated"),
        (status = 403, description = "Only the definition author may edit"),
        (status = 404, description = "Definition not found"),
        (status = 409, description = "Stale expected revision"),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
pub fn edit_global_cbl_definition_documentation() {}
