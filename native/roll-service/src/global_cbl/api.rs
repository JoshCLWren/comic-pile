//! Request/response DTOs and OpenAPI documentation for global CBL definitions.
//!
//! All types are shared between the mounted handlers and the generated v2
//! contract, so the wire shape stays in one place.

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

/// `POST /api/v2/global-cbl-definitions/{definition_id}/adoptions`
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct AdoptGlobalCblDefinitionRequest {
    /// Optional personal list name for the participation copy. Defaults to the
    /// definition name.
    #[serde(default)]
    pub list_name: Option<String>,
}

/// `POST /api/v2/global-cbl-definitions/{definition_id}/adoptions` response.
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

/// OpenAPI documentation for `GET /api/v2/global-cbl-definitions`.
pub fn list_global_cbl_definitions_documentation() -> utoipa::path::Item {
    use utoipa::openapi::path::{Item, PathItem};
    let mut item = Item::default();
    item.get = Some(
        utoipo_get()
            .responses(vec![(
                "200".to_string(),
                utoipa::openapi::ResponseBuilder::new()
                    .description("List of shared CBL definitions visible to the reader")
                    .build(),
            )])
            .build(),
    );
    item
}

/// OpenAPI documentation for `GET /api/v2/global-cbl-definitions/{definition_id}`.
pub fn get_global_cbl_definition_documentation() -> utoipa::path::Item {
    use utoipa::openapi::path::{Item, PathItem};
    let mut item = Item::default();
    item.get = Some(
        utoipo_get()
            .responses(vec![(
                "200".to_string(),
                utoipa::openapi::ResponseBuilder::new()
                    .description("Full detail of one shared CBL definition")
                    .build(),
            )])
            .build(),
    );
    item
}

/// OpenAPI documentation for `POST /api/v2/global-cbl-definitions/{definition_id}/adoptions`.
pub fn adopt_global_cbl_definition_documentation() -> utoipa::path::Item {
    use utoipa::openapi::path::{Item, PathItem};
    let mut item = Item::default();
    item.post = Some(
        utoipa::openapi::path::OperationBuilder::new()
            .operation_id("adopt_global_cbl_definition")
            .request_body(
                utoipa::openapi::RequestBodyBuilder::new()
                    .content(
                        "application/json",
                        utoipa::openapi::ContentBuilder::new()
                            .schema(
                                serde_json::to_value(&AdoptGlobalCblDefinitionRequest::schema())
                                    .expect("adopt request schema"),
                            )
                            .build(),
                    )
                    .build(),
            )
            .responses(vec![(
                "201".to_string(),
                utoipa::openapi::ResponseBuilder::new()
                    .description("Definition adopted and participation projected")
                    .build(),
            )])
            .build(),
    );
    item
}

/// OpenAPI documentation for `DELETE /api/v2/global-cbl-definitions/{definition_id}/adoptions`.
pub fn remove_global_cbl_adoption_documentation() -> utoipa::path::Item {
    use utoipa::openapi::path::{Item, PathItem};
    let mut item = Item::default();
    item.delete = Some(
        utoipa::openapi::path::OperationBuilder::new()
            .operation_id("remove_global_cbl_adoption")
            .responses(vec![(
                "200".to_string(),
                utoipa::openapi::ResponseBuilder::new()
                    .description("Reader's own adoption removed")
                    .build(),
            )])
            .build(),
    );
    item
}

/// OpenAPI documentation for `PATCH /api/v2/global-cbl-definitions/{definition_id}`.
pub fn edit_global_cbl_definition_documentation() -> utoipa::path::Item {
    use utoipa::openapi::path::{Item, PathItem};
    let mut item = Item::default();
    item.patch = Some(
        utoipa::openapi::path::OperationBuilder::new()
            .operation_id("edit_global_cbl_definition")
            .request_body(
                utoipa::openapi::RequestBodyBuilder::new()
                    .content(
                        "application/json",
                        utoipa::openapi::ContentBuilder::new()
                            .schema(
                                serde_json::to_value(&EditGlobalCblDefinitionRequest::schema())
                                    .expect("edit request schema"),
                            )
                            .build(),
                    )
                    .build(),
            )
            .responses(vec![
                (
                    "200".to_string(),
                    utoipa::openapi::ResponseBuilder::new()
                        .description("Authored fields propagated; personal state preserved")
                        .build(),
                ),
                (
                    "403".to_string(),
                    utoipa::openapi::ResponseBuilder::new()
                        .description("Only the definition author may edit")
                        .build(),
                ),
                (
                    "409".to_string(),
                    utoipa::openapi::ResponseBuilder::new()
                        .description("Stale expected revision")
                        .build(),
                ),
            ])
            .build(),
    );
    item
}

fn utoipo_get() -> utoipa::openapi::path::OperationBuilder {
    utoipa::openapi::path::OperationBuilder::new()
        .tags(vec!["global-cbl".to_string()])

}

// Re-export schemas as components via the openapi aggregate instead.
// These functions exist to give each operation a stable operationId and to
// anchor the path declarations in openapi.rs. The real schemas are derived
// from the typed request/response structs registered in `canonical_openapi`.

#[allow(dead_code)]
fn _unused() {
    let _ = (list_global_cbl_definitions_documentation, get_global_cbl_definition_documentation);
    let _ = (
        adopt_global_cbl_definition_documentation,
        remove_global_cbl_adoption_documentation,
        edit_global_cbl_definition_documentation,
    );
}
