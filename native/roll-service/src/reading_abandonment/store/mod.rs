//! PostgreSQL persistence for Reading List abandonment (#6745).
//!
//! One reader-locked transaction computes the canonical scope, reuses an
//! existing queue exclusion group instead of creating duplicates, records the
//! grouped intent/provenance, and applies queue, list-participation, durable
//! collection-exclusion and prerequisite-participation changes atomically.

use super::{
    scope::{self, ComputedScope},
    AbandonmentOperation, AbandonmentRequest, MAX_ABANDONMENT_ISSUES,
};
use crate::{auth::AuthenticatedUser, db, option_inputs, queue_exclusions, ApiError};
use deadpool_postgres::Transaction;
use std::collections::{BTreeMap, BTreeSet};

pub(crate) async fn preview(
    tx: &Transaction<'_>,
    user: AuthenticatedUser,
    list_id: i32,
    request: &AbandonmentRequest,
) -> Result<(ListIdentity, ComputedScope), ApiError> {
    let (list, scope, _) = preview_with_inputs(tx, user, list_id, request).await?;
    Ok((list, scope))
}

async fn preview_with_inputs(
    tx: &Transaction<'_>,
    user: AuthenticatedUser,
    list_id: i32,
    request: &AbandonmentRequest,
) -> Result<(ListIdentity, ComputedScope, option_inputs::OptionInputs), ApiError> {
    let list = load_list(tx, user.id(), list_id).await?;
    let inputs = option_inputs::load_inputs_in_transaction(tx, user).await?;
    let discard_generation = if request.mode == "whole_list" {
        load_unstarted_adoption_discard(tx, user.id(), list_id).await?
    } else {
        None
    };
    let input = load_scope_input(tx, &inputs, &list, discard_generation).await?;
    let scope = scope::compute(&input, &request.mode, request.anchor_issue_id)?;
    if scope.unread_issue_count() as usize > MAX_ABANDONMENT_ISSUES {
        return Err(ApiError::BadRequest(format!(
            "abandonment scope exceeds {MAX_ABANDONMENT_ISSUES} unread issues"
        )));
    }
    Ok((list, scope, inputs))
}

#[derive(Debug)]
pub(crate) enum CommitOutcome {
    Reversible(Box<AbandonmentOperation>),
    Discarded,
}

fn scope_json(scope: &ComputedScope) -> serde_json::Value {
    serde_json::to_value(scope).unwrap_or(serde_json::Value::Null)
}

