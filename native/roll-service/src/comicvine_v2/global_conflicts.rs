//! Durable conflict evidence for refused global ComicVine mapping overwrites
//! (#6518). Kept separate from the write path because the refused transaction
//! must roll back before the losing evidence is recorded.

use super::global_writes::GlobalIssueConflict;
use crate::{db, ApiError};
use serde_json::json;
use tokio_postgres::Transaction;

/// Retain a refused overwrite as durable conflict evidence. Called after the
/// refused transaction has rolled back, so the losing reader's personal rows
/// never become a silent override.
pub async fn record_global_issue_conflict(
    tx: &Transaction<'_>,
    user_id: i32,
    conflict: &GlobalIssueConflict,
) -> Result<(), ApiError> {
    let numeric_id: i32 = conflict
        .competing_external_id
        .parse()
        .map_err(|_| ApiError::Internal("competing ComicVine id is not numeric".to_owned()))?;
    let external_url = format!("https://comicvine.gamespot.com/issue/4000-{numeric_id}/");
    let identity_id: i32 = tx
        .query_one(
            "INSERT INTO external_identities \
                (provider, entity_type, external_id, external_url, metadata_json, \
                 created_at, updated_at) \
             VALUES ('comicvine', 'issue', $1, $2, '{}'::json, now(), now()) \
             ON CONFLICT ON CONSTRAINT uq_external_identity_provider_entity \
             DO UPDATE SET external_url = EXCLUDED.external_url \
             RETURNING id",
            &[&conflict.competing_external_id, &external_url],
        )
        .await
        .map_err(db::query_error)?
        .get(0);
    let evidence = json!({
        "source": "competing_confirmation",
        "user_id": user_id,
        "external_id": conflict.competing_external_id,
    })
    .to_string();
    tx.execute(
        "INSERT INTO global_comicvine_mapping_conflicts \
            (mapping_kind, edition_key, winning_issue_mapping_id, \
             competing_identity_key, competing_external_identity_id, reason, \
             evidence_json, resolved_at, created_at) \
         VALUES ('issue', $1, $2, $3, $4, 'conflicting_confirmation', $5::jsonb, NULL, now()) \
         ON CONFLICT (mapping_kind, edition_key, competing_identity_key) DO NOTHING",
        &[
            &conflict.edition_key,
            &conflict.winning_mapping_id,
            &conflict.competing_identity_key,
            &identity_id,
            &evidence,
        ],
    )
    .await
    .map_err(db::query_error)?;
    Ok(())
}
