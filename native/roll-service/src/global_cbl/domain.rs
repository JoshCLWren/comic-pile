//! Global CBL domain operations: discover, adopt, unadopt and trusted edits.

use super::{
    definition_from, definition_row, entries_for, lock_reader, participation, validate_entries,
    GlobalCblDefinition, GlobalCblDefinitionEdit, GlobalCblReconciliation, GlobalCblSummary,
};
use crate::{db, ApiError, AppState};
use std::sync::Arc;

pub async fn list_definitions(
    state: &Arc<AppState>,
    user_id: i32,
) -> Result<Vec<GlobalCblSummary>, ApiError> {
    let conn = db::checkout(state).await?;
    let rows = conn
        .query(
            "SELECT g.definition_key, g.name, g.description, g.mode, g.revision,
                    g.source_list_id,
                    EXISTS(SELECT 1 FROM global_cbl_adoptions a
                           WHERE a.global_list_id=g.id AND a.user_id=$1),
                    (SELECT count(*)::int FROM global_cbl_entries e WHERE e.global_list_id=g.id)
             FROM global_cbl_lists g ORDER BY lower(g.name), g.definition_key",
            &[&user_id],
        )
        .await
        .map_err(db::query_error)?;
    Ok(rows
        .iter()
        .map(|row| GlobalCblSummary {
            definition_key: row.get(0),
            name: row.get(1),
            description: row.get(2),
            mode: row.get(3),
            revision: row.get(4),
            source_list_id: row.get(5),
            adopted: row.get(6),
            issue_count: row.get(7),
        })
        .collect())
}

/// One global definition and its ordered canonical identity sequence.
pub async fn get_definition(
    state: &Arc<AppState>,
    user_id: i32,
    definition_key: &str,
) -> Result<GlobalCblDefinition, ApiError> {
    let conn = db::checkout(state).await?;
    let row = definition_row(&conn, definition_key, user_id)
        .await?
        .ok_or_else(|| ApiError::NotFound(format!("CBL definition {definition_key} not found")))?;
    let entries = entries_for(&conn, row.0).await?;
    Ok(definition_from(row, entries))
}

/// Materialize the reader's personal participation list for one global
/// definition. The list is owned by the reader so the canonical Reading List
/// execution path keeps working unchanged; its authored shape (sequence, gates,
/// checkpoints, mode) comes from the single shared definition, while the
/// entries resolve to the reader's own issues. Read markers, ratings and queue
/// state are never written here.
async fn fill_participation_entries(
    tx: &deadpool_postgres::Transaction<'_>,
    global_list_id: i64,
    legacy_list_id: i32,
    reader_id: i32,
) -> Result<(), ApiError> {
    tx.execute(
        "DELETE FROM custom_cbl_entries WHERE list_id=$1",
        &[&legacy_list_id],
    )
    .await
    .map_err(db::query_error)?;
    // One set-based statement for the whole authored sequence: no per-entry
    // round trip. Canonical identities resolve to the reader's own issue;
    // unresolved entries keep their durable legacy reference as evidence.
    tx.execute(
        "INSERT INTO custom_cbl_entries
            (list_id, issue_id, position, created_at, is_checkpoint,
             checkpoint_target_issue_ids, gate, skipped)
         SELECT $2, chosen.issue_id, ge.position, NOW(), ge.is_checkpoint,
                ge.checkpoint_target_issue_ids::text::json, ge.gate, ge.skipped
         FROM global_cbl_entries ge
         LEFT JOIN LATERAL (
             SELECT i.id AS issue_id
             FROM issue_external_identity_mappings m
             JOIN issues i ON i.id=m.issue_id
             JOIN threads t ON t.id=i.thread_id AND t.user_id=$3
             WHERE m.external_identity_id=ge.canonical_identity_id
               AND m.status='confirmed'
             ORDER BY m.id LIMIT 1
         ) mapped ON true
         JOIN LATERAL (
             SELECT COALESCE(mapped.issue_id, ge.legacy_issue_id) AS issue_id
         ) chosen ON true
         WHERE ge.global_list_id=$1 AND chosen.issue_id IS NOT NULL",
        &[&global_list_id, &legacy_list_id, &reader_id],
    )
    .await
    .map_err(db::query_error)?;
    Ok(())
}

