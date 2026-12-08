//! Personal participation projection for global CBL adoptions.
//!
//! Adoption maps ordered definition entries to the reader's own issues in a
//! reader-owned `custom_cbl_list`, and records unresolved entries as durable
//! reader-specific pending references. It never marks issues read or unread,
//! changes ratings, resets a queue, or edits another reader's graph.

use crate::{db, ApiError};
use tokio_postgres::Transaction;

/// Map a definition's authored entries into the reader's personal list and
/// copy unresolved entries into reader-specific pending references.
///
/// Returns `(mapped_entry_count, unresolved_count)`.
pub async fn project_into_list(
    tx: &Transaction<'_>,
    definition_id: i32,
    custom_cbl_list_id: i32,
) -> Result<(i32, i32), ApiError> {
    // Resolved entries: map each authored issue into the reader's participation
    // list as a personal entry (skipped=false, gate inherited from the author).
    let mapped: i64 = tx
        .query_one(
            "WITH inserted AS (
                 INSERT INTO public.custom_cbl_entries
                   (list_id, issue_id, position, created_at, is_checkpoint,
                    checkpoint_target_issue_ids, gate, skipped)
                 SELECT $1, e.issue_id, e.position, NOW(), e.is_checkpoint,
                        e.checkpoint_target_issue_ids::text::json, e.gate, false
                 FROM public.global_cbl_definition_entries e
                 WHERE e.definition_id = $2
                   AND e.issue_id IS NOT NULL
                 RETURNING 1
               )
               SELECT count(*)::int FROM inserted",
            &[&custom_cbl_list_id, &definition_id],
        )
        .await
        .map_err(db::query_error)?
        .get(0);

    // Unresolved entries: reproduce each author-unresolved reference as a
    // durable reader-specific pending reference keyed to this reader's list.
    let unresolved: i64 = tx
        .query_one(
            "WITH inserted AS (
                 INSERT INTO public.global_cbl_definition_unresolved_references
                   (definition_id, custom_cbl_list_id, position,
                    external_issue_identity_id, external_series_identity_id,
                    series_name, issue_number, volume_year, publication_year,
                    evidence_json, created_at)
                 SELECT e.definition_id, $1, e.position,
                        e.external_issue_identity_id, NULL,
                        ur.series_name, ur.issue_number, ur.volume_year,
                        ur.publication_year, ur.evidence_json, NOW()
                 FROM public.global_cbl_definition_entries e
                 JOIN public.global_cbl_definition_unresolved_references ur
                   ON ur.definition_id = e.definition_id
                  AND ur.position = e.position
                 WHERE e.definition_id = $2
                   AND e.issue_id IS NULL
                 RETURNING 1
               )
               SELECT count(*)::int FROM inserted",
            &[&custom_cbl_list_id, &definition_id],
        )
        .await
        .map_err(db::query_error)?
        .get(0);

    Ok((mapped as i32, unresolved as i32))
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
