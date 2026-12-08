//! HTTP handlers and wire types for global CBL definitions (#6288).
//!
//! Handlers only decode/validate transport input and serialize results;
//! all rules and transactions live in `domain` and `participation`.

use crate::{
    auth::AuthenticatedUser,
    global_cbl::{
        domain::{self, AuthoredEntryWrite, DefinitionDetailRecord, DefinitionSummaryRecord},
        participation,
    },
    reading_list::ReadingList,
    ApiError, AppState,
};
use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    Json,
};
use base64::Engine;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

const MAX_PAGE_SIZE: i32 = 50;
const DEFAULT_PAGE_SIZE: i32 = 20;

fn deserialize_optional_string<'de, D>(deserializer: D) -> Result<Option<Option<String>>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(Some(Option::<String>::deserialize(deserializer)?))
}

/// One bounded page of query parameters for definition discovery.
#[derive(Debug, Deserialize, utoipa::IntoParams, utoipa::ToSchema)]
#[into_params(parameter_in = Query)]
pub struct GlobalCblDefinitionListQuery {
    /// Definitions per page, 1..=50. Defaults to 20.
    #[serde(default)]
    pub page_size: Option<i32>,
    /// Opaque offset token returned as `next_page_token`.
    #[serde(default)]
    pub page_token: Option<String>,
}

/// One ordered canonical comic reference inside a shared definition.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct GlobalCblDefinitionEntry {
    pub id: i32,
    pub position: i32,
    pub issue_id: Option<i32>,
    pub external_issue_identity_id: Option<i32>,
    pub is_checkpoint: bool,
    pub checkpoint_target_issue_ids: Vec<i32>,
    pub gate: String,
}

/// Durable evidence for a comic reference that is not resolved yet.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct GlobalCblUnresolvedReference {
    pub id: i32,
    pub definition_id: i32,
    pub custom_cbl_list_id: Option<i32>,
    pub position: i32,
    pub external_issue_identity_id: Option<i32>,
    pub external_series_identity_id: Option<i32>,
    pub series_name: Option<String>,
    pub issue_number: Option<String>,
    pub volume_year: Option<i32>,
    pub publication_year: Option<i32>,
    pub evidence: serde_json::Value,
}

/// Shared definition summary plus the caller's adoption state.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct GlobalCblDefinitionSummary {
    pub id: i32,
    pub definition_key: String,
    pub name: String,
    pub description: Option<String>,
    pub mode: String,
    pub authority_user_id: i32,
    /// True when the caller is the trusted definition authority.
    pub is_authority: bool,
    pub authority_custom_cbl_list_id: Option<i32>,
    pub source_cbl_source_list_id: Option<i32>,
    pub source_revision_sha: Option<String>,
    pub source_content_hash: Option<String>,
    /// Revision token to echo as `expected_revision` on edit.
    pub revision: String,
    pub created_at: String,
    pub updated_at: String,
    pub entry_count: i32,
    pub adopter_count: i32,
    /// The caller's adoption id, when they have adopted this definition.
    pub my_adoption_id: Option<i32>,
    pub my_custom_cbl_list_id: Option<i32>,
    pub my_resolved_entry_count: i32,
    pub my_unresolved_reference_count: i32,
}

/// Shared definition with authored entries and unresolved evidence.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct GlobalCblDefinitionDetail {
    pub id: i32,
    pub definition_key: String,
    pub name: String,
    pub description: Option<String>,
    pub mode: String,
    pub authority_user_id: i32,
    pub is_authority: bool,
    pub authority_custom_cbl_list_id: Option<i32>,
    pub source_cbl_source_list_id: Option<i32>,
    pub source_revision_sha: Option<String>,
    pub source_content_hash: Option<String>,
    pub revision: String,
    pub created_at: String,
    pub updated_at: String,
    pub entry_count: i32,
    pub adopter_count: i32,
    pub my_adoption_id: Option<i32>,
    pub my_custom_cbl_list_id: Option<i32>,
    pub my_resolved_entry_count: i32,
    pub my_unresolved_reference_count: i32,
    pub entries: Vec<GlobalCblDefinitionEntry>,
    /// Shared definition-level unresolved evidence.
    pub unresolved_references: Vec<GlobalCblUnresolvedReference>,
    /// The caller's own pending references from their participation.
    pub my_unresolved_references: Vec<GlobalCblUnresolvedReference>,
    /// Execution decision record: fields a trusted edit propagates.
    pub authored_fields: Vec<String>,
    /// Execution decision record: personal fields propagation preserves.
    pub personal_fields: Vec<String>,
}

