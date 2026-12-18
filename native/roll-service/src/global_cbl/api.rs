//! HTTP handlers and wire types for global CBL definitions (#6288).
//!
//! Handlers only decode/validate transport input and serialize results;
//! all rules and transactions live in `domain` and `participation`.

use crate::{
    auth::AuthenticatedUser,
    global_cbl::{
        adoption, discovery,
        domain::{self, AuthoredEntryWrite},
        dto::{detail_dto, summary_dto, unresolved_dto},
        edit, reconciliation,
    },
    reading_list::ReadingList,
    ApiError, AppState,
};
use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    Json,
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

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
    /// Literal case-insensitive name search. Empty or omitted browses all.
    #[serde(default)]
    pub q: Option<String>,
}

/// One ordered canonical comic reference inside a shared definition.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct GlobalCblDefinitionEntry {
    pub id: i32,
    pub position: i32,
    pub issue_id: Option<i32>,
    /// A uniquely resolved issue currently in the caller's personal list.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub my_issue_id: Option<i32>,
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
    /// Shared-catalog path of the linked source list, when source-backed.
    pub source_path: Option<String>,
    /// Repository the linked source came from, when source-backed.
    pub source_repository: Option<String>,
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
    /// Shared-catalog path of the linked source list, when source-backed.
    pub source_path: Option<String>,
    /// Repository the linked source came from, when source-backed.
    pub source_repository: Option<String>,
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
    /// Source fields used to seed new adoptions.
    pub authored_fields: Vec<String>,
    /// Reader-owned fields independent of later template edits.
    pub personal_fields: Vec<String>,
}

/// One bounded page of shared definitions.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct GlobalCblDefinitionList {
    pub definitions: Vec<GlobalCblDefinitionSummary>,
    pub next_page_token: Option<String>,
}

/// Exact-ID resolution of the shared definition linked to one owned Reading
/// List participation (#6943). `definition` is null when the owned list has
/// no adoption row; a list owned by another reader is a 404, never this body.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct ReadingListSharedDefinition {
    pub definition: Option<GlobalCblDefinitionSummary>,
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

/// Result of a template edit. The legacy propagation count is always zero.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct GlobalCblDefinitionEdit {
    pub definition: GlobalCblDefinitionDetail,
    pub propagated_adoption_count: i32,
}

/// Discover shared global CBL definitions with the caller's adoption state.
#[utoipa::path(
    get,
    path = "/api/v2/globalCblDefinitions",
    tag = "globalCblDefinitions",
    description = "Discover shared global CBL definitions with the caller's adoption state, bounded and paginated. `q` is a literal case-insensitive name search; the page token is bound to it.",
    params(GlobalCblDefinitionListQuery),
    responses(
        (status = 200, description = "Shared definitions", body = GlobalCblDefinitionList),
        (status = 400, description = "Invalid pagination, search, or page token for this query"),
        (status = 401, description = "Not authenticated"),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
pub async fn list_global_cbl_definitions(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Query(query): Query<GlobalCblDefinitionListQuery>,
) -> Result<Json<GlobalCblDefinitionList>, ApiError> {
    let request = discovery::parse_page_request(
        query.page_size,
        query.page_token.as_deref(),
        query.q.as_deref(),
    )?;
    // Fetch one extra row so `next_page_token` is exact, never a guess.
    let mut records = domain::load_summaries(
        &state,
        user.id(),
        request.search.as_deref(),
        request.offset,
        request.page_size.saturating_add(1),
    )
    .await?;
    let more = records.len() > request.page_size as usize;
    records.truncate(request.page_size as usize);
    let next_page_token = more
        .then(|| request.offset.checked_add(i64::from(request.page_size)))
        .flatten()
        .filter(|offset| *offset <= discovery::MAX_PAGE_OFFSET)
        .map(|offset| discovery::encode_cursor(offset, request.search.as_deref()));
    Ok(Json(GlobalCblDefinitionList {
        definitions: records.iter().map(|r| summary_dto(r, user.id())).collect(),
        next_page_token,
    }))
}

/// Resolve the shared definition linked to one owned Reading List participation.
#[utoipa::path(
    get,
    path = "/api/v2/reading-lists/{list_id}/sharedDefinition",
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
pub async fn get_reading_list_shared_definition(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Path(list_id): Path<i32>,
) -> Result<Json<ReadingListSharedDefinition>, ApiError> {
    let summary = domain::load_summary_by_participation(&state, user.id(), list_id).await?;
    let Some(summary) = summary else {
        return Err(ApiError::NotFound("Reading List not found".to_string()));
    };
    Ok(Json(ReadingListSharedDefinition {
        definition: summary.map(|record| summary_dto(&record, user.id())),
    }))
}

/// Read one shared definition with authored entries and unresolved evidence.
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
pub async fn get_global_cbl_definition(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Path(definition_id): Path<i32>,
) -> Result<Json<GlobalCblDefinitionDetail>, ApiError> {
    let detail = domain::load_detail(&state, user.id(), definition_id).await?;
    Ok(Json(detail_dto(&detail, user.id())))
}

/// Trusted authored edit by the definition authority only.
#[utoipa::path(
    patch,
    path = "/api/v2/globalCblDefinitions/{definition_id}",
    tag = "globalCblDefinitions",
    description = "Trusted authored edit by the definition authority only. Updates template defaults for new adoptions only. Existing personal lists, order, and progress are unchanged.",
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
    let outcome = edit::edit_definition(
        &state,
        user,
        definition_id,
        edit::DefinitionEdit {
            expected_revision: request.expected_revision,
            name: request.name,
            description: request.description,
            mode: request.mode,
            entries,
        },
    )
    .await?;
    let detail = domain::load_detail(&state, user.id(), definition_id).await?;
    Ok(Json(GlobalCblDefinitionEdit {
        definition: detail_dto(&detail, user.id()),
        propagated_adoption_count: outcome.propagated_adoption_count,
    }))
}

