//! Apply a global CBL participation to a continuity plan (#6290).
//!
//! This module contains the shared logic for applying a CBL participation
//! (whether from a global definition or a custom CBL) to a reading plan.

use crate::{
    auth::AuthenticatedUser,
    custom_cbl::{
        attach_source_provenance, editor_nodes_for_plan, load_entries, lock_reader, node_lane,
        node_position, CustomCBLApplyResponse,
    },
    db, ApiError, AppState,
};
use axum::{
    extract::{Path, State},
    http::StatusCode,
    Json,
};
use deadpool_postgres::Transaction;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::sync::Arc;
use tokio_postgres::IsolationLevel;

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

/// `POST /api/v2/globalCblDefinitions/{definition_id}/adoptions/{adoption_id}/readingPlans/{plan_id}/applications`
pub async fn apply_global_cbl_participation(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Path((definition_id, adoption_id, plan_id)): Path<(i32, i32, i32)>,
    Json(request): Json<GlobalCblParticipationApplyRequest>,
) -> Result<Json<GlobalCblParticipationApplyResponse>, ApiError> {
    let mut conn = db::checkout(&state).await?;
    let tx = conn
        .build_transaction()
        .isolation_level(IsolationLevel::ReadCommitted)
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
    let adoption =
        adoption_row.ok_or_else(|| ApiError::NotFound("Adoption not found".to_string()))?;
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
        *lane_counters.entry(lane).or_insert(0) += 1;
    }

    // Sort by lane order then position
    let lane_order: BTreeMap<String, i64> = lanes
        .iter()
        .enumerate()
        .map(|(i, l)| {
            (
                l.get("id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string(),
                i as i64,
            )
        })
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

    // Rebuild membership overlay from the persisted nodes. `reading_plan_issues`
    // is the membership authority, so write it with the same builder every other
    // plan mutation uses; a node repeated for the same issue (legacy data) keeps
    // its first occurrence, matching the former overlay rebuild.
    let mut seen_issues = std::collections::HashSet::new();
    let typed: Vec<crate::continuity_plans::ContinuityPlanNode> = final_nodes
        .iter()
        .filter(|node| {
            node.get("node_type").and_then(|value| value.as_str()) != Some("issue")
                || node
                    .get("ref_id")
                    .and_then(serde_json::Value::as_i64)
                    .is_none_or(|issue| seen_issues.insert(issue))
        })
        .map(|node| {
            serde_json::from_value(node.clone())
                .map_err(|error| ApiError::Internal(format!("plan node is invalid: {error}")))
        })
        .collect::<Result<_, _>>()?;
    crate::continuity_plans::rebuild_plan_membership(tx, plan_id, &typed).await?;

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