/// One bounded page of shared definitions.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct GlobalCblDefinitionList {
    pub definitions: Vec<GlobalCblDefinitionSummary>,
    pub next_page_token: Option<String>,
}

/// One authored entry in a trusted definition edit.
#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct GlobalCblEntryWrite {
    #[serde(default)]
    pub external_issue_identity_id: Option<i32>,
    #[serde(default)]
    pub issue_id: Option<i32>,
    #[serde(default)]
    pub is_checkpoint: bool,
    #[serde(default)]
    pub checkpoint_target_issue_ids: Vec<i32>,
    /// `none` (default), `hold`, or `after_previous`.
    #[serde(default)]
    pub gate: Option<String>,
}

/// Trusted authored edit. Only the definition authority may send this, and
/// `expected_revision` must match the revision last read (409 otherwise).
#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct GlobalCblDefinitionWrite {
    pub expected_revision: String,
    #[serde(default)]
    pub name: Option<String>,
    /// Set a new description, send null to clear it, omit to keep it.
    #[serde(default, deserialize_with = "deserialize_optional_string")]
    pub description: Option<Option<String>>,
    #[serde(default)]
    pub mode: Option<String>,
    /// Full authored entry replacement when present, in authored order.
    #[serde(default)]
    pub entries: Option<Vec<GlobalCblEntryWrite>>,
}

/// Result of adopting (or re-adopting) a shared definition.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct GlobalCblAdoption {
    pub definition_id: i32,
    pub adoption_id: i32,
    pub custom_cbl_list_id: i32,
    pub already_adopted: bool,
    /// The caller's personal participation projection of the definition.
    pub participation: ReadingList,
    /// The caller's pending references that could not be mapped yet.
    pub my_unresolved_references: Vec<GlobalCblUnresolvedReference>,
}

/// Result of a trusted authored edit and its propagation.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct GlobalCblDefinitionEdit {
    pub definition: GlobalCblDefinitionDetail,
    pub propagated_adoption_count: i32,
}

fn summary_dto(record: &DefinitionSummaryRecord, user_id: i32) -> GlobalCblDefinitionSummary {
    GlobalCblDefinitionSummary {
        id: record.id,
        definition_key: record.definition_key.clone(),
        name: record.name.clone(),
        description: record.description.clone(),
        mode: record.mode.clone(),
        authority_user_id: record.authority_user_id,
        is_authority: record.authority_user_id == user_id,
        authority_custom_cbl_list_id: record.authority_custom_cbl_list_id,
        source_cbl_source_list_id: record.source_cbl_source_list_id,
        source_revision_sha: record.source_revision_sha.clone(),
        source_content_hash: record.source_content_hash.clone(),
        revision: record.revision.clone(),
        created_at: record.created_at.clone(),
        updated_at: record.updated_at.clone(),
        entry_count: record.entry_count,
        adopter_count: record.adopter_count,
        my_adoption_id: record.my_adoption_id,
        my_custom_cbl_list_id: record.my_custom_cbl_list_id,
        my_resolved_entry_count: record.my_resolved_entry_count,
        my_unresolved_reference_count: record.my_unresolved_reference_count,
    }
}

