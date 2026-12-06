//! #6126 repair for linked CBL-adopted Reading Plans.
//!
//! A pre-#5523 adoption could write the compatibility Plan `nodes_json` and an
//! authoritative Reading List link while leaving that list empty, so the Plan
//! reader projected zero issues. The Reading List stays the sole authority:
//! this module only fills a list that has no entries and no committed
//! projection, and never rewrites a non-empty list.

use crate::reading_list;
use crate::reading_plan_reader::{
    normalize_issue_number_display, PlanReaderBlocker, PlanReaderIssue,
};
use crate::{auth::AuthenticatedUser, db, ApiError, AppState};
use axum::extract::{Path, State};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

struct RepairIssueNode {
    issue_id: i32,
    lane_id: String,
    position: i32,
    is_checkpoint: bool,
    input_order: usize,
}

/// Issue nodes retained in a legacy Plan snapshot, in the order the Plan
/// displays them. Duplicate issue ids keep the first occurrence because a
/// Reading List may contain each issue only once.
fn repair_issue_nodes(plan_lanes_json: &str, plan_nodes_json: &str) -> Vec<RepairIssueNode> {
    let lane_orders: BTreeMap<String, i32> = serde_json::from_str::<Vec<Value>>(plan_lanes_json)
        .unwrap_or_default()
        .iter()
        .filter_map(|lane| {
            Some((
                lane.get("id")?.as_str()?.to_string(),
                i32::try_from(lane.get("order").and_then(Value::as_i64)?).ok()?,
            ))
        })
        .collect();
    let mut nodes: Vec<RepairIssueNode> = serde_json::from_str::<Vec<Value>>(plan_nodes_json)
        .unwrap_or_default()
        .into_iter()
        .enumerate()
        .filter_map(|(input_order, node)| {
            if node.get("node_type").and_then(Value::as_str) != Some("issue") {
                return None;
            }
            let issue_id = i32::try_from(node.get("ref_id")?.as_i64()?)
                .ok()
                .filter(|id| *id > 0)?;
            Some(RepairIssueNode {
                issue_id,
                lane_id: node
                    .get("lane_id")
                    .and_then(Value::as_str)
                    .unwrap_or("default")
                    .to_string(),
                position: node
                    .get("position")
                    .and_then(Value::as_i64)
                    .and_then(|value| i32::try_from(value).ok())
                    .unwrap_or(0),
                is_checkpoint: node
                    .get("is_checkpoint")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                input_order,
            })
        })
        .collect();
    nodes.sort_by(|a, b| {
        lane_orders
            .get(&a.lane_id)
            .copied()
            .unwrap_or(i32::MAX)
            .cmp(&lane_orders.get(&b.lane_id).copied().unwrap_or(i32::MAX))
            .then(a.position.cmp(&b.position))
            .then(a.input_order.cmp(&b.input_order))
    });
    let mut seen = BTreeSet::new();
    nodes.retain(|node| seen.insert(node.issue_id));
    nodes
}

