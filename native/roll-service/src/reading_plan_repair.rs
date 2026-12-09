//! Read-side repair for a linked continuity Plan whose authoritative Reading
//! List lost its projection while the Plan snapshot retained issue nodes.
//!
//! The Reading List stays the sole read authority. This module only fills a
//! demonstrably missing projection: the linked List has no entries, the Plan
//! still carries issue nodes, and the canonical source link did not record an
//! explicit "adopt nothing" decision.

use crate::{db, reading_plan_sync, ApiError, AppState};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::sync::Arc;

/// Same advisory namespace used by Reading List writes and Plan recovery.
const QUEUE_LOCK_NAMESPACE: i32 = 699001;

/// Materialize the missing Reading List projection for one linked Plan.
///
/// Returns `true` when this call repaired the projection. All reads and writes
/// happen in one transaction, guarded by the reader advisory lock and the same
/// user/Plan row locks CBL adoption takes, so a concurrent reader either waits
/// or observes the complete projection.
pub(crate) async fn repair_missing_list_projection(
    state: &Arc<AppState>,
    user_id: i32,
    plan_id: i32,
    list_id: i32,
) -> Result<bool, ApiError> {
    let mut conn = db::checkout(state).await?;
    let tx = conn
        .build_transaction()
        .isolation_level(tokio_postgres::IsolationLevel::ReadCommitted)
        .start()
        .await
        .map_err(db::query_error)?;

    // Serialize with authored Reading List writers first, then take the row
    // locks in the same order used by adoption: reader, Plan, List.
    tx.execute(
        "SELECT pg_advisory_xact_lock($1,$2)",
        &[&QUEUE_LOCK_NAMESPACE, &user_id],
    )
    .await
    .map_err(db::query_error)?;
    tx.execute("SELECT 1 FROM users WHERE id = $1 FOR UPDATE", &[&user_id])
        .await
        .map_err(db::query_error)?;
    let plan = tx
        .query_opt(
            "SELECT nodes_json::text FROM continuity_plans
             WHERE id = $1 AND user_id = $2 FOR UPDATE",
            &[&plan_id, &user_id],
        )
        .await
        .map_err(db::query_error)?;
    let Some(plan) = plan else {
        tx.rollback().await.map_err(db::query_error)?;
        return Err(ApiError::NotFound("Reading Plan not found".to_string()));
    };
    let list_exists = tx
        .query_opt(
            "SELECT 1 FROM custom_cbl_lists WHERE id = $1 AND user_id = $2 FOR UPDATE",
            &[&list_id, &user_id],
        )
        .await
        .map_err(db::query_error)?
        .is_some();
    if !list_exists {
        tx.rollback().await.map_err(db::query_error)?;
        return Ok(false);
    }

    // A non-empty List is authoritative as-is. Never overwrite authored
    // entries, order, gates, checkpoints or skips.
    let entry_count: i64 = tx
        .query_one(
            "SELECT count(*) FROM custom_cbl_entries WHERE list_id = $1",
            &[&list_id],
        )
        .await
        .map_err(db::query_error)?
        .get(0);
    if entry_count > 0 {
        tx.rollback().await.map_err(db::query_error)?;
        return Ok(false);
    }

    // The canonical source link carries the last committed adoption decision.
    // An explicit empty adopted set means "adopt nothing": an empty List is the
    // intended authority and must not be resurrected from historical nodes.
    let adopt_nothing = tx
        .query_opt(
            "SELECT 1 FROM custom_cbl_source_links
             WHERE user_id = $1 AND custom_cbl_list_id = $2
               AND selections_json -> 'adopted_issue_ids' = '[]'::jsonb
             LIMIT 1",
            &[&user_id, &list_id],
        )
        .await
        .map_err(db::query_error)?
        .is_some();
    if adopt_nothing {
        tx.rollback().await.map_err(db::query_error)?;
        return Ok(false);
    }

    let nodes_json: String = plan.get(0);
    let nodes: Vec<Value> = serde_json::from_str(&nodes_json).unwrap_or_default();
    let entries = entries_from_nodes(&nodes);
    if entries.is_empty() {
        tx.rollback().await.map_err(db::query_error)?;
        return Ok(false);
    }

    tx.execute(
        "INSERT INTO custom_cbl_entries
           (list_id, issue_id, position, created_at, is_checkpoint,
            checkpoint_target_issue_ids, gate, skipped)
         SELECT $1, e.issue_id, e.position, NOW(), e.is_checkpoint,
                e.checkpoint_target_issue_ids::text::json, 'none', false
         FROM jsonb_to_recordset($2::jsonb) AS e(
           issue_id integer, position integer, is_checkpoint boolean,
           checkpoint_target_issue_ids jsonb)
         ON CONFLICT (list_id, issue_id) DO NOTHING",
        &[&list_id, &Value::Array(entries)],
    )
    .await
    .map_err(db::query_error)?;
    tx.execute(
        "UPDATE custom_cbl_lists SET updated_at = NOW() WHERE id = $1 AND user_id = $2",
        &[&list_id, &user_id],
    )
    .await
    .map_err(db::query_error)?;

    // Rebuild normalized membership from the same retained snapshot so the
    // repaired Plan keeps consistent nodes/list/membership state (#6314). No
    // writer compiles rules or edges from it: the Reading List engine is the
    // sole execution model (#3677).
    reading_plan_sync::rebuild_plan_issues_from_nodes_json(&tx, plan_id).await?;

    tx.commit().await.map_err(db::query_error)?;
    Ok(true)
}

