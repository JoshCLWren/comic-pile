//! PostgreSQL persistence for Reading List abandonment (#6745).
//!
//! One reader-locked transaction computes the canonical scope, reuses an
//! existing queue exclusion group instead of creating duplicates, records the
//! grouped intent/provenance, and applies queue, list-participation, durable
//! collection-exclusion and prerequisite-participation changes atomically.

use super::{
    scope::{self, ComputedScope, Commitment, ScopeEntry, ScopeInput, ScopeIssue},
    AbandonmentOperation, AbandonmentRequest, MAX_ABANDONMENT_ISSUES,
};
use crate::{auth::AuthenticatedUser, db, option_inputs, queue_exclusions, ApiError};
use std::collections::{BTreeMap, BTreeSet};
use deadpool_postgres::Transaction;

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
            "SELECT id, name, mode FROM custom_cbl_lists WHERE id = $1 AND user_id = $2",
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

/// Load the canonical owner-scoped inputs used by the pure scope computation.
pub(crate) async fn load_scope_input(
    tx: &Transaction<'_>,
    user: AuthenticatedUser,
    list: &ListIdentity,
) -> Result<ScopeInput, ApiError> {
    let inputs = option_inputs::load_inputs_in_transaction(tx, user).await?;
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
    let plan_rows = tx
        .query(
            "SELECT 'reading_plan'::text, p.id, p.name, i.id \
             FROM reading_plan_issues rpi \
             JOIN continuity_plans p ON p.id = rpi.plan_id AND p.user_id = $1 \
             JOIN issues i ON i.id = rpi.issue_id \
             JOIN threads t ON t.id = i.thread_id AND t.user_id = $1 \
             UNION \
             SELECT 'reading_plan'::text, p.id, p.name, e.issue_id \
             FROM reading_plan_sources s \
             JOIN continuity_plans p ON p.id = s.plan_id AND p.user_id = $1 \
             JOIN custom_cbl_entries e ON e.list_id = s.custom_cbl_list_id \
             JOIN custom_cbl_lists l ON l.id = e.list_id AND l.user_id = $1 \
             WHERE NOT e.skipped",
            &[&user.id()],
        )
        .await
        .map_err(db::query_error)?;
    for row in &plan_rows {
        let issue_id: i32 = row.get(3);
        if let Some(thread_id) = thread_by_issue.get(&issue_id).copied() {
            commitments.push(Commitment {
                kind: row.get(0),
                id: row.get(1),
                name: row.get(2),
                issue_id,
                thread_id,
            });
        }
    }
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
        excluded_issue_ids: inputs.excluded_issue_ids,
    })
}

pub(crate) async fn preview(
    tx: &Transaction<'_>,
    user: AuthenticatedUser,
    list_id: i32,
    request: &AbandonmentRequest,
) -> Result<(ListIdentity, ComputedScope), ApiError> {
    let list = load_list(tx, user.id(), list_id).await?;
    let input = load_scope_input(tx, user, &list).await?;
    let scope = scope::compute(&input, &request.mode, request.anchor_issue_id)?;
    if scope.unread_issue_count() as usize > MAX_ABANDONMENT_ISSUES {
        return Err(ApiError::BadRequest(format!(
            "abandonment scope exceeds {MAX_ABANDONMENT_ISSUES} unread issues"
        )));
    }
    Ok((list, scope))
}

fn scope_json(scope: &ComputedScope) -> serde_json::Value {
    serde_json::to_value(scope).unwrap_or(serde_json::Value::Null)
}