fn unresolved_dto(
    record: &domain::UnresolvedReferenceRecord,
) -> GlobalCblUnresolvedReference {
    GlobalCblUnresolvedReference {
        id: record.id,
        definition_id: record.definition_id,
        custom_cbl_list_id: record.custom_cbl_list_id,
        position: record.position,
        external_issue_identity_id: record.external_issue_identity_id,
        external_series_identity_id: record.external_series_identity_id,
        series_name: record.series_name.clone(),
        issue_number: record.issue_number.clone(),
        volume_year: record.volume_year,
        publication_year: record.publication_year,
        evidence: record.evidence_json.clone(),
    }
}

fn detail_dto(record: &DefinitionDetailRecord, user_id: i32) -> GlobalCblDefinitionDetail {
    let summary = summary_dto(&record.summary, user_id);
    GlobalCblDefinitionDetail {
        id: summary.id,
        definition_key: summary.definition_key,
        name: summary.name,
        description: summary.description,
        mode: summary.mode,
        authority_user_id: summary.authority_user_id,
        is_authority: summary.is_authority,
        authority_custom_cbl_list_id: summary.authority_custom_cbl_list_id,
        source_cbl_source_list_id: summary.source_cbl_source_list_id,
        source_revision_sha: summary.source_revision_sha,
        source_content_hash: summary.source_content_hash,
        revision: summary.revision,
        created_at: summary.created_at,
        updated_at: summary.updated_at,
        entry_count: summary.entry_count,
        adopter_count: summary.adopter_count,
        my_adoption_id: summary.my_adoption_id,
        my_custom_cbl_list_id: summary.my_custom_cbl_list_id,
        my_resolved_entry_count: summary.my_resolved_entry_count,
        my_unresolved_reference_count: summary.my_unresolved_reference_count,
        entries: record
            .entries
            .iter()
            .map(|entry| GlobalCblDefinitionEntry {
                id: entry.id,
                position: entry.position,
                issue_id: entry.issue_id,
                external_issue_identity_id: entry.external_issue_identity_id,
                is_checkpoint: entry.is_checkpoint,
                checkpoint_target_issue_ids: entry.checkpoint_target_issue_ids.clone(),
                gate: entry.gate.clone(),
            })
            .collect(),
        unresolved_references: record
            .unresolved_references
            .iter()
            .map(unresolved_dto)
            .collect(),
        my_unresolved_references: record
            .my_unresolved_references
            .iter()
            .map(unresolved_dto)
            .collect(),
        authored_fields: domain::AUTHORED_FIELDS
            .iter()
            .map(|field| (*field).to_string())
            .collect(),
        personal_fields: domain::PERSONAL_FIELDS
            .iter()
            .map(|field| (*field).to_string())
            .collect(),
    }
}

fn decode_token(token: Option<&str>) -> Result<i64, ApiError> {
    let Some(token) = token else {
        return Ok(0);
    };
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(token)
        .map_err(|_| ApiError::BadRequest("Invalid page_token".to_string()))?;
    let text = String::from_utf8(bytes)
        .map_err(|_| ApiError::BadRequest("Invalid page_token".to_string()))?;
    text.parse::<i64>()
        .map_err(|_| ApiError::BadRequest("Invalid page_token".to_string()))
        .and_then(|offset| {
            if offset < 0 {
                Err(ApiError::BadRequest("Invalid page_token".to_string()))
            } else {
                Ok(offset)
            }
        })
}

fn encode_token(offset: i64) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(offset.to_string())
}