/// Commit one abandonment. Caller holds the per-reader queue advisory lock.
pub(crate) async fn commit(
    tx: &Transaction<'_>,
    user: AuthenticatedUser,
    list_id: i32,
    request: &AbandonmentRequest,
) -> Result<CommitOutcome, ApiError> {
    // A retry carries the preview token from the durable operation. Resolve it
    // before recomputing: the first commit legitimately changed list entries.
    // The token alone is not enough: a retry is an idempotent replay only
    // when it asks for the same operation (same mode and anchor). A
    // mismatched (mode, anchor) carrying another operation's hash falls
    // through to recompute and validation (400/409) below instead of
    // silently replaying that operation.
    if let Some(expected) = request.expected_scope_hash.as_deref() {
        if let Some(operation_id) = existing_operation(tx, user.id(), list_id, expected).await? {
            let mut existing = load_operation(tx, user.id(), list_id, operation_id, false).await?;
            if existing.mode == request.mode && existing.anchor_issue_id == request.anchor_issue_id
            {
                existing.idempotent = true;
                return Ok(CommitOutcome::Reversible(Box::new(existing)));
            }
        }
    }
    let (list, scope, inputs) = preview_with_inputs(tx, user, list_id, request).await?;
    if let Some(expected) = request.expected_scope_hash.as_deref() {
        if expected != scope.scope_hash {
            return Err(ApiError::Conflict(
                "Reading List changed since the preview; preview again".to_string(),
            ));
        }
    }
    if scope.discards_unstarted_adoption {
        let generation = scope.discard_generation.as_ref().ok_or_else(|| {
            ApiError::Internal("discard generation missing for unstarted adoption".to_string())
        })?;
        discard::discard_unstarted_adoption(tx, user.id(), generation).await?;
        crate::issue_service::refresh_blocked_threads(tx, user.id()).await?;
        // Queue/group/list rows were removed; nothing remains to renormalize for
        // the deleted list itself, but keep the reader queue consistent.
        queue_exclusions::renormalize_active_queue(tx, user.id()).await?;
        return Ok(CommitOutcome::Discarded);
    }
    if let Some(operation_id) =
        existing_operation(tx, user.id(), list_id, &scope.scope_hash).await?
    {
        return Ok(CommitOutcome::Reversible(Box::new(
            load_operation(tx, user.id(), list_id, operation_id, true).await?,
        )));
    }

    let before = option_inputs::validated_contained(inputs)?;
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
    // Dual write (#7652): the typed preview rows alongside the JSON column
    // that #7662 drops.
    preview_rows::write(tx, operation_id, &scope).await?;

    // Durable exclusions and targets are written set-based (no SQL in
    // loops over rows). ON CONFLICT DO NOTHING + RETURNING preserves the
    // previous per-row semantics exactly: only newly inserted exclusions
    // appear in the maps, so a pre-existing (user_id, thread_id) /
    // (user_id, issue_id) exclusion still yields NULL on its target.
    let mut entry_ids = BTreeSet::new();
    let mut issue_targets: Vec<(i32, i32)> = Vec::new();
    for series in &scope.series {
        entry_ids.extend(series.list_entry_ids.iter().copied());
        if series.scope != "series" {
            issue_targets.extend(
                series
                    .excluded_issue_ids
                    .iter()
                    .map(|issue_id| (series.thread_id, *issue_id)),
            );
        }
    }
    let mut thread_exclusions: BTreeMap<i32, i32> = BTreeMap::new();
    if !series_threads.is_empty() {
        let rows = tx
            .query(
                "INSERT INTO collection_exclusions (user_id, thread_id, issue_id, created_at) \
                 SELECT $1, v.thread_id, NULL, NOW() FROM unnest($2::int[]) AS v(thread_id) \
                 ON CONFLICT DO NOTHING RETURNING thread_id, id",
                &[&user.id(), &series_threads],
            )
            .await
            .map_err(db::query_error)?;
        for row in &rows {
            thread_exclusions.insert(row.get(0), row.get(1));
        }
    }
    let mut issue_exclusions: BTreeMap<i32, i32> = BTreeMap::new();
    if !issue_targets.is_empty() {
        let issue_ids: Vec<i32> = issue_targets
            .iter()
            .map(|(_, issue_id)| *issue_id)
            .collect();
        let rows = tx
            .query(
                "INSERT INTO collection_exclusions (user_id, thread_id, issue_id, created_at) \
                 SELECT $1, NULL, v.issue_id, NOW() FROM unnest($2::int[]) AS v(issue_id) \
                 ON CONFLICT DO NOTHING RETURNING issue_id, id",
                &[&user.id(), &issue_ids],
            )
            .await
            .map_err(db::query_error)?;
        for row in &rows {
            issue_exclusions.insert(row.get(0), row.get(1));
        }
    }
    // One bulk INSERT for every target. WITH ORDINALITY + ORDER BY keeps
    // the serial target ids in the scope's series/issue order, matching
    // the previous per-row insertion order.
    let mut target_threads: Vec<i32> = Vec::new();
    let mut target_issues: Vec<Option<i32>> = Vec::new();
    let mut target_scopes: Vec<String> = Vec::new();
    let mut target_exclusions: Vec<Option<i32>> = Vec::new();
    let mut target_active: Vec<bool> = Vec::new();
    for series in &scope.series {
        if series.scope == "series" {
            target_threads.push(series.thread_id);
            target_issues.push(None);
            target_scopes.push("series".to_string());
            target_exclusions.push(thread_exclusions.get(&series.thread_id).copied());
            target_active.push(active_threads.contains(&series.thread_id));
        } else {
            for issue_id in &series.excluded_issue_ids {
                target_threads.push(series.thread_id);
                target_issues.push(Some(*issue_id));
                target_scopes.push("issue".to_string());
                target_exclusions.push(issue_exclusions.get(issue_id).copied());
                target_active.push(false);
            }
        }
    }
    if !target_threads.is_empty() {
        tx.execute(
            "INSERT INTO reading_abandonment_targets \
                 (operation_id, thread_id, issue_id, scope, collection_exclusion_id, was_active_queue) \
             SELECT $1, v.thread_id, v.issue_id, v.scope, v.exclusion_id, v.was_active \
             FROM unnest($2::int[], $3::int[], $4::text[], $5::int[], $6::bool[]) \
                  WITH ORDINALITY AS v(thread_id, issue_id, scope, exclusion_id, was_active, ord) \
             ORDER BY v.ord",
            &[
                &operation_id,
                &target_threads,
                &target_issues,
                &target_scopes,
                &target_exclusions,
                &target_active,
            ],
        )
        .await
        .map_err(db::query_error)?;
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
        let flipped_ids: Vec<i32> = rows.iter().map(|row| row.get(0)).collect();
        if !flipped_ids.is_empty() {
            tx.execute(
                "INSERT INTO reading_abandonment_entries \
                     (operation_id, entry_id, previous_skipped) \
                 SELECT $1, v.entry_id, false FROM unnest($2::int[]) AS v(entry_id)",
                &[&operation_id, &flipped_ids],
            )
            .await
            .map_err(db::query_error)?;
        }
    }

    queue_exclusions::renormalize_active_queue(tx, user.id()).await?;
    // Skipping the last strict member can reactivate natural-series edges.
    // Reject newly cyclic edges before exposing the exclusion or its receipt.
    crate::stop_reading_support::validate_transition_and_refresh_blocked(tx, user, &before).await?;
    Ok(CommitOutcome::Reversible(Box::new(
        load_operation(tx, user.id(), list_id, operation_id, false).await?,
    )))
}

