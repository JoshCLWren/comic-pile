//! Read side of Reading List abandonment (#6745): owner-scoped operation views.

use super::{
    scope::{Commitment, DiscardGeneration, ScopeEntry, ScopeInput, ScopeIssue},
    AbandonmentOperation,
};
use crate::{db, option_inputs, ApiError};
use deadpool_postgres::Transaction;
use std::collections::BTreeMap;
use tokio_postgres::Row;

const OPERATION_COLUMNS: &str = "id, list_id, mode, anchor_issue_id, status, scope_hash, \
    queue_exclusion_group_id, \
    to_char(created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"'), \
    to_char(restored_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"')";

pub(crate) async fn existing_operation(
    tx: &Transaction<'_>,
    user_id: i32,
    list_id: i32,
    scope_hash: &str,
) -> Result<Option<i32>, ApiError> {
    let row = tx
        .query_opt(
            "SELECT id FROM reading_abandonment_operations \
             WHERE user_id = $1 AND list_id = $2 AND scope_hash = $3 AND status = 'committed'",
            &[&user_id, &list_id, &scope_hash],
        )
        .await
        .map_err(db::query_error)?;
    Ok(row.map(|row| row.get(0)))
}

pub(crate) struct ListIdentity {
    pub id: i32,
    pub name: String,
    pub mode: String,
}

pub(crate) async fn load_list(
    tx: &Transaction<'_>,
    user_id: i32,
    list_id: i32,
) -> Result<ListIdentity, ApiError> {
    let row = tx
        .query_opt(
            "SELECT l.id, COALESCE(d.name, l.name), l.mode \
             FROM custom_cbl_lists l \
             LEFT JOIN global_cbl_definition_adoptions a \
                    ON a.custom_cbl_list_id = l.id AND a.user_id = l.user_id \
             LEFT JOIN global_cbl_definitions d ON d.id = a.definition_id \
             WHERE l.id = $1 AND l.user_id = $2",
            &[&list_id, &user_id],
        )
        .await
        .map_err(db::query_error)?
        .ok_or_else(|| ApiError::NotFound("Reading List not found".to_string()))?;
    Ok(ListIdentity {
        id: row.get(0),
        name: row.get(1),
        mode: row.get(2),
    })
}

/// Load the unstarted personal-adoption discard candidate for a whole-list End.
///
/// Returns Some only when the list is a personal shared-CBL adoption with no
/// reading progress. Manual lists and started adoptions return None.
pub(crate) async fn load_unstarted_adoption_discard(
    tx: &Transaction<'_>,
    user_id: i32,
    list_id: i32,
) -> Result<Option<DiscardGeneration>, ApiError> {
    let row = tx
        .query_opt(
            "SELECT a.id, sl.cbl_source_list_id
             FROM global_cbl_definition_adoptions a
             JOIN custom_cbl_source_links sl
               ON sl.custom_cbl_list_id = a.custom_cbl_list_id
              AND sl.user_id = a.user_id
             WHERE a.custom_cbl_list_id = $1
               AND a.user_id = $2
               AND NOT EXISTS (
                   SELECT 1
                   FROM custom_cbl_entries e
                   JOIN issues i ON i.id = e.issue_id
                   WHERE e.list_id = a.custom_cbl_list_id
                     AND i.status = 'read'
               )",
            &[&list_id, &user_id],
        )
        .await
        .map_err(db::query_error)?;
    Ok(row.map(|row| DiscardGeneration {
        adoption_id: row.get(0),
        source_list_id: row.get(1),
        list_id,
    }))
}

/// Load the canonical owner-scoped inputs used by the pure scope computation.
pub(crate) async fn load_scope_input(
    tx: &Transaction<'_>,
    inputs: &option_inputs::OptionInputs,
    list: &ListIdentity,
    discard_generation: Option<DiscardGeneration>,
) -> Result<ScopeInput, ApiError> {
    let entry_rows = tx
        .query(
            "SELECT id, issue_id, position, skipped, gate \
             FROM custom_cbl_entries WHERE list_id = $1 ORDER BY position, id",
            &[&list.id],
        )
        .await
        .map_err(db::query_error)?;
    let issues: Vec<ScopeIssue> = inputs
        .core
        .issues
        .iter()
        .map(|issue| ScopeIssue {
            issue_id: issue.id,
            thread_id: issue.thread_id,
            status: issue.status.clone(),
        })
        .collect();
    let thread_by_issue: BTreeMap<i32, i32> = issues
        .iter()
        .map(|issue| (issue.issue_id, issue.thread_id))
        .collect();
    let mut entries = Vec::with_capacity(entry_rows.len());
    for row in &entry_rows {
        let issue_id: i32 = row.get(1);
        let Some(thread_id) = thread_by_issue.get(&issue_id).copied() else {
            continue;
        };
        entries.push(ScopeEntry {
            entry_id: row.get(0),
            issue_id,
            thread_id,
            position: row.get(2),
            skipped: row.get(3),
            gate: row.get(4),
        });
    }
    let mut commitments = Vec::new();
    for other in &inputs.lists {
        if other.list_id == list.id {
            continue;
        }
        for entry in other.entries.iter().filter(|entry| !entry.skipped) {
            if let Some(thread_id) = thread_by_issue.get(&entry.issue_id).copied() {
                commitments.push(Commitment {
                    kind: "reading_list".to_string(),
                    id: other.list_id,
                    name: other.name.clone(),
                    issue_id: entry.issue_id,
                    thread_id,
                });
            }
        }
    }
    // Canonical protected membership is already covered by the owner-list
    // commitments above. Legacy Plan snapshots/bridges are retired storage
    // (#6509, dropped by #3679) and never protect a scope on their own.
    Ok(ScopeInput {
        list_id: list.id,
        list_name: list.name.clone(),
        list_mode: list.mode.clone(),
        entries,
        issues,
        threads: inputs
            .core
            .threads
            .iter()
            .map(|thread| (thread.id, thread.title.clone()))
            .collect(),
        commitments,
        prerequisites: inputs
            .prerequisites
            .iter()
            .map(|p| (p.source_issue_id, p.target_issue_id))
            .collect(),
        excluded_issue_ids: inputs.excluded_issue_ids.clone(),
        discard_generation,
    })
}