/// Adopt a shared definition for one reader. This creates only the personal
/// adoption and participation records: it must not touch read markers, ratings,
/// queue or graph rows, and it never changes another reader or the definition.
pub async fn adopt_definition(
    state: &Arc<AppState>,
    user_id: i32,
    definition_key: &str,
) -> Result<GlobalCblDefinition, ApiError> {
    let mut conn = db::checkout(state).await?;
    let tx = conn
        .build_transaction()
        .isolation_level(tokio_postgres::IsolationLevel::ReadCommitted)
        .start()
        .await
        .map_err(db::query_error)?;
    lock_reader(&tx, user_id).await?;
    let row = definition_row(&tx, definition_key, user_id)
        .await?
        .ok_or_else(|| ApiError::NotFound(format!("CBL definition {definition_key} not found")))?;
    let already: bool = tx
        .query_one(
            "SELECT EXISTS(SELECT 1 FROM global_cbl_adoptions
                           WHERE user_id=$1 AND global_list_id=$2)",
            &[&user_id, &row.0],
        )
        .await
        .map_err(db::query_error)?
        .get(0);
    if !already {
        // The participation list is personal and visible to the live Reading
        // List routes (which scope by `custom_cbl_lists.user_id`). Its shape is
        // derived from the global definition, never authored independently.
        let participation = tx
            .query_one(
                "INSERT INTO custom_cbl_lists
                    (user_id, name, description, mode, created_at, updated_at)
                 SELECT $2, g.name, g.description, g.mode, NOW(), NOW()
                 FROM global_cbl_lists g WHERE g.id=$1
                 RETURNING id",
                &[&row.0, &user_id],
            )
            .await
            .map_err(db::query_error)?;
        let list_id: i32 = participation.get(0);
        tx.execute(
            "INSERT INTO global_cbl_adoptions
                (user_id, global_list_id, adopted_at, legacy_list_id)
             VALUES ($1,$2,NOW(),$3) ON CONFLICT (user_id, global_list_id) DO NOTHING",
            &[&user_id, &row.0, &list_id],
        )
        .await
        .map_err(db::query_error)?;
        fill_participation_entries(&tx, row.0, list_id, user_id).await?;
    }
    let entries = entries_for(&tx, row.0).await?;
    tx.commit().await.map_err(db::query_error)?;
    let mut result = definition_from(row, entries);
    result.adopted = true;
    Ok(result)
}

/// Remove only the caller's adoption. The shared definition and every other
/// reader's participation remain untouched.
pub async fn remove_adoption(
    state: &Arc<AppState>,
    user_id: i32,
    definition_key: &str,
) -> Result<(), ApiError> {
    let mut conn = db::checkout(state).await?;
    let tx = conn
        .build_transaction()
        .isolation_level(tokio_postgres::IsolationLevel::ReadCommitted)
        .start()
        .await
        .map_err(db::query_error)?;
    lock_reader(&tx, user_id).await?;
    // Remove only this reader's participation list and adoption. Read markers,
    // ratings and queue rows on those issues are deliberately left untouched.
    tx.execute(
        "DELETE FROM custom_cbl_entries e
         USING global_cbl_adoptions a, global_cbl_lists g
         WHERE e.list_id=a.legacy_list_id AND a.global_list_id=g.id
           AND a.user_id=$1 AND g.definition_key=$2",
        &[&user_id, &definition_key],
    )
    .await
    .map_err(db::query_error)?;
    tx.execute(
        "DELETE FROM custom_cbl_lists l
         USING global_cbl_adoptions a, global_cbl_lists g
         WHERE l.id=a.legacy_list_id AND a.global_list_id=g.id
           AND a.user_id=$1 AND g.definition_key=$2",
        &[&user_id, &definition_key],
    )
    .await
    .map_err(db::query_error)?;
    let deleted = tx
        .execute(
            "DELETE FROM global_cbl_adoptions a USING global_cbl_lists g
             WHERE a.global_list_id=g.id AND a.user_id=$1 AND g.definition_key=$2",
            &[&user_id, &definition_key],
        )
        .await
        .map_err(db::query_error)?;
    tx.commit().await.map_err(db::query_error)?;
    if deleted == 0 {
        return Err(ApiError::NotFound(format!(
            "Adoption of {definition_key} not found"
        )));
    }
    Ok(())
}

