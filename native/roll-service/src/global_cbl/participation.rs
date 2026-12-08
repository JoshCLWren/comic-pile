//! Per-reader participation projections for global CBL definitions (#6288).
//!
//! A participation record is the adopter's own `custom_cbl_lists` row plus
//! its entries, linked to the shared definition by an adoption row. The
//! projection maps ordered definition entries to the adopter's own issues:
//! a confirmed external-identity mapping wins, then an issue the adopter
//! personally owns. Entries that resolve to neither become durable
//! reader-specific pending references (`scope = adopter_participation` in
//! the evidence JSON) instead of being dropped or silently omitted.
//!
//! Rebuilding a projection rewrites only authored fields. The reader's
//! personal `skipped` flags are carried over by mapped issue id and overlap
//! decisions (a separate table keyed by list) are never touched, so a
//! trusted definition edit propagates order, mode, checkpoints, and gates
//! without rewriting any reader's personal state.

use crate::{
    db, global_cbl::domain::DefinitionSnapshot, reading_list::QUEUE_LOCK_NAMESPACE, ApiError,
};
use serde_json::json;
use std::collections::{BTreeSet, HashMap};
use tokio_postgres::Transaction;

fn not_found() -> ApiError {
    ApiError::NotFound("Global CBL definition not found".to_string())
}

pub(crate) async fn lock_reader(tx: &Transaction<'_>, user_id: i32) -> Result<(), ApiError> {
    tx.execute(
        "SELECT pg_advisory_xact_lock($1,$2)",
        &[&QUEUE_LOCK_NAMESPACE, &user_id],
    )
    .await
    .map_err(db::query_error)?;
    Ok(())
}

/// One definition entry after adopter resolution.
struct ResolvedEntry {
    definition_entry_id: i32,
    position: i32,
    issue_id: Option<i32>,
    external_issue_identity_id: Option<i32>,
    is_checkpoint: bool,
    gate: String,
    mapped_issue_id: Option<i32>,
    mapped_targets: Vec<i32>,
    authority_issue_number: Option<String>,
    authority_series_name: Option<String>,
}

/// Resolve every definition entry to the adopter's own issue in one
/// set-based statement. External-identity mappings win over the fallback
/// issue reference; adopter ownership is enforced in the join, so another
/// reader's issue can never leak into this projection.
async fn resolve_entries(
    tx: &Transaction<'_>,
    adopter_user_id: i32,
    definition_id: i32,
) -> Result<Vec<ResolvedEntry>, ApiError> {
    let rows = tx
        .query(
            r#"
            SELECT e.id, e."position", e.issue_id, e.external_issue_identity_id,
                   e.is_checkpoint, e.gate, resolved.issue_id,
                   authority_issue.issue_number, authority_thread.title,
                   COALESCE(targets.mapped_targets, '[]'::jsonb)::text
            FROM global_cbl_definition_entries e
            LEFT JOIN LATERAL (
                SELECT i.id
                FROM issues i
                JOIN threads t ON t.id = i.thread_id AND t.user_id = $2
                LEFT JOIN issue_external_identity_mappings m
                  ON m.issue_id = i.id AND m.status = 'confirmed'
                 AND e.external_issue_identity_id IS NOT NULL
                 AND m.external_identity_id = e.external_issue_identity_id
                WHERE (e.external_issue_identity_id IS NOT NULL AND m.issue_id IS NOT NULL)
                   OR i.id = e.issue_id
                ORDER BY (CASE WHEN m.issue_id IS NOT NULL THEN 0 ELSE 1 END), i.id
                LIMIT 1
            ) resolved ON TRUE
            LEFT JOIN issues authority_issue ON authority_issue.id = e.issue_id
            LEFT JOIN threads authority_thread
                   ON authority_thread.id = authority_issue.thread_id
            LEFT JOIN LATERAL (
                SELECT jsonb_agg(mapped ORDER BY ord) AS mapped_targets
                FROM (
                    SELECT rt.issue_id AS mapped, t.ord
                    FROM jsonb_array_elements_text(e.checkpoint_target_issue_ids::jsonb)
                      WITH ORDINALITY AS t(raw, ord)
                    JOIN issues target_issue
                      ON target_issue.id =
                         CASE WHEN t.raw ~ '^[0-9]+$' THEN t.raw::integer END
                    LEFT JOIN LATERAL (
                        SELECT m.external_identity_id
                        FROM issue_external_identity_mappings m
                        WHERE m.issue_id = target_issue.id AND m.status = 'confirmed'
                        ORDER BY m.id LIMIT 1
                    ) ti ON TRUE
                    LEFT JOIN LATERAL (
                        SELECT i.id
                        FROM issues i
                        JOIN threads tt ON tt.id = i.thread_id AND tt.user_id = $2
                        LEFT JOIN issue_external_identity_mappings mm
                          ON mm.issue_id = i.id AND mm.status = 'confirmed'
                         AND ti.external_identity_id IS NOT NULL
                         AND mm.external_identity_id = ti.external_identity_id
                        WHERE (ti.external_identity_id IS NOT NULL AND mm.issue_id IS NOT NULL)
                           OR i.id = target_issue.id
                        ORDER BY (CASE WHEN mm.issue_id IS NOT NULL THEN 0 ELSE 1 END), i.id
                        LIMIT 1
                    ) rt ON TRUE
                    WHERE rt.issue_id IS NOT NULL
                ) mapped_targets
            ) targets ON TRUE
            WHERE e.definition_id = $1
            ORDER BY e."position", e.id
            "#,
            &[&definition_id, &adopter_user_id],
        )
        .await
        .map_err(db::query_error)?;
    Ok(rows
        .iter()
        .map(|row| ResolvedEntry {
            definition_entry_id: row.get(0),
            position: row.get(1),
            issue_id: row.get(2),
            external_issue_identity_id: row.get(3),
            is_checkpoint: row.get(4),
            gate: row.get(5),
            mapped_issue_id: row.get(6),
            authority_issue_number: row.get(7),
            authority_series_name: row.get(8),
            mapped_targets: serde_json::from_str::<Vec<i32>>(&row.get::<_, String>(9))
                .unwrap_or_default(),
        })
        .collect())
}

