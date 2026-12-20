//! Discard an unstarted personal CBL adoption (#7240).
//!
//! Whole-list End for an unstarted adoption removes the adoption's local data
//! instead of creating a reversible stop. Only artifacts proven created by this
//! adoption are deleted; ambiguous provenance is preserved.

use super::super::scope::DiscardGeneration;
use crate::{db, ApiError};
use deadpool_postgres::Transaction;
use serde::Deserialize;

#[derive(Debug, Default, Deserialize)]
struct CreatedArtifacts {
    #[serde(default)]
    issue_ids: Vec<i32>,
    #[serde(default)]
    thread_ids: Vec<i32>,
}

fn parse_created_artifacts(value: Option<serde_json::Value>) -> CreatedArtifacts {
    let Some(value) = value else {
        return CreatedArtifacts::default();
    };
    let artifacts = value
        .get("selections")
        .and_then(|selections| selections.get("created_artifacts"))
        .or_else(|| value.get("created_artifacts"));
    artifacts
        .and_then(|value| serde_json::from_value::<CreatedArtifacts>(value.clone()).ok())
        .unwrap_or_default()
}

fn normalize_ids(ids: Vec<i32>) -> Vec<i32> {
    let mut ids: Vec<i32> = ids.into_iter().filter(|id| *id > 0).collect();
    ids.sort_unstable();
    ids.dedup();
    ids
}

