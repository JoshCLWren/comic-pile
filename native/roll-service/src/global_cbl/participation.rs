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
//! The definition is read once to seed a new reader list. Later template
//! edits do not rebuild existing personal lists.

use crate::{
    db,
    global_cbl::{domain::DefinitionSnapshot, unresolved_evidence},
    reading_list::QUEUE_LOCK_NAMESPACE,
    ApiError,
};
use serde_json::json;
use std::collections::BTreeSet;
use tokio_postgres::Transaction;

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
    gate: String,
    mapped_issue_id: Option<i32>,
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
                   e.gate, resolved.issue_id,
                   authority_issue.issue_number, authority_thread.title
            FROM global_cbl_definition_entries e
            LEFT JOIN LATERAL (
                SELECT i.id AS issue_id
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
            gate: row.get(4),
            mapped_issue_id: row.get(5),
            authority_issue_number: row.get(6),
            authority_series_name: row.get(7),
        })
        .collect())
}

/// Seed one new reader list from the frozen template. The caller has already
/// inserted its personal row; unresolved entries receive durable references.
pub(crate) async fn seed_participation(
    tx: &Transaction<'_>,
    adopter_user_id: i32,
    list_id: i32,
    definition: &DefinitionSnapshot,
) -> Result<i32, ApiError> {
    // Resolution reads the live definition rows; the snapshot supplies the
    // authored header and the canonical entry order. In-memory assembly
    // here performs dedupe only — no SQL per row.
    let resolved = resolve_entries(tx, adopter_user_id, definition.id).await?;

    let mut used_issues: BTreeSet<i32> = BTreeSet::new();
    let mut issue_ids: Vec<i32> = Vec::new();
    let mut positions: Vec<i32> = Vec::new();
    let mut gates: Vec<String> = Vec::new();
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
        issue_ids.push(issue_id);
        positions.push(entry.position);
        gates.push(entry.gate);
    }

    if !issue_ids.is_empty() {
        tx.execute(
            r#"INSERT INTO custom_cbl_entries
                 (list_id, issue_id, "position", created_at, gate, skipped)
               SELECT $1, issue_id, pos, NOW(), gate::varchar(14), false
               FROM unnest($2::int[], $3::int[], $4::text[])
                 AS e(issue_id, pos, gate)"#,
            &[&list_id, &issue_ids, &positions, &gates],
        )
        .await
        .map_err(db::query_error)?;
    }
    if !pending_positions.is_empty() {
        let sql = format!(
            r#"WITH pending AS (
                 SELECT {next_id} AS id, pos, external, series, number, evidence
                 FROM unnest($3::int[], $4::int[], $5::text[], $6::text[], $7::text[])
                   AS e(pos, external, series, number, evidence)
               ), inserted AS (
                 INSERT INTO global_cbl_definition_unresolved_references
                   (id, definition_id, custom_cbl_list_id, "position",
                    external_issue_identity_id, series_name, issue_number, created_at)
                 SELECT id, $1, $2, pos, NULLIF(external, 0),
                        NULLIF(series, ''), NULLIF(number, ''), NOW()
                 FROM pending
                 RETURNING id
               )
               SELECT pending.id, pending.evidence
               FROM pending JOIN inserted USING (id)"#,
            next_id = unresolved_evidence::NEXT_REFERENCE_ID,
        );
        let rows = tx
            .query(
                &sql,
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
        let ids: Vec<i32> = rows.iter().map(|row| row.get(0)).collect();
        let documents: Vec<String> = rows.iter().map(|row| row.get(1)).collect();
        unresolved_evidence::record(tx, &ids, &documents).await?;
    }
    Ok(issue_ids.len() as i32)
}