async fn existing_operation(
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

async fn insert_collection_exclusion(
    tx: &Transaction<'_>,
    user_id: i32,
    thread_id: Option<i32>,
    issue_id: Option<i32>,
) -> Result<Option<i32>, ApiError> {
    let row = tx
        .query_opt(
            "INSERT INTO collection_exclusions (user_id, thread_id, issue_id, created_at) \
             VALUES ($1, $2, $3, NOW()) ON CONFLICT DO NOTHING RETURNING id",
            &[&user_id, &thread_id, &issue_id],
        )
        .await
        .map_err(db::query_error)?;
    Ok(row.map(|row| row.get(0)))
}

/// Commit one abandonment. Caller holds the per-reader queue advisory lock.
pub(crate) async fn commit(
    tx: &Transaction<'_>,
    user: AuthenticatedUser,
    list_id: i32,
    request: &AbandonmentRequest,
) -> Result<AbandonmentOperation, ApiError> {
    // A retry carries the preview token from the durable operation. Resolve it
    // before recomputing: the first commit legitimately changed list entries.
    if let Some(expected) = request.expected_scope_hash.as_deref() {
        if let Some(operation_id) =
            existing_operation(tx, user.id(), list_id, expected).await?
        {
            return load_operation(tx, user.id(), list_id, operation_id, true).await;
        }
    }
    let (list, scope) = preview(tx, user, list_id, request).await?;
    if let Some(expected) = request.expected_scope_hash.as_deref() {
        if expected != scope.scope_hash {
            return Err(ApiError::Conflict(
                "Reading List changed since the preview; preview again".to_string(),
            ));
        }
    }
    if let Some(operation_id) =
        existing_operation(tx, user.id(), list_id, &scope.scope_hash).await?
    {
        return load_operation(tx, user.id(), list_id, operation_id, true).await;
    }

    let series_threads: Vec<i32> = scope
        .series
        .iter()
        .filter(|series| series.scope == "series")
        .map(|series| series.thread_id)
        .collect();
    let thread_rows = tx
        .query(
            "SELECT id, status, queue_exclusion_group_id FROM threads \
             WHERE user_id = $1 AND id = ANY($2::int[]) ORDER BY id FOR UPDATE",
            &[&user.id(), &series_threads],
        )
        .await
        .map_err(db::query_error)?;
    let active_threads: Vec<i32> = thread_rows
        .iter()
        .filter(|row| row.get::<_, &str>(1) == "active")
        .map(|row| row.get(0))
        .collect();
    let existing_group = tx
        .query_opt(
            "SELECT g.id FROM threads t \
             JOIN queue_exclusion_groups g ON g.id = t.queue_exclusion_group_id \
             WHERE t.user_id = $1 AND t.id = ANY($2::int[]) AND t.status = 'excluded' \
               AND g.source_kind = 'reading_list' AND g.source_id = $3 \
             ORDER BY g.id LIMIT 1",
            &[&user.id(), &series_threads, &list_id],
        )
        .await
        .map_err(db::query_error)?
        .map(|row| row.get::<_, i32>(0));
    let group_id = if active_threads.is_empty() {
        existing_group
    } else if let Some(group_id) = existing_group {
        Some(group_id)
    } else {
        let name: String = list.name.chars().take(500).collect();
        let row = tx
            .query_one(
                "INSERT INTO queue_exclusion_groups (user_id, source_kind, source_id, source_name) \
                 VALUES ($1, 'reading_list', $2, $3) RETURNING id",
                &[&user.id(), &list_id, &name],
            )
            .await
            .map_err(db::query_error)?;
        Some(row.get(0))
    };

    let operation_row = tx
        .query_one(
            "INSERT INTO reading_abandonment_operations \
                 (user_id, list_id, mode, anchor_issue_id, scope_hash, queue_exclusion_group_id, preview) \
             VALUES ($1, $2, $3, $4, $5, $6, $7::json) RETURNING id",
            &[
                &user.id(),
                &list_id,
                &scope.mode,
                &scope.anchor_issue_id,
                &scope.scope_hash,
                &group_id,
                &scope_json(&scope),
            ],
        )
        .await
        .map_err(db::query_error)?;
    let operation_id: i32 = operation_row.get(0);

    let mut entry_ids = BTreeSet::new();
    for series in &scope.series {
        if series.scope == "series" {
            let exclusion_id =
                insert_collection_exclusion(tx, user.id(), Some(series.thread_id), None).await?;
            tx.execute(
                "INSERT INTO reading_abandonment_targets \
                     (operation_id, thread_id, issue_id, scope, collection_exclusion_id) \
                 VALUES ($1, $2, NULL, 'series', $3)",
                &[&operation_id, &series.thread_id, &exclusion_id],
            )
            .await
            .map_err(db::query_error)?;
            entry_ids.extend(series.list_entry_ids.iter().copied());
        } else {
            for issue_id in &series.issue_ids {
                let exclusion_id =
                    insert_collection_exclusion(tx, user.id(), None, Some(*issue_id)).await?;
                tx.execute(
                    "INSERT INTO reading_abandonment_targets \
                         (operation_id, thread_id, issue_id, scope, collection_exclusion_id) \
                     VALUES ($1, $2, $3, 'issue', $4)",
                    &[&operation_id, &series.thread_id, issue_id, &exclusion_id],
                )
                .await
                .map_err(db::query_error)?;
            }
            entry_ids.extend(series.list_entry_ids.iter().copied());
        }
    }

    if !active_threads.is_empty() {
        let Some(group_id) = group_id else {
            return Err(ApiError::Internal(
                "abandonment queue group missing".to_string(),
            ));
        };
        tx.execute(
            "UPDATE threads SET status = 'excluded', queue_position = 0, \
                    queue_position_is_manual = false, queue_exclusion_group_id = $3 \
             WHERE user_id = $1 AND id = ANY($2::int[]) AND status = 'active'",
            &[&user.id(), &active_threads, &group_id],
        )
        .await
        .map_err(db::query_error)?;
    }

    if !entry_ids.is_empty() {
        let ids: Vec<i32> = entry_ids.into_iter().collect();
        let rows = tx
            .query(
                "UPDATE custom_cbl_entries SET skipped = true \
                 WHERE list_id = $1 AND id = ANY($2::int[]) AND skipped = false RETURNING id",
                &[&list_id, &ids],
            )
            .await
            .map_err(db::query_error)?;
        for row in &rows {
            tx.execute(
                "INSERT INTO reading_abandonment_entries \
                     (operation_id, entry_id, previous_skipped) VALUES ($1, $2, false)",
                &[&operation_id, &row.get::<_, i32>(0)],
            )
            .await
            .map_err(db::query_error)?;
        }
    }

    queue_exclusions::renormalize_active_queue(tx, user.id()).await?;
    load_operation(tx, user.id(), list_id, operation_id, false).await
}

/// Restore one committed abandonment. Caller holds the queue advisory lock.
pub(crate) async fn restore(
    tx: &Transaction<'_>,
    user_id: i32,
    list_id: i32,
    operation_id: i32,
) -> Result<AbandonmentOperation, ApiError> {
    let row = tx
        .query_opt(
            "SELECT status, queue_exclusion_group_id \
             FROM reading_abandonment_operations \
             WHERE id = $1 AND user_id = $2 AND list_id = $3 FOR UPDATE",
            &[&operation_id, &user_id, &list_id],
        )
        .await
        .map_err(db::query_error)?
        .ok_or_else(|| ApiError::NotFound("Abandonment not found".to_string()))?;
    let status: String = row.get(0);
    if status == "restored" {
        return load_operation(tx, user_id, list_id, operation_id, true).await;
    }
    let group_id: Option<i32> = row.get(1);

    let targets = tx
        .query(
            "SELECT id, thread_id, issue_id, scope, collection_exclusion_id \
             FROM reading_abandonment_targets \
             WHERE operation_id = $1 AND restored_at IS NULL ORDER BY id",
            &[&operation_id],
        )
        .await
        .map_err(db::query_error)?;
    let series_threads: Vec<i32> = targets
        .iter()
        .filter(|row| row.get::<_, &str>(3) == "series")
        .map(|row| row.get(1))
        .collect();
    if let Some(group_id) = group_id {
        if !series_threads.is_empty() {
            let rows = tx
                .query(
                    "SELECT id FROM threads \
                     WHERE user_id = $1 AND id = ANY($2::int[]) AND status = 'excluded' \
                       AND queue_exclusion_group_id = $3 ORDER BY id FOR UPDATE",
                    &[&user_id, &series_threads, &group_id],
                )
                .await
                .map_err(db::query_error)?;
            let ids: Vec<i32> = rows.iter().map(|row| row.get(0)).collect();
            queue_exclusions::restore_locked_excluded_ids(tx, user_id, &ids).await?;
        }
    }

    let exclusion_ids: Vec<i32> = targets
        .iter()
        .filter_map(|row| row.get::<_, Option<i32>>(4))
        .collect();
    if !exclusion_ids.is_empty() {
        tx.execute(
            "DELETE FROM collection_exclusions WHERE user_id = $1 AND id = ANY($2::int[])",
            &[&user_id, &exclusion_ids],
        )
        .await
        .map_err(db::query_error)?;
    }

    let entries = tx
        .query(
            "SELECT id, entry_id, previous_skipped FROM reading_abandonment_entries \
             WHERE operation_id = $1 AND restored_at IS NULL ORDER BY id",
            &[&operation_id],
        )
        .await
        .map_err(db::query_error)?;
    for entry in &entries {
        let entry_id: i32 = entry.get(1);
        let previous: bool = entry.get(2);
        tx.execute(
            "UPDATE custom_cbl_entries SET skipped = $2 \
             WHERE id = $1 AND skipped = true",
            &[&entry_id, &previous],
        )
        .await
        .map_err(db::query_error)?;
        tx.execute(
            "UPDATE reading_abandonment_entries SET restored_at = NOW() WHERE id = $1",
            &[&entry.get::<_, i32>(0)],
        )
        .await
        .map_err(db::query_error)?;
    }

    tx.execute(
        "UPDATE reading_abandonment_targets SET restored_at = NOW() \
         WHERE operation_id = $1 AND restored_at IS NULL",
        &[&operation_id],
    )
    .await
    .map_err(db::query_error)?;
    tx.execute(
        "UPDATE reading_abandonment_operations \
         SET status = 'restored', restored_at = NOW() WHERE id = $1",
        &[&operation_id],
    )
    .await
    .map_err(db::query_error)?;
    queue_exclusions::renormalize_active_queue(tx, user_id).await?;
    load_operation(tx, user_id, list_id, operation_id, false).await
}

pub(crate) async fn list_operations(
    tx: &Transaction<'_>,
    user_id: i32,
    list_id: i32,
) -> Result<Vec<AbandonmentOperation>, ApiError> {
    load_list(tx, user_id, list_id).await?;
    let rows = tx
        .query(
            "SELECT id FROM reading_abandonment_operations \
             WHERE user_id = $1 AND list_id = $2 ORDER BY id DESC",
            &[&user_id, &list_id],
        )
        .await
        .map_err(db::query_error)?;
    let mut operations = Vec::with_capacity(rows.len());
    for row in &rows {
        operations.push(load_operation(tx, user_id, list_id, row.get(0), false).await?);
    }
    Ok(operations)
}

async fn load_operation(
    tx: &Transaction<'_>,
    user_id: i32,
    list_id: i32,
    operation_id: i32,
    idempotent: bool,
) -> Result<AbandonmentOperation, ApiError> {
    let row = tx
        .query_opt(
            "SELECT id, list_id, mode, anchor_issue_id, status, scope_hash, \
                    queue_exclusion_group_id, \
                    to_char(created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"'), \
                    to_char(restored_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') \
             FROM reading_abandonment_operations \
             WHERE id = $1 AND user_id = $2 AND list_id = $3",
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
    let mut excluded_thread_ids = Vec::new();
    let mut excluded_issue_ids = Vec::new();
    for target in &target_rows {
        match target.get::<_, Option<i32>>(1) {
            Some(issue_id) => excluded_issue_ids.push(issue_id),
            None => excluded_thread_ids.push(target.get::<_, i32>(0)),
        }
    }
    Ok(AbandonmentOperation {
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
        skipped_entry_ids: entry_rows.iter().map(|row| row.get(0)).collect(),
    })
}
