//! HTTP handlers and wire types for global CBL definitions (#6288).
//!
//! Handlers only decode/validate transport input and serialize results;
//! all rules and transactions live in `domain` and `participation`.

use crate::{
    auth::AuthenticatedUser,
    custom_cbl::{
        attach_source_provenance, editor_nodes_for_plan, load_entries, lock_reader,
        node_lane, node_position, validate_merged_node_ownership,
        CustomCBLApplyResponse,
    },
    db,
    global_cbl::{
        adoption,
        domain::{self, AuthoredEntryWrite, DefinitionDetailRecord, DefinitionSummaryRecord},
        edit,
    },
    option_inputs::normalize_volume,
    reading_list::ReadingList,
    reading_plan_sync,
    ApiError, AppState,
};
use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    Json,
};
use base64::Engine;
use chrono::DateTime;
use deadpool_postgres::Transaction;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeMap;
use std::collections::BTreeSet;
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

fn unresolved_dto(record: &domain::UnresolvedReferenceRecord) -> GlobalCblUnresolvedReference {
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

/// `POST /api/v2/globalCblDefinitions/{definition_id}/adoptions`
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

/// `DELETE /api/v2/globalCblDefinitions/{definition_id}/adoptions/{adoption_id}`
pub async fn remove_global_cbl_adoption(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Path((definition_id, adoption_id)): Path<(i32, i32)>,
) -> Result<StatusCode, ApiError> {
    adoption::remove_adoption(&state, user, definition_id, adoption_id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Request payload for applying a global CBL participation to a reading plan.
#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct GlobalCblParticipationApplyRequest {
    /// Optional target lane id within the plan. Defaults to the first lane.
    #[serde(default)]
    pub lane_id: Option<String>,
    /// Optimistic concurrency token from the plan's `updated_at`.
    #[serde(default)]
    pub expected_updated_at: Option<String>,
}

/// Response from applying a global CBL participation to a reading plan.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct GlobalCblParticipationApplyResponse {
    pub definition_id: i32,
    pub adoption_id: i32,
    pub custom_cbl_list_id: i32,
    pub plan_id: i32,
    pub added_issue_ids: Vec<i32>,
    pub skipped_existing_issue_ids: Vec<i32>,
    pub nodes: Vec<serde_json::Value>,
}

/// `POST /api/v2/globalCblDefinitions/{definition_id}/adoptions/{adoption_id}/reading-plans/{plan_id}/applications`
pub async fn apply_global_cbl_participation(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Path((definition_id, adoption_id, plan_id)): Path<(i32, i32, i32)>,
    Json(request): Json<GlobalCblParticipationApplyRequest>,
) -> Result<Json<GlobalCblParticipationApplyResponse>, ApiError> {
    let mut conn = db::checkout(&state).await?;
    let tx = conn
        .build_transaction()
        .isolation_level(tokio_postgres::IsolationLevel::ReadCommitted)
        .start()
        .await
        .map_err(db::query_error)?;

    // Verify the adoption belongs to the caller and get the participation list_id
    let adoption_row = tx
        .query_opt(
            "SELECT custom_cbl_list_id FROM global_cbl_definition_adoptions \
             WHERE id = $1 AND definition_id = $2 AND user_id = $3 FOR SHARE",
            &[&adoption_id, &definition_id, &user.id()],
        )
        .await
        .map_err(db::query_error)?;
    let adoption = adoption_row.ok_or_else(|| ApiError::NotFound("Adoption not found".to_string()))?;
    let list_id: i32 = adoption.get(0);

    // Delegate to the shared apply logic
    let result = apply_cbl_participation_shared(
        &tx,
        user,
        list_id,
        plan_id,
        request.lane_id,
        request.expected_updated_at,
    )
    .await?;

    tx.commit().await.map_err(db::query_error)?;

    Ok(Json(GlobalCblParticipationApplyResponse {
        definition_id,
        adoption_id,
        custom_cbl_list_id: list_id,
        plan_id,
        added_issue_ids: result.added_issue_ids,
        skipped_existing_issue_ids: result.skipped_existing_issue_ids,
        nodes: result.nodes,
    }))
}

/// Shared logic for applying a CBL participation (custom or global) to a reading plan.
/// Returns the apply result with added/skipped issue IDs and merged nodes.
async fn apply_cbl_participation_shared(
    tx: &Transaction<'_>,
    user: AuthenticatedUser,
    list_id: i32,
    plan_id: i32,
    lane_id: Option<String>,
    expected_updated_at: Option<String>,
) -> Result<CustomCBLApplyResponse, ApiError> {
    lock_reader(tx, user.id()).await?;

    // Load the custom CBL list
    let list_row = tx
        .query_opt(
            "SELECT id, name, mode FROM custom_cbl_lists WHERE id=$1 AND user_id=$2 FOR SHARE",
            &[&list_id, &user.id()],
        )
        .await
        .map_err(db::query_error)?
        .ok_or_else(|| ApiError::NotFound("Reading List not found".to_string()))?;
    let list_name: String = list_row.get(1);
    let _list_mode: String = list_row.get(2);

    // Load the continuity plan
    let plan_row = tx
        .query_opt(
            "SELECT id, user_id, name, lanes_json, nodes_json, ordering_mode, created_at, updated_at
             FROM continuity_plans WHERE id=$1 AND user_id=$2 FOR UPDATE",
            &[&plan_id, &user.id()],
        )
        .await
        .map_err(db::query_error)?
        .ok_or_else(|| ApiError::NotFound(format!("Continuity plan {} not found", plan_id)))?;

    // Load CBL entries
    let entries = load_entries(tx, list_id).await?;
    if entries.is_empty() {
        return Err(ApiError::structured(
            StatusCode::UNPROCESSABLE_ENTITY,
            json!({
                "code": "custom_cbl_empty",
                "message": "Custom CBL has no issues"
            }),
        ));
    }

    // Parse plan data
    let lanes_json: serde_json::Value = plan_row.get(3);
    let nodes_json: serde_json::Value = plan_row.get(4);
    let ordering_mode: String = plan_row.get(5);
    let created_at: chrono::DateTime<chrono::Utc> = plan_row.get(6);
    let updated_at: chrono::DateTime<chrono::Utc> = plan_row.get(7);

    // Validate optimistic concurrency
    if let Some(expected) = expected_updated_at.as_deref() {
        let parsed = chrono::DateTime::parse_from_rfc3339(expected)
            .map(|value| value.with_timezone(&chrono::Utc));
        match parsed {
            Ok(expected_at) if expected_at == updated_at => {}
            Ok(_) => {
                return Err(ApiError::structured(
                    StatusCode::CONFLICT,
                    json!({
                        "code": "plan_version_conflict",
                        "expected_updated_at": updated_at.to_rfc3339()
                    }),
                ));
            }
            Err(_) => {
                return Err(ApiError::Unprocessable(format!(
                    "Input should be a valid datetime, unable to parse string as a datetime: \"{expected}\""
                )));
            }
        }
    }

    // Determine target lane
    let mut lanes: Vec<serde_json::Value> =
        serde_json::from_value(lanes_json.clone()).unwrap_or_default();
    let target_lane_id = if let Some(lane_id) = lane_id {
        lane_id
    } else if !lanes.is_empty() {
        lanes
            .iter()
            .min_by_key(|l| l.get("order").and_then(|v| v.as_i64()).unwrap_or(0))
            .and_then(|l| l.get("id").and_then(|v| v.as_str()))
            .unwrap_or("custom-cbl")
            .to_string()
    } else {
        lanes.push(json!({"id": "custom-cbl", "name": "Custom CBL", "order": 0}));
        "custom-cbl".to_string()
    };

    // Verify lane exists
    if !lanes
        .iter()
        .any(|l| l.get("id").and_then(|v| v.as_str()) == Some(&target_lane_id))
    {
        return Err(ApiError::structured(
            StatusCode::UNPROCESSABLE_ENTITY,
            json!({
                "code": "custom_cbl_lane_not_found",
                "lane_id": target_lane_id
            }),
        ));
    }

    // Read membership-authoritative editor nodes
    let mut nodes = editor_nodes_for_plan(tx, plan_id, &nodes_json).await?;

    // Load all owned issue IDs for validation
    let owned_issues: BTreeSet<i32> = {
        let rows = tx
            .query(
                "SELECT i.id FROM issues i JOIN threads t ON t.id=i.thread_id WHERE t.user_id=$1",
                &[&user.id()],
            )
            .await
            .map_err(db::query_error)?;
        rows.iter().map(|r| r.get(0)).collect()
    };

    // Merge CBL into lane
    let source_path = format!("custom-cbl:{}", list_id);
    let source_issue_ids: Vec<i32> = entries.iter().map(|e| e.issue_id).collect();
    let source_issue_set: BTreeSet<i32> = source_issue_ids.iter().copied().collect();

    let is_issue_node =
        |node: &serde_json::Value| node.get("node_type").and_then(|v| v.as_str()) == Some("issue");
    let node_ref_id =
        |node: &serde_json::Value| node.get("ref_id").and_then(|v| v.as_i64()).unwrap_or(0) as i32;

    // Clean this CBL's stale provenance from every node except cross-lane source issues
    for node in nodes.iter_mut() {
        let is_cross_lane_source = is_issue_node(node)
            && source_issue_set.contains(&node_ref_id(node))
            && node_lane(node) != target_lane_id;
        if is_cross_lane_source {
            continue;
        }
        let mut clear_paths = false;
        if let Some(paths) = node.get_mut("source_paths").and_then(|v| v.as_array_mut()) {
            paths.retain(|p| p.as_str() != Some(source_path.as_str()));
            clear_paths = paths.is_empty();
        }
        if clear_paths {
            node["source_paths"] = serde_json::Value::Null;
        }
        let mut clear_placements = false;
        if let Some(placements) = node
            .get_mut("source_cbl_placements")
            .and_then(|v| v.as_array_mut())
        {
            placements.retain(|p| {
                p.get("source_path").and_then(|v| v.as_str()) != Some(source_path.as_str())
            });
            clear_placements = placements.is_empty();
        }
        if clear_placements {
            node["source_cbl_placements"] = serde_json::Value::Null;
        }
        if let Some(explanation) = node.get("source_explanation").and_then(|v| v.as_str()) {
            if explanation.starts_with("Added from custom CBL '") {
                node["source_explanation"] = serde_json::Value::Null;
            }
        }
    }

    // Index existing source issues across every lane
    let mut existing_by_issue: BTreeMap<i32, usize> = BTreeMap::new();
    for (idx, node) in nodes.iter().enumerate() {
        if !is_issue_node(node) {
            continue;
        }
        let ref_id = node_ref_id(node);
        if !source_issue_set.contains(&ref_id) {
            continue;
        }
        if existing_by_issue.contains_key(&ref_id) {
            return Err(ApiError::structured(
                StatusCode::UNPROCESSABLE_ENTITY,
                json!({
                    "code": "custom_cbl_duplicate_plan_issue",
                    "issue_id": ref_id
                }),
            ));
        }
        existing_by_issue.insert(ref_id, idx);
    }

    // Build ordered source nodes
    let mut ordered_source_nodes = Vec::new();
    let mut added_issue_ids = Vec::new();
    let mut skipped_existing_issue_ids = Vec::new();

    for entry in entries.iter() {
        match existing_by_issue.get(&entry.issue_id) {
            Some(&existing_idx) => {
                if node_lane(&nodes[existing_idx]) != target_lane_id {
                    // Cross-lane source issue: leave the other lane untouched
                    skipped_existing_issue_ids.push(entry.issue_id);
                    continue;
                }
                let node = &mut nodes[existing_idx];
                node["is_checkpoint"] = serde_json::json!(entry.is_checkpoint);
                // Clear the legacy singular target so a reused node cannot
                // keep a stale checkpoint reference.
                node["checkpoint_target_ref_id"] = serde_json::Value::Null;
                node["checkpoint_target_ref_ids"] =
                    serde_json::json!(entry.checkpoint_target_issue_ids);
                attach_source_provenance(node, &source_path, entry.position, &list_name);
                skipped_existing_issue_ids.push(entry.issue_id);
                ordered_source_nodes.push(node.clone());
            }
            None => {
                if !owned_issues.contains(&entry.issue_id) {
                    return Err(ApiError::NotFound("Issue not found".to_string()));
                }
                let mut node = json!({
                    "id": format!("custom-cbl-{}-{}", list_id, entry.id),
                    "node_type": "issue",
                    "ref_id": entry.issue_id,
                    "lane_id": target_lane_id,
                    "position": 0,
                    "label": format!("{} #{}", entry.series_name, entry.issue_number),
                    "is_checkpoint": entry.is_checkpoint,
                    "checkpoint_target_ref_id": null,
                    "checkpoint_target_ref_ids": entry.checkpoint_target_issue_ids,
                    "convergence_gate": [],
                });
                attach_source_provenance(&mut node, &source_path, entry.position, &list_name);
                added_issue_ids.push(entry.issue_id);
                ordered_source_nodes.push(node);
            }
        }
    }

    // Merge into target lane
    let target_nodes: Vec<serde_json::Value> = nodes
        .iter()
        .filter(|n| n.get("lane_id").and_then(|v| v.as_str()) == Some(&target_lane_id))
        .cloned()
        .collect();
    let other_nodes: Vec<serde_json::Value> = nodes
        .iter()
        .filter(|n| n.get("lane_id").and_then(|v| v.as_str()) != Some(&target_lane_id))
        .cloned()
        .collect();

    // Find anchor index
    let source_indexes: Vec<usize> = target_nodes
        .iter()
        .enumerate()
        .filter_map(|(idx, node)| {
            if node.get("node_type").and_then(|v| v.as_str()) == Some("issue") {
                let ref_id = node.get("ref_id").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
                if source_issue_set.contains(&ref_id) {
                    Some(idx)
                } else {
                    None
                }
            } else {
                None
            }
        })
        .collect();
    let anchor_index = source_indexes
        .into_iter()
        .min()
        .unwrap_or(target_nodes.len());
    let target_without_source: Vec<serde_json::Value> = target_nodes
        .into_iter()
        .filter(|node| {
            if node.get("node_type").and_then(|v| v.as_str()) == Some("issue") {
                let ref_id = node.get("ref_id").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
                !source_issue_set.contains(&ref_id)
            } else {
                true
            }
        })
        .collect();

    let (before_anchor, after_anchor): (Vec<_>, Vec<_>) = target_without_source
        .into_iter()
        .enumerate()
        .partition(|(i, _)| *i < anchor_index);
    let mut merged_target = Vec::new();
    merged_target.extend(before_anchor.into_iter().map(|(_, v)| v));
    merged_target.extend(ordered_source_nodes);
    merged_target.extend(after_anchor.into_iter().map(|(_, v)| v));

    let mut final_nodes = Vec::new();
    final_nodes.extend(other_nodes);
    final_nodes.extend(merged_target);

    // Renumber positions within each lane
    let mut lane_counters: BTreeMap<String, i32> = BTreeMap::new();
    for node in &mut final_nodes {
        let lane = node_lane(node).to_string();
        let position = *lane_counters.entry(lane.clone()).or_insert(0);
        node["position"] = json!(position);
        *lane_counters.get_mut(&lane).unwrap() += 1;
    }

    // Sort by lane order then position
    let lane_order: BTreeMap<String, i64> = lanes
        .iter()
        .enumerate()
        .map(|(i, l)| (l.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string(), i as i64))
        .collect();
    final_nodes.sort_by(|a, b| {
        let lane_a = node_lane(a);
        let lane_b = node_lane(b);
        let order_a = lane_order.get(lane_a).copied().unwrap_or(i64::MAX);
        let order_b = lane_order.get(lane_b).copied().unwrap_or(i64::MAX);
        order_a
            .cmp(&order_b)
            .then_with(|| node_position(a).cmp(&node_position(b)))
    });

    // Persist plan
    let final_nodes_json = json!(final_nodes);
    let final_lanes_json = json!(lanes);
    tx.execute(
        "UPDATE continuity_plans SET nodes_json = $1, lanes_json = $2, updated_at = NOW()
         WHERE id = $3 AND user_id = $4",
        &[&final_nodes_json, &final_lanes_json, &plan_id, &user.id()],
    )
    .await
    .map_err(db::query_error)?;

    // Rebuild membership overlay from nodes_json
    reading_plan_sync::rebuild_plan_issues_from_nodes_json(tx, plan_id).await?;

    Ok(CustomCBLApplyResponse {
        id: list_id,
        user_id: user.id(),
        name: list_name,
        ordering_mode,
        lanes: final_lanes_json.as_array().cloned().unwrap_or_default(),
        nodes: final_nodes_json.as_array().cloned().unwrap_or_default(),
        created_at: created_at.to_rfc3339(),
        updated_at: updated_at.to_rfc3339(),
        added_issue_ids,
        skipped_existing_issue_ids,
    })
}