/// `GET /api/v2/globalCblDefinitions`
pub async fn list_global_cbl_definitions(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Query(query): Query<GlobalCblDefinitionListQuery>,
) -> Result<Json<GlobalCblDefinitionList>, ApiError> {
    let page_size = query.page_size.unwrap_or(DEFAULT_PAGE_SIZE);
    if !(1..=MAX_PAGE_SIZE).contains(&page_size) {
        return Err(ApiError::BadRequest(format!(
            "page_size must be between 1 and {MAX_PAGE_SIZE}"
        )));
    }
    let offset = decode_token(query.page_token.as_deref())?;
    // Fetch one extra row so `next_page_token` is exact, never a guess.
    let mut records =
        domain::load_summaries(&state, user.id(), offset, page_size.saturating_add(1)).await?;
    let more = records.len() > page_size as usize;
    records.truncate(page_size as usize);
    Ok(Json(GlobalCblDefinitionList {
        definitions: records.iter().map(|r| summary_dto(r, user.id())).collect(),
        next_page_token: more.then(|| encode_token(offset + page_size as i64)),
    }))
}

/// `GET /api/v2/globalCblDefinitions/{definition_id}`
pub async fn get_global_cbl_definition(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Path(definition_id): Path<i32>,
) -> Result<Json<GlobalCblDefinitionDetail>, ApiError> {
    let detail = domain::load_detail(&state, user.id(), definition_id).await?;
    Ok(Json(detail_dto(&detail, user.id())))
}

/// `PATCH /api/v2/globalCblDefinitions/{definition_id}`
pub async fn edit_global_cbl_definition(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Path(definition_id): Path<i32>,
    Json(request): Json<GlobalCblDefinitionWrite>,
) -> Result<Json<GlobalCblDefinitionEdit>, ApiError> {
    if request.expected_revision.trim().is_empty() {
        return Err(ApiError::BadRequest(
            "expected_revision is required".to_string(),
        ));
    }
    let entries = request.entries.map(|writes| {
        writes
            .into_iter()
            .map(|write| AuthoredEntryWrite {
                external_issue_identity_id: write.external_issue_identity_id,
                issue_id: write.issue_id,
                is_checkpoint: write.is_checkpoint,
                checkpoint_target_issue_ids: write.checkpoint_target_issue_ids,
                gate: write.gate.unwrap_or_else(|| "none".to_string()),
            })
            .collect()
    });
    let outcome = domain::edit_definition(
        &state,
        user,
        definition_id,
        &request.expected_revision,
        request.name,
        request.description,
        request.mode,
        entries,
    )
    .await?;
    let detail = domain::load_detail(&state, user.id(), definition_id).await?;
    Ok(Json(GlobalCblDefinitionEdit {
        definition: detail_dto(&detail, user.id()),
        propagated_adoption_count: outcome.propagated_adoption_count,
    }))
}

/// `POST /api/v2/globalCblDefinitions/{definition_id}/adoptions`
pub async fn adopt_global_cbl_definition(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Path(definition_id): Path<i32>,
) -> Result<(StatusCode, Json<GlobalCblAdoption>), ApiError> {
    let outcome = participation::adopt_definition(&state, user, definition_id).await?;
    let status = if outcome.already_adopted {
        StatusCode::OK
    } else {
        StatusCode::CREATED
    };
    let detail = domain::load_detail(&state, user.id(), definition_id).await?;
    Ok((
        status,
        Json(GlobalCblAdoption {
            definition_id,
            adoption_id: outcome.adoption_id,
            custom_cbl_list_id: outcome.participation.id,
            already_adopted: outcome.already_adopted,
            participation: outcome.participation,
            my_unresolved_references: detail
                .my_unresolved_references
                .iter()
                .map(unresolved_dto)
                .collect(),
        }),
    ))
}

/// `DELETE /api/v2/globalCblDefinitions/{definition_id}/adoptions/{adoption_id}`
pub async fn remove_global_cbl_adoption(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Path((definition_id, adoption_id)): Path<(i32, i32)>,
) -> Result<StatusCode, ApiError> {
    participation::remove_adoption(&state, user, definition_id, adoption_id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Canonical v2 domain contract for global CBL definition operations.
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(
        list_global_cbl_definitions_docs,
        get_global_cbl_definition_docs,
        edit_global_cbl_definition_docs,
        adopt_global_cbl_definition_docs,
        remove_global_cbl_adoption_docs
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
