//! Retained plan-membership writer used by canonical CBL adoption.
//!
//! The legacy Reading Plan API (routes, handlers and wire schemas) was retired
//! in #3678. What remains is the normalized-membership rebuild that
//! `global_cbl` adoption still calls until the residual writer is removed
//! (#6509) and the plan schema is retired (#3679).

use crate::{db, ApiError};
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};
use tokio_postgres::Transaction;

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ContinuityPlanNode {
    pub id: String,
    #[serde(rename = "node_type")]
    pub node_type: String,
    #[serde(rename = "ref_id")]
    pub ref_id: i32,
    #[serde(rename = "lane_id")]
    pub lane_id: String,
    pub position: i32,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub source_role: Option<String>,
    #[serde(default)]
    pub source_confidence: Option<String>,
    #[serde(default)]
    pub source_explanation: Option<String>,
    #[serde(default)]
    pub source_paths: Option<Vec<String>>,
    #[serde(default)]
    pub source_cbl_placements: Option<Vec<serde_json::Value>>,
    #[serde(default)]
    pub source_story_arc_ids: Option<Vec<String>>,
    #[serde(default)]
    pub source_target_story_arc_id: Option<String>,
    #[serde(default)]
    pub reader_role: Option<String>,
    #[serde(default)]
    pub reader_optional: Option<bool>,
    #[serde(default)]
    pub is_checkpoint: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checkpoint_target_ref_id: Option<i32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub checkpoint_target_ref_ids: Vec<i32>,
    #[serde(default)]
    pub convergence_gate: Vec<serde_json::Value>,
}

/// 409 domain-conflict envelope (`detail.code`) used by plan writers.
fn domain_conflict(detail: serde_json::Value) -> ApiError {
    ApiError::structured(StatusCode::CONFLICT, detail)
}

fn source_metadata_for_node(node: &ContinuityPlanNode) -> Option<serde_json::Value> {
    let mut map = serde_json::Map::new();
    if let Some(value) = &node.source_role {
        map.insert(
            "source_role".into(),
            serde_json::Value::String(value.clone()),
        );
    }
    if let Some(value) = &node.source_confidence {
        map.insert(
            "source_confidence".into(),
            serde_json::Value::String(value.clone()),
        );
    }
    if let Some(value) = &node.source_explanation {
        map.insert(
            "source_explanation".into(),
            serde_json::Value::String(value.clone()),
        );
    }
    if let Some(value) = &node.source_story_arc_ids {
        map.insert(
            "source_story_arc_ids".into(),
            serde_json::to_value(value).unwrap_or(serde_json::Value::Null),
        );
    }
    if let Some(value) = &node.source_target_story_arc_id {
        map.insert(
            "source_target_story_arc_id".into(),
            serde_json::Value::String(value.clone()),
        );
    }
    if map.is_empty() {
        None
    } else {
        Some(serde_json::Value::Object(map))
    }
}