/// Rebuild one adopter's participation from the frozen definition snapshot.
///
/// Authored name/description/mode and entry order, checkpoints, and gates
/// are rewritten; personal `skipped` flags survive by mapped issue id and
/// overlap decisions are untouched. Unresolved entries are recorded as
/// durable reader-specific pending references. Returns the mapped count.
pub(crate) async fn rebuild_participation(
    tx: &Transaction<'_>,
    adopter_user_id: i32,
    list_id: i32,
    definition: &DefinitionSnapshot,
) -> Result<i32, ApiError> {
    let skipped_rows = tx
        .query(
            "SELECT issue_id, skipped FROM custom_cbl_entries WHERE list_id = $1",
            &[&list_id],
        )
        .await
        .map_err(db::query_error)?;
    let preserved_skipped: HashMap<i32, bool> = skipped_rows
        .iter()
        .map(|row| (row.get(0), row.get(1)))
        .collect();

    tx.execute(
        "UPDATE custom_cbl_lists \
         SET name = $3, description = $4, mode = $5, updated_at = clock_timestamp() \
         WHERE id = $1 AND user_id = $2",
        &[
            &list_id,
            &adopter_user_id,
            &definition.name,
            &definition.description,
            &definition.mode,
        ],
    )
    .await
    .map_err(db::query_error)?;
    tx.execute(
        "DELETE FROM custom_cbl_entries WHERE list_id = $1",
        &[&list_id],
    )
    .await
    .map_err(db::query_error)?;
    tx.execute(
        "DELETE FROM global_cbl_definition_unresolved_references \
         WHERE custom_cbl_list_id = $1 AND evidence_json->>'scope' = 'adopter_participation'",
        &[&list_id],
    )
    .await
    .map_err(db::query_error)?;

    // Resolution reads the live definition rows; the snapshot supplies the
    // authored header and the canonical entry order. In-memory assembly
    // here performs dedupe and checkpoint filtering only — no SQL per row.
    let resolved = resolve_entries(tx, adopter_user_id, definition.id).await?;
    let mapped_issues: BTreeSet<i32> = resolved
        .iter()
        .filter_map(|entry| entry.mapped_issue_id)
        .collect();

    let mut used_issues: BTreeSet<i32> = BTreeSet::new();
    let mut issue_ids: Vec<i32> = Vec::new();
    let mut positions: Vec<i32> = Vec::new();
    let mut checkpoints: Vec<bool> = Vec::new();
    let mut targets: Vec<String> = Vec::new();
    let mut gates: Vec<String> = Vec::new();
    let mut skipped_flags: Vec<bool> = Vec::new();
    let mut pending_positions: Vec<i32> = Vec::new();
    let mut pending_externals: Vec<i32> = Vec::new();
    let mut pending_series: Vec<String> = Vec::new();
    let mut pending_numbers: Vec<String> = Vec::new();
    let mut pending_evidence: Vec<String> = Vec::new();

    for entry in resolved {
        let fresh_issue_id = entry
            .mapped_issue_id
            .filter(|issue_id| used_issues.insert(*issue_id));
        let downgrade_reason = match (entry.mapped_issue_id, fresh_issue_id) {
            (_, Some(_)) => None,
            (Some(_), None) => Some("duplicate_resolved_issue"),
            (None, None) => Some("adopter_issue_not_found"),
        };
        if let Some(reason) = downgrade_reason {
            pending_positions.push(entry.position);
            pending_externals.push(entry.external_issue_identity_id.unwrap_or(0));
            pending_series.push(entry.authority_series_name.clone().unwrap_or_default());
            pending_numbers.push(entry.authority_issue_number.clone().unwrap_or_default());
            pending_evidence.push(
                json!({
                    "scope": "adopter_participation",
                    "reason": reason,
                    "definition_entry_id": entry.definition_entry_id,
                    "definition_issue_id": entry.issue_id,
                    "external_issue_identity_id": entry.external_issue_identity_id,
                })
                .to_string(),
            );
            continue;
        }
        let Some(issue_id) = fresh_issue_id else {
            continue;
        };
        let mut entry_targets: Vec<i32> = Vec::new();
        for target in entry.mapped_targets {
            if mapped_issues.contains(&target) && !entry_targets.contains(&target) {
                entry_targets.push(target);
            }
        }
        issue_ids.push(issue_id);
        positions.push(entry.position);
        checkpoints.push(entry.is_checkpoint);
        targets.push(serde_json::to_string(&entry_targets).unwrap_or_else(|_| "[]".to_string()));
        gates.push(entry.gate);
        skipped_flags.push(preserved_skipped.get(&issue_id).copied().unwrap_or(false));
    }

    if !issue_ids.is_empty() {
        tx.execute(
            r#"INSERT INTO custom_cbl_entries
                 (list_id, issue_id, "position", created_at, is_checkpoint,
                  checkpoint_target_issue_ids, gate, skipped)
               SELECT $1, issue_id, pos, NOW(), is_cp, targets::json,
                      gate::varchar(14), skipped
               FROM unnest($2::int[], $3::int[], $4::bool[], $5::text[], $6::text[], $7::bool[])
                 AS e(issue_id, pos, is_cp, targets, gate, skipped)"#,
            &[
                &list_id,
                &issue_ids,
                &positions,
                &checkpoints,
                &targets,
                &gates,
                &skipped_flags,
            ],
        )
        .await
        .map_err(db::query_error)?;
    }
    if !pending_positions.is_empty() {
        tx.execute(
            r#"INSERT INTO global_cbl_definition_unresolved_references
                 (definition_id, custom_cbl_list_id, "position",
                  external_issue_identity_id, series_name, issue_number, evidence_json, created_at)
               SELECT $1, $2, pos, NULLIF(external, 0),
                      NULLIF(series, ''), NULLIF(number, ''), evidence::jsonb, NOW()
               FROM unnest($3::int[], $4::int[], $5::text[], $6::text[], $7::text[])
                 AS e(pos, external, series, number, evidence)"#,
            &[
                &definition.id,
                &list_id,
                &pending_positions,
                &pending_externals,
                &pending_series,
                &pending_numbers,
                &pending_evidence,
            ],
        )
        .await
        .map_err(db::query_error)?;
    }
    Ok(issue_ids.len() as i32)
}