/// Adopt a shared definition.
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
        (status = 409, description = "Source already in the reader's Reading Lists, or participation would cycle the reader's graph"),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
pub async fn adopt_global_cbl_definition(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Path(definition_id): Path<i32>,
) -> Result<(StatusCode, Json<GlobalCblAdoption>), ApiError> {
    let outcome = adoption::adopt_definition(&state, user, definition_id).await?;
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

/// Remove only the caller's adoption.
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
pub async fn remove_global_cbl_adoption(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Path((definition_id, adoption_id)): Path<(i32, i32)>,
) -> Result<StatusCode, ApiError> {
    adoption::remove_adoption(&state, user, definition_id, adoption_id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Read the reconciliation report for one shared definition and the caller's
/// personal state.
#[utoipa::path(
    get,
    path = "/api/v2/globalCblDefinitions/{definition_id}/reconciliation",
    tag = "globalCblDefinitions",
    description = "Read the reconciliation report for one shared definition: migrated versus live ordered identity sequence, conflicts, unresolved entries, and personal-state deltas for the caller.",
    params(("definition_id" = i32, Path, description = "Shared definition identifier")),
    responses(
        (status = 200, description = "Definition reconciliation report", body = reconciliation::DefinitionReconciliationReport),
        (status = 401, description = "Not authenticated"),
        (status = 404, description = "Definition not found"),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
pub async fn get_global_cbl_definition_reconciliation(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Path(definition_id): Path<i32>,
) -> Result<Json<reconciliation::DefinitionReconciliationReport>, ApiError> {
    let report =
        reconciliation::load_reconciliation_report(&state, user.id(), definition_id).await?;
    Ok(Json(report))
}

/// Contract router for the global CBL family (#6760). The handlers own their
/// `#[utoipa::path]` documentation, so this family registers and mounts the
/// same contract declaration.
pub(crate) fn contract_routes() -> utoipa_axum::router::OpenApiRouter<Arc<AppState>> {
    utoipa_axum::router::OpenApiRouter::new()
        .routes(utoipa_axum::routes!(list_global_cbl_definitions))
        .routes(utoipa_axum::routes!(get_reading_list_shared_definition))
        .routes(utoipa_axum::routes!(
            get_global_cbl_definition,
            edit_global_cbl_definition
        ))
        .routes(utoipa_axum::routes!(adopt_global_cbl_definition))
        .routes(utoipa_axum::routes!(remove_global_cbl_adoption))
        .routes(utoipa_axum::routes!(
            get_global_cbl_definition_reconciliation
        ))
}