/// Rebuild normalized membership, source snapshots and placements for one plan.
/// Mirrors `rebuild_plan_membership` (issue rows only; non-issue nodes keep no
/// normalized membership until an explicit mapping exists).
pub(crate) async fn rebuild_plan_membership(
    tx: &Transaction<'_>,
    plan_id: i32,
    nodes: &[ContinuityPlanNode],
) -> Result<(), ApiError> {
    use std::collections::{BTreeMap, BTreeSet, HashSet};

    let mut seen_issues = HashSet::new();
    for node in nodes {
        if node.node_type == "issue" && !seen_issues.insert(node.ref_id) {
            return Err(domain_conflict(serde_json::json!({
                "code": "duplicate_plan_issue",
                "issue_id": node.ref_id,
            })));
        }
    }

    // Recovery relink records owned Reading List authority (`custom-cbl:<id>`)
    // independently of plan nodes. Preserve that provenance across authoring
    // saves: rebuilding only from node-carried paths would silently erase a
    // former authority and make an orphaned plan look never-linked.
    let authoritative_source =
        "raw_source_path LIKE 'custom-cbl:%' OR custom_cbl_list_id IS NOT NULL";
    // Placement rows are always rebuilt from the submitted nodes. Keeping any
    // old row would duplicate a still-present tuple or leave a removed one
    // behind, so clear all of them while preserving the source history itself.
    tx.execute(
        "DELETE FROM reading_plan_source_placements WHERE plan_id = $1",
        &[&plan_id],
    )
    .await
    .map_err(db::query_error)?;
    tx.execute(
        &format!(
            "DELETE FROM reading_plan_sources WHERE plan_id = $1
              AND NOT ({authoritative_source})"
        ),
        &[&plan_id],
    )
    .await
    .map_err(db::query_error)?;
    tx.execute(
        "DELETE FROM reading_plan_issues WHERE plan_id = $1",
        &[&plan_id],
    )
    .await
    .map_err(db::query_error)?;

    // Source snapshots, deduplicated by raw path, plus position observations.
    let mut source_paths: BTreeMap<String, Vec<Option<i32>>> = BTreeMap::new();
    for node in nodes {
        if let Some(placements) = &node.source_cbl_placements {
            for placement in placements {
                let path = placement
                    .get("source_path")
                    .or_else(|| placement.get("path"))
                    .and_then(|value| value.as_str());
                if let Some(path) = path {
                    let position = placement
                        .get("position")
                        .and_then(|value| value.as_i64())
                        .map(|value| value as i32);
                    source_paths
                        .entry(path.to_string())
                        .or_default()
                        .push(position);
                }
            }
        }
        if let Some(paths) = &node.source_paths {
            for path in paths {
                if !path.is_empty() {
                    source_paths.entry(path.clone()).or_default();
                }
            }
        }
    }

    // One set-based read of preserved authority sources; never a query per
    // node path (AGENTS.md: no SQL inside loops / no per-item round trips).
    let preserved_sources: BTreeMap<String, i32> = tx
        .query(
            &format!(
                "SELECT raw_source_path, id FROM reading_plan_sources
                  WHERE plan_id=$1 AND ({authoritative_source})"
            ),
            &[&plan_id],
        )
        .await
        .map_err(db::query_error)?
        .iter()
        .map(|row| (row.get(0), row.get(1)))
        .collect();
    let mut source_ids: BTreeMap<String, i32> = BTreeMap::new();
    for path in source_paths.keys() {
        // A preserved Reading List source already carries this path; reuse it
        // so its (possibly now-removed) List identity survives the save.
        if let Some(id) = preserved_sources.get(path) {
            source_ids.insert(path.clone(), *id);
            continue;
        }
        let row = tx
            .query_one(
                "INSERT INTO reading_plan_sources (plan_id, raw_source_path, recorded_at)
                 VALUES ($1, $2, NOW()) RETURNING id",
                &[&plan_id, path],
            )
            .await
            .map_err(db::query_error)?;
        source_ids.insert(path.clone(), row.get(0));
    }

    for node in nodes {
        if node.node_type != "issue" {
            continue;
        }
        let metadata = source_metadata_for_node(node);
        tx.execute(
            "INSERT INTO reading_plan_issues
             (plan_id, occurrence_id, issue_id, lane_id, display_position,
              label, reader_role, reader_optional, is_checkpoint, source_metadata_json)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)",
            &[
                &plan_id,
                &node.id,
                &node.ref_id,
                &node.lane_id,
                &node.position,
                &node.label,
                &node.reader_role,
                &node.reader_optional,
                &node.is_checkpoint,
                &metadata,
            ],
        )
        .await
        .map_err(db::query_error)?;

        // Position observations for this occurrence.
        let mut placements: Vec<(String, Option<i32>)> = Vec::new();
        if let Some(values) = &node.source_cbl_placements {
            for placement in values {
                let path = placement
                    .get("source_path")
                    .or_else(|| placement.get("path"))
                    .and_then(|value| value.as_str());
                if let Some(path) = path {
                    if let Some(id) = source_ids.get(path) {
                        let position = placement
                            .get("position")
                            .and_then(|value| value.as_i64())
                            .map(|value| value as i32);
                        placements.push((path.to_string(), position));
                        let _ = id;
                    }
                }
            }
        }
        if let Some(paths) = &node.source_paths {
            for path in paths {
                if !path.is_empty() && !placements.iter().any(|(p, _)| p == path) {
                    placements.push((path.clone(), None));
                }
            }
        }
        let mut unique: BTreeSet<(String, Option<i32>)> = BTreeSet::new();
        for placement in placements {
            unique.insert(placement);
        }
        for (path, position) in unique {
            if let Some(source_id) = source_ids.get(&path) {
                tx.execute(
                    "INSERT INTO reading_plan_source_placements
                     (plan_id, occurrence_id, plan_source_id, source_position)
                     VALUES ($1, $2, $3, $4)",
                    &[&plan_id, &node.id, source_id, &position],
                )
                .await
                .map_err(db::query_error)?;
            }
        }
    }
    Ok(())
}
