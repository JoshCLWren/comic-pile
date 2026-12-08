//! Personal participation projection for global CBL adoptions.
//!
//! Adoption maps ordered definition entries to the reader's own issues in a
//! reader-owned `custom_cbl_list`, and records unresolved entries as durable
//! reader-specific pending references. It never marks issues read or unread,
//! changes ratings, resets a queue, or edits another reader's graph.
//!
//! Definition edits are propagated back into every adopter's personal list by
//! [`sync_definition_into_adoptions`]. Authored fields (name, description, mode,
//! order, checkpoints and gates) are copied from the canonical definition;
//! personal fields (each entry's `skipped` flag and the reader's overlap
//! decisions) are never touched.

use crate::{db, ApiError};
use tokio_postgres::Transaction;

/// Resolves each adopter's entries to that reader's own issues.
///
/// A definition entry resolves through its canonical external identity first
/// (the reader's confirmed issue mapping), falling back to the local issue only
/// when the reader owns it. `reader_issue_id` is `NULL` when the entry remains
/// unresolved for that reader.
const ADOPTER_RESOLVED_CTE: &str = r#"
WITH resolved AS (
    SELECT
        a.custom_cbl_list_id AS list_id,
        a.user_id,
        e.position,
        e.external_issue_identity_id,
        e.is_checkpoint,
        e.checkpoint_target_issue_ids,
        e.gate,
        COALESCE(
            (
                SELECT m.issue_id
                FROM public.issue_external_identity_mappings m
                JOIN public.issues i ON i.id = m.issue_id
                JOIN public.threads t ON t.id = i.thread_id
                WHERE e.external_issue_identity_id IS NOT NULL
                  AND m.external_identity_id = e.external_issue_identity_id
                  AND m.status = 'confirmed'
                  AND t.user_id = a.user_id
                ORDER BY m.id
                LIMIT 1
            ),
            (
                SELECT i.id
                FROM public.issues i
                JOIN public.threads t ON t.id = i.thread_id
                WHERE i.id = e.issue_id
                  AND t.user_id = a.user_id
                LIMIT 1
            )
        ) AS reader_issue_id
    FROM public.global_cbl_definition_adoptions a
    JOIN public.global_cbl_definition_entries e
      ON e.definition_id = a.definition_id
    WHERE a.definition_id = $1
)
"#;

/// Lock the definition row before any adoption/edits touch participation.
///
/// Returns `(authority_user_id, name, mode)`. Callers run inside a transaction.
pub async fn lock_definition(
    tx: &Transaction<'_>,
    definition_id: i32,
) -> Result<(i32, String, String), ApiError> {
    let row = tx
        .query_opt(
            "SELECT authority_user_id, name, mode
             FROM public.global_cbl_definitions
             WHERE id = $1
             FOR UPDATE",
            &[&definition_id],
        )
        .await
        .map_err(db::query_error)?;
    let Some(row) = row else {
        return Err(ApiError::NotFound("Definition not found".to_string()));
    };
    Ok((row.get(0), row.get(1), row.get(2)))
}