/// One entry per issue node, deduplicated by issue id in retained node order.
fn entries_from_nodes(nodes: &[Value]) -> Vec<Value> {
    let mut seen = BTreeSet::new();
    let mut entries = Vec::new();
    for node in nodes {
        if node.get("node_type").and_then(Value::as_str) != Some("issue") {
            continue;
        }
        let Some(issue_id) = node
            .get("ref_id")
            .and_then(Value::as_i64)
            .and_then(|id| i32::try_from(id).ok())
            .filter(|id| *id > 0)
        else {
            continue;
        };
        if !seen.insert(issue_id) {
            continue;
        }
        let Ok(position) = i32::try_from(entries.len()) else {
            break;
        };
        let is_checkpoint = node
            .get("is_checkpoint")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        entries.push(json!({
            "issue_id": issue_id,
            "position": position,
            "is_checkpoint": is_checkpoint,
            "checkpoint_target_issue_ids": checkpoint_targets(node),
        }));
    }
    entries
}

fn checkpoint_targets(node: &Value) -> Vec<i32> {
    let mut targets = Vec::new();
    if let Some(id) = node
        .get("checkpoint_target_ref_id")
        .and_then(Value::as_i64)
        .and_then(|id| i32::try_from(id).ok())
        .filter(|id| *id > 0)
    {
        targets.push(id);
    }
    if let Some(ids) = node
        .get("checkpoint_target_ref_ids")
        .and_then(Value::as_array)
    {
        targets.extend(
            ids.iter()
                .filter_map(Value::as_i64)
                .filter_map(|id| i32::try_from(id).ok())
                .filter(|id| *id > 0),
        );
    }
    targets.sort_unstable();
    targets.dedup();
    targets
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entries_follow_retained_node_order_and_deduplicate_issue_ids() {
        let nodes = vec![
            json!({"id": "b", "node_type": "issue", "ref_id": 2, "position": 5}),
            json!({"id": "thread", "node_type": "thread", "ref_id": 9}),
            json!({"id": "a", "node_type": "issue", "ref_id": 1, "position": 3}),
            json!({"id": "b-again", "node_type": "issue", "ref_id": 2, "position": 7}),
            json!({"id": "invalid", "node_type": "issue", "ref_id": 0}),
        ];
        let entries = entries_from_nodes(&nodes);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0]["issue_id"], 2);
        assert_eq!(entries[0]["position"], 0);
        assert_eq!(entries[1]["issue_id"], 1);
        assert_eq!(entries[1]["position"], 1);
    }

    #[test]
    fn checkpoint_metadata_is_carried_from_the_node() {
        let nodes = vec![json!({
            "id": "a",
            "node_type": "issue",
            "ref_id": 1,
            "is_checkpoint": true,
            "checkpoint_target_ref_ids": [2, 2]
        })];
        let entries = entries_from_nodes(&nodes);
        assert_eq!(entries[0]["is_checkpoint"], true);
        assert_eq!(entries[0]["checkpoint_target_issue_ids"], json!([2]));
    }
}