pub async fn edit_definition(
    state: &Arc<AppState>,
    user_id: i32,
    definition_key: &str,
    request: &GlobalCblDefinitionEdit,
) -> Result<GlobalCblDefinition, ApiError> {
    let mut conn = db::checkout(state).await?;
    let tx = conn
        .build_transaction()
        .isolation_level(tokio_postgres::IsolationLevel::ReadCommitted)
        .start()
        .await
        .map_err(db::query_error)?;
    lock_reader(&tx, user_id).await?;
    let row = definition_row(&tx, definition_key, user_id)
        .await?
        .ok_or_else(|| ApiError::NotFound(format!("CBL definition {definition_key} not found")))?;
    let trusted: bool = tx
        .query_one(
            "SELECT id=1 OR is_admin FROM users WHERE id=$1",
            &[&user_id],
        )
        .await
        .map_err(db::query_error)?
        .get(0);
    if !trusted {
        return Err(ApiError::Forbidden(
            "Only a trusted author may edit a global CBL definition".to_string(),
        ));
    }
    if row.5 != request.expected_revision {
        return Err(ApiError::Conflict(format!(
            "Definition revision is {}; expected {}",
            row.5, request.expected_revision
        )));
    }
    if let Some(name) = request.name.as_deref() {
        if name.trim().is_empty() || name.chars().count() > 200 {
            return Err(ApiError::BadRequest("Invalid definition name".to_string()));
        }
        tx.execute(
            "UPDATE global_cbl_lists SET name=$2 WHERE id=$1",
            &[&row.0, &name.trim()],
        )
        .await
        .map_err(db::query_error)?;
    }
    if let Some(description) = request.description.as_deref() {
        if description.chars().count() > 2000 {
            return Err(ApiError::BadRequest("Description is too long".to_string()));
        }
        tx.execute(
            "UPDATE global_cbl_lists SET description=$2 WHERE id=$1",
            &[&row.0, &description],
        )
        .await
        .map_err(db::query_error)?;
    }
    if let Some(mode) = request.mode.as_deref() {
        if !matches!(mode, "strict" | "loose") {
            return Err(ApiError::BadRequest("Invalid mode".to_string()));
        }
        tx.execute(
            "UPDATE global_cbl_lists SET mode=$2 WHERE id=$1",
            &[&row.0, &mode],
        )
        .await
        .map_err(db::query_error)?;
    }
    if let Some(entries) = request.entries.as_deref() {
        let entries = validate_entries(entries)?;
        tx.execute(
            "DELETE FROM global_cbl_entries WHERE global_list_id=$1",
            &[&row.0],
        )
        .await
        .map_err(db::query_error)?;
        // Set-based write: one bounded statement for the whole authored
        // sequence, never one INSERT per entry.
        let canonical_ids = entries
            .iter()
            .map(|entry| {
                let (prefix, key) = entry.identity_key.split_once(':').unwrap_or(("", ""));
                let numeric = key.parse::<i32>().map_err(|error| {
                    ApiError::BadRequest(format!("Invalid identity_key: {error}"))
                })?;
                Ok(if prefix == "issue" {
                    None
                } else {
                    Some(numeric)
                })
            })
            .collect::<Result<Vec<Option<i32>>, ApiError>>()?;
        let positions: Vec<i32> = entries.iter().map(|entry| entry.position).collect();
        let identity_keys: Vec<String> = entries
            .iter()
            .map(|entry| entry.identity_key.clone())
            .collect();
        let checkpoints: Vec<bool> = entries.iter().map(|entry| entry.is_checkpoint).collect();
        let checkpoint_targets: Vec<serde_json::Value> = entries
            .iter()
            .map(|entry| {
                serde_json::to_value(&entry.checkpoint_targets).unwrap_or(serde_json::Value::Null)
            })
            .collect();
        let gates: Vec<String> = entries.iter().map(|entry| entry.gate.clone()).collect();
        tx.execute(
            "INSERT INTO global_cbl_entries
                (global_list_id, position, identity_key, canonical_identity_id,
                 series_name, issue_number, is_checkpoint, checkpoint_target_keys, gate)
             SELECT $1, p.position, p.identity_key, p.canonical_id,
                    'Global CBL', p.identity_key, p.is_checkpoint, p.targets, p.gate
             FROM unnest(
                 $2::int[], $3::text[], $4::int[], $5::bool[], $6::jsonb[], $7::text[]
             ) AS p(position, identity_key, canonical_id, is_checkpoint, targets, gate)",
            &[
                &row.0,
                &positions,
                &identity_keys,
                &canonical_ids,
                &checkpoints,
                &checkpoint_targets,
                &gates,
            ],
        )
        .await
        .map_err(db::query_error)?;
    }
    // Shared edits propagate to every reader's participation list in two
    // set-based statements. Only authored fields move; personal read history,
    // ratings and queue state are untouched. The revision fence above and the
    // reader advisory locks serialize concurrent edits and adoptions.
    tx.execute(
        "UPDATE custom_cbl_lists l
         SET name=g.name, description=g.description, mode=g.mode, updated_at=NOW()
         FROM global_cbl_adoptions a, global_cbl_lists g
         WHERE l.id=a.legacy_list_id AND a.global_list_id=g.id AND g.id=$1",
        &[&row.0],
    )
    .await
    .map_err(db::query_error)?;
    tx.execute(
        "DELETE FROM custom_cbl_entries e
         USING global_cbl_adoptions a
         WHERE e.list_id=a.legacy_list_id AND a.global_list_id=$1",
        &[&row.0],
    )
    .await
    .map_err(db::query_error)?;
    tx.execute(
        "INSERT INTO custom_cbl_entries
            (list_id, issue_id, position, created_at, is_checkpoint,
             checkpoint_target_issue_ids, gate, skipped)
         SELECT a.legacy_list_id, chosen.issue_id, ge.position, NOW(),
                ge.is_checkpoint, ge.checkpoint_target_issue_ids::text::json,
                ge.gate, ge.skipped
         FROM global_cbl_entries ge
         JOIN global_cbl_adoptions a ON a.global_list_id=ge.global_list_id
         LEFT JOIN LATERAL (
             SELECT i.id AS issue_id
             FROM issue_external_identity_mappings m
             JOIN issues i ON i.id=m.issue_id
             JOIN threads t ON t.id=i.thread_id AND t.user_id=a.user_id
             WHERE m.external_identity_id=ge.canonical_identity_id
               AND m.status='confirmed'
             ORDER BY m.id LIMIT 1
         ) mapped ON true
         JOIN LATERAL (
             SELECT COALESCE(mapped.issue_id, ge.legacy_issue_id) AS issue_id
         ) chosen ON true
         WHERE ge.global_list_id=$1 AND a.legacy_list_id IS NOT NULL
           AND chosen.issue_id IS NOT NULL",
        &[&row.0],
    )
    .await
    .map_err(db::query_error)?;
    let revision = row.5 + 1;
    tx.execute(
        "UPDATE global_cbl_lists SET revision=$2, updated_at=NOW() WHERE id=$1",
        &[&row.0, &revision],
    )
    .await
    .map_err(db::query_error)?;
    let mut updated = definition_row(&tx, definition_key, user_id)
        .await?
        .ok_or_else(|| ApiError::Internal("Definition vanished during edit".to_string()))?;
    let entries = entries_for(&tx, row.0).await?;
    tx.commit().await.map_err(db::query_error)?;
    updated.5 = revision;
    Ok(definition_from(updated, entries))
}