/// Restore one committed abandonment. Caller holds the queue advisory lock.
pub(crate) async fn restore(
    tx: &Transaction<'_>,
    user: AuthenticatedUser,
    list_id: i32,
    operation_id: i32,
) -> Result<AbandonmentOperation, ApiError> {
    let user_id = user.id();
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
            "SELECT id, thread_id, issue_id, scope, collection_exclusion_id, was_active_queue \
             FROM reading_abandonment_targets \
             WHERE operation_id = $1 AND restored_at IS NULL ORDER BY id",
            &[&operation_id],
        )
        .await
        .map_err(db::query_error)?;
    let series_threads: Vec<i32> = targets
        .iter()
        .filter(|row| row.get::<_, &str>(3) == "series" && row.get::<_, bool>(5))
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

    // Return each recorded entry to its previous participation in one
    // set-based UPDATE. An entry is left skipped when a later committed
    // abandonment (not yet restored) also recorded it: that later skip is
    // the newer intent, and restoring this older operation must not undo
    // it. The caller holds the per-reader queue lock, so no newer commit
    // can land between this check and the update.
    tx.execute(
        "UPDATE custom_cbl_entries e SET skipped = a.previous_skipped \
         FROM reading_abandonment_entries a \
         WHERE a.operation_id = $1 AND a.restored_at IS NULL \
           AND e.id = a.entry_id AND e.skipped = true \
           AND NOT EXISTS ( \
               SELECT 1 FROM reading_abandonment_entries later \
               JOIN reading_abandonment_operations lop ON lop.id = later.operation_id \
               WHERE later.entry_id = a.entry_id \
                 AND later.operation_id > a.operation_id \
                 AND later.restored_at IS NULL \
                 AND lop.status = 'committed' AND lop.user_id = $2 AND lop.list_id = $3)",
        &[&operation_id, &user_id, &list_id],
    )
    .await
    .map_err(db::query_error)?;
    tx.execute(
        "UPDATE reading_abandonment_entries SET restored_at = NOW() \
         WHERE operation_id = $1 AND restored_at IS NULL",
        &[&operation_id],
    )
    .await
    .map_err(db::query_error)?;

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
    // Restored exclusions and skipped entries can reintroduce a wait that
    // conflicts with an order added while they were inactive. Do not turn
    // read-path containment into permission to commit that conflicting graph.
    crate::stop_reading_support::validate_and_refresh_blocked(tx, user).await?;
    load_operation(tx, user_id, list_id, operation_id, false).await
}

pub(crate) mod discard;
mod preview_rows;
mod read;
pub(crate) use read::{
    existing_operation, list_operations, load_list, load_operation, load_scope_input,
    load_unstarted_adoption_discard, ListIdentity,
};