/// Read the linked authoritative Reading List and project its entries into
/// Plan reader steps, repairing a lost pre-#5523 projection first.
pub(crate) async fn linked_list_steps(
    state: &Arc<AppState>,
    user: AuthenticatedUser,
    plan_id: i32,
    list_id: i32,
) -> Result<Vec<PlanReaderIssue>, ApiError> {
    let mut list = reading_list::read_reading_list(State(state.clone()), user, Path(list_id))
        .await?
        .0;
    if list.entries.is_empty()
        && repair_empty_linked_list_from_nodes(state, user, plan_id, list_id).await?
    {
        list = reading_list::read_reading_list(State(state.clone()), user, Path(list_id))
            .await?
            .0;
    }
    let path = format!("custom-cbl:{list_id}");
    Ok(list
        .entries
        .into_iter()
        .map(|entry| {
            let blockers = entry
                .explanation
                .as_ref()
                .map_or_else(Vec::new, |explanation| {
                    explanation
                        .blocking_dependencies
                        .iter()
                        .filter_map(|dep| {
                            dep.issue_id.map(|issue_id| PlanReaderBlocker {
                                issue_id,
                                thread_id: dep.thread_id,
                                thread_title: dep.thread_title.clone(),
                                issue_number: normalize_issue_number_display(
                                    &dep.issue_number,
                                    &dep.thread_title,
                                ),
                                explanation: dep.label.clone(),
                            })
                        })
                        .collect()
                });
            PlanReaderIssue {
                occurrence_id: format!("reading-list:{list_id}:{}", entry.issue_id),
                issue_id: entry.issue_id,
                lane_id: "reading-list".to_string(),
                display_position: entry.position,
                issue_number: normalize_issue_number_display(
                    &entry.issue_number,
                    &entry.series_name,
                ),
                thread_id: entry.thread_id,
                thread_title: entry.series_name,
                status: entry.status,
                is_checkpoint: entry.is_checkpoint,
                availability: entry.availability,
                blockers,
                source_paths: vec![path.clone()],
            }
        })
        .collect())
}