/// Delete an unstarted personal adoption and its adoption-only artifacts.
///
/// Caller holds the per-reader queue advisory lock and runs inside a
/// transaction. Returns `NotFound` when the adoption/list is no longer present
/// for this reader (safe after a concurrent discard).
pub(crate) async fn discard_unstarted_adoption(
    tx: &Transaction<'_>,
    user_id: i32,
    generation: &DiscardGeneration,
) -> Result<(), ApiError> {
    // Lock the owned list row so a concurrent discard/commit cannot race this
    // transaction. The list must still belong to the same adoption generation.
    let list_row = tx
        .query_opt(
            "SELECT l.id
             FROM custom_cbl_lists l
             JOIN global_cbl_definition_adoptions a
               ON a.custom_cbl_list_id = l.id AND a.user_id = l.user_id
             JOIN custom_cbl_source_links sl
               ON sl.custom_cbl_list_id = l.id AND sl.user_id = l.user_id
             WHERE l.id = $1
               AND l.user_id = $2
               AND a.id = $3
               AND sl.cbl_source_list_id = $4
             FOR UPDATE OF l",
            &[
                &generation.list_id,
                &user_id,
                &generation.adoption_id,
                &generation.source_list_id,
            ],
        )
        .await
        .map_err(db::query_error)?;
    let Some(_) = list_row else {
        return Err(ApiError::NotFound("Reading List not found".to_string()));
    };

    // A read that happened after preview makes this no longer an unstarted
    // discard. The caller compares the scope hash and returns 409, but this
    // guard keeps the delete path itself safe.
    let started = tx
        .query_one(
            "SELECT EXISTS (
                SELECT 1
                FROM custom_cbl_entries e
                JOIN issues i ON i.id = e.issue_id
                WHERE e.list_id = $1 AND i.status = 'read'
            )",
            &[&generation.list_id],
        )
        .await
        .map_err(db::query_error)?
        .get::<_, bool>(0);
    if started {
        return Err(ApiError::Conflict(
            "Reading List changed since the preview; preview again".to_string(),
        ));
    }

    let receipt_row = tx
        .query_opt(
            "SELECT response_json
             FROM cbl_adoption_receipts
             WHERE user_id = $1 AND cbl_source_list_id = $2",
            &[&user_id, &generation.source_list_id],
        )
        .await
        .map_err(db::query_error)?;
    let created = parse_created_artifacts(receipt_row.and_then(|row| row.get(0)));
    let created_issue_ids = normalize_ids(created.issue_ids);
    let created_thread_ids = normalize_ids(created.thread_ids);

    // Remove abandonment payload for this list (old reversible stops).
    // Delete collection exclusions created by those operations first; targets
    // hold the exclusion ids. This avoids leaving temporary exclusion state.
    tx.execute(
        "DELETE FROM collection_exclusions ce
         WHERE ce.user_id = $1
           AND ce.id IN (
               SELECT t.collection_exclusion_id
               FROM reading_abandonment_targets t
               JOIN reading_abandonment_operations o ON o.id = t.operation_id
               WHERE o.user_id = $1
                 AND o.list_id = $2
                 AND t.collection_exclusion_id IS NOT NULL
           )",
        &[&user_id, &generation.list_id],
    )
    .await
    .map_err(db::query_error)?;
    tx.execute(
        "DELETE FROM reading_abandonment_entries
         WHERE operation_id IN (
             SELECT id FROM reading_abandonment_operations
             WHERE user_id = $1 AND list_id = $2
         )",
        &[&user_id, &generation.list_id],
    )
    .await
    .map_err(db::query_error)?;
    tx.execute(
        "DELETE FROM reading_abandonment_targets
         WHERE operation_id IN (
             SELECT id FROM reading_abandonment_operations
             WHERE user_id = $1 AND list_id = $2
         )",
        &[&user_id, &generation.list_id],
    )
    .await
    .map_err(db::query_error)?;
    tx.execute(
        "DELETE FROM reading_abandonment_operations
         WHERE user_id = $1 AND list_id = $2",
        &[&user_id, &generation.list_id],
    )
    .await
    .map_err(db::query_error)?;

    // Remove list-owned queue exclusion group state. Clear thread references
    // first; this group belongs only to this reading list.
    tx.execute(
        "UPDATE threads
         SET queue_exclusion_group_id = NULL
         WHERE user_id = $1
           AND queue_exclusion_group_id IN (
               SELECT id FROM queue_exclusion_groups
               WHERE user_id = $1 AND source_kind = 'reading_list' AND source_id = $2
           )",
        &[&user_id, &generation.list_id],
    )
    .await
    .map_err(db::query_error)?;
    tx.execute(
        "DELETE FROM queue_exclusion_groups
         WHERE user_id = $1 AND source_kind = 'reading_list' AND source_id = $2",
        &[&user_id, &generation.list_id],
    )
    .await
    .map_err(db::query_error)?;

    // Delete adoption/list rows. Entries may cascade from the list, but delete
    // them explicitly for clarity and to avoid relying on cascade order.
    tx.execute(
        "DELETE FROM custom_cbl_entries WHERE list_id = $1",
        &[&generation.list_id],
    )
    .await
    .map_err(db::query_error)?;
    tx.execute(
        "DELETE FROM custom_cbl_source_links
         WHERE user_id = $1 AND custom_cbl_list_id = $2 AND cbl_source_list_id = $3",
        &[&user_id, &generation.list_id, &generation.source_list_id],
    )
    .await
    .map_err(db::query_error)?;
    tx.execute(
        "DELETE FROM global_cbl_definition_adoptions
         WHERE id = $1 AND user_id = $2 AND custom_cbl_list_id = $3",
        &[
            &generation.adoption_id,
            &user_id,
            &generation.list_id,
        ],
    )
    .await
    .map_err(db::query_error)?;
    tx.execute(
        "DELETE FROM cbl_adoption_receipts
         WHERE user_id = $1 AND cbl_source_list_id = $2",
        &[&user_id, &generation.source_list_id],
    )
    .await
    .map_err(db::query_error)?;
    tx.execute(
        "DELETE FROM custom_cbl_lists WHERE id = $1 AND user_id = $2",
        &[&generation.list_id, &user_id],
    )
    .await
    .map_err(db::query_error)?;

    // Delete only unread issues proven created by this adoption and not used by
    // any other list, event, rating, session, exclusion, dependency, or history.
    // Ambiguous provenance preserves the comic.
    if !created_issue_ids.is_empty() {
        tx.execute(
            "DELETE FROM issues i
             WHERE i.id = ANY($1::int[])
               AND i.status <> 'read'
               AND NOT EXISTS (
                   SELECT 1 FROM custom_cbl_entries e WHERE e.issue_id = i.id
               )
               AND NOT EXISTS (
                   SELECT 1 FROM events ev WHERE ev.issue_id = i.id
               )
               AND NOT EXISTS (
                   SELECT 1 FROM collection_exclusions ce WHERE ce.issue_id = i.id
               )
               AND NOT EXISTS (
                   SELECT 1 FROM issue_prerequisites ip
                   WHERE ip.source_issue_id = i.id OR ip.target_issue_id = i.id
               )
               AND NOT EXISTS (
                   SELECT 1 FROM issue_read_operation_items roi WHERE roi.issue_id = i.id
               )
               AND NOT EXISTS (
                   SELECT 1 FROM issue_metadata_corrections imc WHERE imc.issue_id = i.id
               )
               AND NOT EXISTS (
                   SELECT 1 FROM dependency_group_memberships dgm WHERE dgm.issue_id = i.id
               )
               AND NOT EXISTS (
                   SELECT 1 FROM continuity_rule_selected_members csm WHERE csm.issue_id = i.id
               )
               AND NOT EXISTS (
                   SELECT 1 FROM continuity_rules cr WHERE cr.checkpoint_issue_id = i.id
               )",
            &[&created_issue_ids],
        )
        .await
        .map_err(db::query_error)?;
    }

    // Delete only empty threads proven created by this adoption. Any remaining
    // issue, list membership, or exclusion preserves the thread.
    if !created_thread_ids.is_empty() {
        tx.execute(
            "DELETE FROM threads t
             WHERE t.id = ANY($1::int[])
               AND t.user_id = $2
               AND NOT EXISTS (
                   SELECT 1 FROM issues i WHERE i.thread_id = t.id
               )
               AND NOT EXISTS (
                   SELECT 1 FROM collection_exclusions ce WHERE ce.thread_id = t.id
               )
               AND NOT EXISTS (
                   SELECT 1 FROM custom_cbl_entries e
                   JOIN issues i ON i.id = e.issue_id
                   WHERE i.thread_id = t.id
               )",
            &[&created_thread_ids, &user_id],
        )
        .await
        .map_err(db::query_error)?;
    }

    Ok(())
}