/// Reconcile every adopter's participation list with the canonical definition.
///
/// The definition row must already be locked by the caller. Affected reader
/// lists are locked next in ascending id order (definition first, then readers),
/// so concurrent adoption/edit/removal transactions serialize deterministically.
/// Authored name, description, mode, order, checkpoints and gates are copied;
/// personal `skipped` flags and overlap decisions are preserved untouched.
pub async fn sync_definition_into_adoptions(
    tx: &Transaction<'_>,
    definition_id: i32,
) -> Result<(), ApiError> {
    let definition = tx
        .query_one(
            "SELECT name, description, mode FROM public.global_cbl_definitions WHERE id = $1",
            &[&definition_id],
        )
        .await
        .map_err(db::query_error)?;
    let name: String = definition.get(0);
    let description: Option<String> = definition.get(1);
    let mode: String = definition.get(2);

    // Deterministic reader lock order: definition FOR UPDATE (done by the
    // caller), then affected personal lists in ascending id order.
    tx.query(
        "SELECT l.id
         FROM public.custom_cbl_lists l
         WHERE l.id IN (
             SELECT a.custom_cbl_list_id
             FROM public.global_cbl_definition_adoptions a
             WHERE a.definition_id = $1
         )
         ORDER BY l.id
         FOR UPDATE",
        &[&definition_id],
    )
    .await
    .map_err(db::query_error)?;

    // Authored list metadata. `overlap_decisions_updated_at` is deliberately
    // left alone so overlap decisions keep their personal version token.
    tx.execute(
        "UPDATE public.custom_cbl_lists l
         SET name = $2, description = $3, mode = $4, updated_at = NOW()
         WHERE l.id IN (
             SELECT a.custom_cbl_list_id
             FROM public.global_cbl_definition_adoptions a
             WHERE a.definition_id = $1
         )",
        &[&definition_id, &name, &description, &mode],
    )
    .await
    .map_err(db::query_error)?;

    // Drop personal entries that the definition no longer maps for the reader.
    tx.execute(
        &format!(
            "{ADOPTER_RESOLVED_CTE}
             DELETE FROM public.custom_cbl_entries ce
             WHERE ce.list_id IN (SELECT list_id FROM resolved)
               AND NOT EXISTS (
                   SELECT 1
                   FROM resolved r
                   WHERE r.list_id = ce.list_id
                     AND r.reader_issue_id IS NOT NULL
                     AND r.reader_issue_id = ce.issue_id
               )"
        ),
        &[&definition_id],
    )
    .await
    .map_err(db::query_error)?;

    // Move surviving positions out of the authored range so the authored order
    // can be applied without tripping (list_id, position).
    tx.execute(
        &format!(
            "{ADOPTER_RESOLVED_CTE}
             UPDATE public.custom_cbl_entries ce
             SET position = -ce.position
             WHERE ce.list_id IN (SELECT DISTINCT list_id FROM resolved)"
        ),
        &[&definition_id],
    )
    .await
    .map_err(db::query_error)?;

    // Apply authored order, checkpoints and gates. `skipped` is intentionally
    // absent from both the insert column list and the DO UPDATE target.
    tx.execute(
        &format!(
            "{ADOPTER_RESOLVED_CTE}
             INSERT INTO public.custom_cbl_entries
               (list_id, issue_id, position, created_at, is_checkpoint,
                checkpoint_target_issue_ids, gate, skipped)
             SELECT DISTINCT ON (r.list_id, r.reader_issue_id)
                    r.list_id, r.reader_issue_id, r.position, NOW(),
                    r.is_checkpoint, r.checkpoint_target_issue_ids, r.gate, false
             FROM resolved r
             WHERE r.reader_issue_id IS NOT NULL
             ORDER BY r.list_id, r.reader_issue_id, r.position
             ON CONFLICT (list_id, issue_id) DO UPDATE
             SET position = EXCLUDED.position,
                 is_checkpoint = EXCLUDED.is_checkpoint,
                 checkpoint_target_issue_ids = EXCLUDED.checkpoint_target_issue_ids,
                 gate = EXCLUDED.gate"
        ),
        &[&definition_id],
    )
    .await
    .map_err(db::query_error)?;

    // Rebuild durable reader-specific pending references for unresolved entries.
    tx.execute(
        &format!(
            "{ADOPTER_RESOLVED_CTE}
             DELETE FROM public.global_cbl_definition_unresolved_references ur
             WHERE ur.custom_cbl_list_id IN (SELECT list_id FROM resolved)"
        ),
        &[&definition_id],
    )
    .await
    .map_err(db::query_error)?;

    tx.execute(
        &format!(
            "{ADOPTER_RESOLVED_CTE}
             INSERT INTO public.global_cbl_definition_unresolved_references
               (definition_id, custom_cbl_list_id, position,
                external_issue_identity_id, external_series_identity_id,
                series_name, issue_number, volume_year, publication_year,
                evidence_json, created_at)
             SELECT
                $1, r.list_id, r.position,
                COALESCE(r.external_issue_identity_id, src.external_issue_identity_id),
                src.external_series_identity_id, src.series_name, src.issue_number,
                src.volume_year, src.publication_year,
                COALESCE(
                    src.evidence_json,
                    jsonb_build_object(
                        'source', 'global_cbl_definition_entry',
                        'reason', 'unresolved_for_reader'
                    )
                ),
                NOW()
             FROM resolved r
             LEFT JOIN LATERAL (
                 SELECT ur.external_issue_identity_id,
                        ur.external_series_identity_id, ur.series_name,
                        ur.issue_number, ur.volume_year, ur.publication_year,
                        ur.evidence_json
                 FROM public.global_cbl_definition_unresolved_references ur
                 WHERE ur.definition_id = $1
                   AND ur.position = r.position
                   AND ur.custom_cbl_list_id IS DISTINCT FROM r.list_id
                 ORDER BY ur.id
                 LIMIT 1
             ) src ON TRUE
             WHERE r.reader_issue_id IS NULL"
        ),
        &[&definition_id],
    )
    .await
    .map_err(db::query_error)?;

    Ok(())
}

/// Count the reader's mapped entries and durable pending references.
pub async fn participation_counts(
    tx: &Transaction<'_>,
    custom_cbl_list_id: i32,
) -> Result<(i32, i32), ApiError> {
    let row = tx
        .query_one(
            "SELECT
                 (SELECT count(*)::int
                  FROM public.custom_cbl_entries
                  WHERE list_id = $1) AS mapped_entry_count,
                 (SELECT count(*)::int
                  FROM public.global_cbl_definition_unresolved_references
                  WHERE custom_cbl_list_id = $1) AS unresolved_count",
            &[&custom_cbl_list_id],
        )
        .await
        .map_err(db::query_error)?;
    Ok((row.get(0), row.get(1)))
}

/// Undo a reader's participation projection for one adoption: remove the
/// personal entries and pending references, leaving the shared definition and
/// every other adopter untouched.
pub async fn unproject_from_list(
    tx: &Transaction<'_>,
    custom_cbl_list_id: i32,
) -> Result<(), ApiError> {
    tx.execute(
        "DELETE FROM public.global_cbl_definition_unresolved_references
         WHERE custom_cbl_list_id = $1",
        &[&custom_cbl_list_id],
    )
    .await
    .map_err(db::query_error)?;
    tx.execute(
        "DELETE FROM public.custom_cbl_entries WHERE list_id = $1",
        &[&custom_cbl_list_id],
    )
    .await
    .map_err(db::query_error)?;
    Ok(())
}