/// #6126: repair a linked authoritative Reading List that has no entries while
/// the compatibility Plan still retains issue nodes.
///
/// The repair only fills an empty list. It never replaces, reorders or deletes
/// an existing entry. A list that already has a committed adoption projection
/// (`list_version > 0`) or records an explicit "adopt nothing" decision is the
/// owner's current authority, so it is left alone. Recovery-linked lists are
/// also left alone: only a source carrying adoption provenance is
/// reconstructed. All writes happen in one transaction under the same reader,
/// Plan and list locks adoption uses, and normalized Plan membership is
/// rebuilt from the same snapshot when it is missing so detail, membership and
/// reader agree.
async fn repair_empty_linked_list_from_nodes(
    state: &Arc<AppState>,
    user: AuthenticatedUser,
    plan_id: i32,
    list_id: i32,
) -> Result<bool, ApiError> {
    let mut conn = db::checkout(state).await?;
    let tx = conn
        .build_transaction()
        .start()
        .await
        .map_err(db::query_error)?;

    // Same lock order adoption takes: reader, then Plan, then Reading List.
    tx.execute(
        "SELECT 1 FROM users WHERE id = $1 FOR UPDATE",
        &[&user.id()],
    )
    .await
    .map_err(db::query_error)?;
    let plan = tx
        .query_opt(
            "SELECT lanes_json::text, nodes_json::text
             FROM continuity_plans WHERE id = $1 AND user_id = $2 FOR UPDATE",
            &[&plan_id, &user.id()],
        )
        .await
        .map_err(db::query_error)?;
    let Some(plan) = plan else {
        tx.rollback().await.map_err(db::query_error)?;
        return Ok(false);
    };
    let list = tx
        .query_opt(
            "SELECT id FROM custom_cbl_lists WHERE id = $1 AND user_id = $2 FOR UPDATE",
            &[&list_id, &user.id()],
        )
        .await
        .map_err(db::query_error)?;
    if list.is_none() {
        tx.rollback().await.map_err(db::query_error)?;
        return Ok(false);
    }

    let has_entries: bool = tx
        .query_one(
            "SELECT EXISTS(SELECT 1 FROM custom_cbl_entries WHERE list_id = $1)",
            &[&list_id],
        )
        .await
        .map_err(db::query_error)?
        .get(0);
    if has_entries {
        tx.rollback().await.map_err(db::query_error)?;
        return Ok(false);
    }

    // Only an adoption-linked source is reconstructed. An owner who chose an
    // empty list through the explicit recovery flow keeps that authority.
    let has_adoption_provenance: bool = tx
        .query_one(
            "SELECT EXISTS(
               SELECT 1 FROM reading_plan_sources
               WHERE plan_id = $1 AND custom_cbl_list_id = $2
                 AND (cbl_source_list_id IS NOT NULL OR adopted_at IS NOT NULL))",
            &[&plan_id, &list_id],
        )
        .await
        .map_err(db::query_error)?
        .get(0);
    if !has_adoption_provenance {
        tx.rollback().await.map_err(db::query_error)?;
        return Ok(false);
    }

    // #4022 records the committed adoption decision on the canonical source
    // link. A non-zero version means entries were projected at least once; an
    // explicit empty `adopted_issue_ids` means the owner excluded every source
    // issue. In both cases an empty list is intentional, not a lost pre-#5523
    // projection. A missing link or version zero is the legacy state.
    let link = tx
        .query_opt(
            "SELECT list_version,
                    COALESCE(selections_json -> 'adopted_issue_ids' = '[]'::jsonb, false)
             FROM custom_cbl_source_links
             WHERE user_id = $1 AND custom_cbl_list_id = $2",
            &[&user.id(), &list_id],
        )
        .await
        .map_err(db::query_error)?;
    if let Some(row) = link {
        let version: i32 = row.get(0);
        let explicitly_empty: bool = row.get(1);
        if version > 0 || explicitly_empty {
            tx.rollback().await.map_err(db::query_error)?;
            return Ok(false);
        }
    }

    let nodes = repair_issue_nodes(&plan.get::<_, String>(0), &plan.get::<_, String>(1));
    if nodes.is_empty() {
        tx.rollback().await.map_err(db::query_error)?;
        return Ok(false);
    }

    let issue_ids: Vec<i32> = nodes.iter().map(|node| node.issue_id).collect();
    let owned_rows = tx
        .query(
            "SELECT i.id FROM issues i
             JOIN threads t ON t.id = i.thread_id
             WHERE t.user_id = $1 AND i.id = ANY($2::int[])",
            &[&user.id(), &issue_ids],
        )
        .await
        .map_err(db::query_error)?;
    let owned: BTreeSet<i32> = owned_rows.iter().map(|row| row.get(0)).collect();
    let nodes: Vec<RepairIssueNode> = nodes
        .into_iter()
        .filter(|node| owned.contains(&node.issue_id))
        .collect();
    if nodes.is_empty() {
        tx.rollback().await.map_err(db::query_error)?;
        return Ok(false);
    }

    let issue_ids: Vec<i32> = nodes.iter().map(|node| node.issue_id).collect();
    let checkpoints: Vec<bool> = nodes.iter().map(|node| node.is_checkpoint).collect();
    tx.execute(
        r#"
        INSERT INTO custom_cbl_entries
          (list_id, issue_id, position, created_at, is_checkpoint,
           checkpoint_target_issue_ids, gate, skipped)
        SELECT $1, ids.issue_id, (ids.ord - 1)::int, NOW(), ids.is_checkpoint,
               '[]'::json, 'none', false
        FROM unnest($2::int[], $3::boolean[]) WITH ORDINALITY
             AS ids(issue_id, is_checkpoint, ord)
        ON CONFLICT DO NOTHING
        "#,
        &[&list_id, &issue_ids, &checkpoints],
    )
    .await
    .map_err(db::query_error)?;
    tx.execute(
        "UPDATE custom_cbl_lists SET updated_at = NOW() WHERE id = $1",
        &[&list_id],
    )
    .await
    .map_err(db::query_error)?;

    let has_membership: bool = tx
        .query_one(
            "SELECT EXISTS(SELECT 1 FROM reading_plan_issues WHERE plan_id = $1)",
            &[&plan_id],
        )
        .await
        .map_err(db::query_error)?
        .get(0);
    if !has_membership {
        crate::reading_plan_sync::rebuild_plan_issues_from_nodes_json(&tx, plan_id).await?;
    }

    tx.commit().await.map_err(db::query_error)?;
    Ok(true)
}