/// Identity-level reconciliation of one definition against the authoritative
/// user 1 legacy list and recorded conflicts.
pub async fn reconciliation(
    state: &Arc<AppState>,
    definition_key: &str,
) -> Result<GlobalCblReconciliation, ApiError> {
    let conn = db::checkout(state).await?;
    let row = conn
        .query_opt(
            "SELECT g.definition_key, g.revision,
                    COALESCE(r.identity_sequence,''), COALESCE(expected.identity_sequence,''),
                    (SELECT count(*)::int FROM global_cbl_conflicts c
                     WHERE c.definition_key=g.definition_key)
             FROM global_cbl_lists g
             LEFT JOIN global_cbl_reconciliation r ON r.definition_key=g.definition_key
             LEFT JOIN LATERAL (
                 SELECT string_agg(
                            COALESCE('ext:' || ext.external_identity_id::text,
                                     'issue:' || e.issue_id::text),
                            '>' ORDER BY e.position) AS identity_sequence
                 FROM global_cbl_adoptions a
                 JOIN custom_cbl_entries e ON e.list_id=a.legacy_list_id
                 LEFT JOIN LATERAL (
                     SELECT ei.id AS external_identity_id
                     FROM issue_external_identity_mappings m
                     JOIN external_identities ei ON ei.id=m.external_identity_id
                     WHERE m.issue_id=e.issue_id AND m.status='confirmed'
                       AND ei.provider='comicvine' AND ei.entity_type='issue'
                     ORDER BY m.id LIMIT 1
                 ) ext ON true
                 WHERE a.global_list_id=g.id
                   AND a.user_id=(g.provenance_json->>'authoritative_user_id')::integer
             ) expected ON true
             WHERE g.definition_key=$1",
            &[&definition_key],
        )
        .await
        .map_err(db::query_error)?
        .ok_or_else(|| ApiError::NotFound(format!("CBL definition {definition_key} not found")))?;
    let global_sequence: String = row.get(2);
    let legacy_sequence: String = row.get(3);
    Ok(GlobalCblReconciliation {
        definition_key: row.get(0),
        global_sequence: global_sequence.clone(),
        authoritative_legacy_sequence: legacy_sequence.clone(),
        sequences_match: global_sequence == legacy_sequence,
        conflict_count: row.get(4),
        revision: row.get(1),
    })
}