fn assemble(
    row: &Row,
    targets: &[(i32, Option<i32>)],
    entry_ids: Vec<i32>,
    idempotent: bool,
) -> AbandonmentOperation {
    let mut excluded_thread_ids = Vec::new();
    let mut excluded_issue_ids = Vec::new();
    for (thread_id, issue_id) in targets {
        match issue_id {
            Some(issue_id) => excluded_issue_ids.push(*issue_id),
            None => excluded_thread_ids.push(*thread_id),
        }
    }
    AbandonmentOperation {
        id: row.get(0),
        list_id: row.get(1),
        mode: row.get(2),
        anchor_issue_id: row.get(3),
        status: row.get(4),
        scope_hash: row.get(5),
        queue_exclusion_group_id: row.get(6),
        created_at: row.get(7),
        restored_at: row.get(8),
        idempotent,
        excluded_thread_ids,
        excluded_issue_ids,
        skipped_entry_ids: entry_ids,
    }
}

pub(crate) async fn list_operations(
    tx: &Transaction<'_>,
    user_id: i32,
    list_id: i32,
) -> Result<Vec<AbandonmentOperation>, ApiError> {
    load_list(tx, user_id, list_id).await?;
    let rows = tx
        .query(
            &format!(
                "SELECT {OPERATION_COLUMNS} FROM reading_abandonment_operations \
                 WHERE user_id = $1 AND list_id = $2 ORDER BY id DESC"
            ),
            &[&user_id, &list_id],
        )
        .await
        .map_err(db::query_error)?;
    if rows.is_empty() {
        return Ok(Vec::new());
    }
    // Set-based child loading: one query for every operation's targets and
    // one for every entry row, grouped in memory (no SQL in loops). The
    // ORDER BY id keeps each operation's children in insertion order.
    let operation_ids: Vec<i32> = rows.iter().map(|row| row.get(0)).collect();
    let target_rows = tx
        .query(
            "SELECT operation_id, thread_id, issue_id FROM reading_abandonment_targets \
             WHERE operation_id = ANY($1::int[]) ORDER BY id",
            &[&operation_ids],
        )
        .await
        .map_err(db::query_error)?;
    let mut targets_by_operation: BTreeMap<i32, Vec<(i32, Option<i32>)>> = BTreeMap::new();
    for target in &target_rows {
        targets_by_operation
            .entry(target.get(0))
            .or_default()
            .push((target.get(1), target.get(2)));
    }
    let entry_rows = tx
        .query(
            "SELECT operation_id, entry_id FROM reading_abandonment_entries \
             WHERE operation_id = ANY($1::int[]) ORDER BY id",
            &[&operation_ids],
        )
        .await
        .map_err(db::query_error)?;
    let mut entries_by_operation: BTreeMap<i32, Vec<i32>> = BTreeMap::new();
    for entry in &entry_rows {
        entries_by_operation
            .entry(entry.get(0))
            .or_default()
            .push(entry.get(1));
    }
    let mut operations = Vec::with_capacity(rows.len());
    for row in &rows {
        let operation_id: i32 = row.get(0);
        operations.push(assemble(
            row,
            targets_by_operation
                .get(&operation_id)
                .map(Vec::as_slice)
                .unwrap_or(&[]),
            entries_by_operation
                .remove(&operation_id)
                .unwrap_or_default(),
            false,
        ));
    }
    Ok(operations)
}

pub(crate) async fn load_operation(
    tx: &Transaction<'_>,
    user_id: i32,
    list_id: i32,
    operation_id: i32,
    idempotent: bool,
) -> Result<AbandonmentOperation, ApiError> {
    let row = tx
        .query_opt(
            &format!(
                "SELECT {OPERATION_COLUMNS} FROM reading_abandonment_operations \
                 WHERE id = $1 AND user_id = $2 AND list_id = $3"
            ),
            &[&operation_id, &user_id, &list_id],
        )
        .await
        .map_err(db::query_error)?
        .ok_or_else(|| ApiError::NotFound("Abandonment not found".to_string()))?;
    let target_rows = tx
        .query(
            "SELECT thread_id, issue_id FROM reading_abandonment_targets \
             WHERE operation_id = $1 ORDER BY id",
            &[&operation_id],
        )
        .await
        .map_err(db::query_error)?;
    let entry_rows = tx
        .query(
            "SELECT entry_id FROM reading_abandonment_entries \
             WHERE operation_id = $1 ORDER BY id",
            &[&operation_id],
        )
        .await
        .map_err(db::query_error)?;
    let targets: Vec<(i32, Option<i32>)> = target_rows
        .iter()
        .map(|target| (target.get(0), target.get(1)))
        .collect();
    Ok(assemble(
        &row,
        &targets,
        entry_rows.iter().map(|row| row.get(0)).collect(),
        idempotent,
    ))
}
