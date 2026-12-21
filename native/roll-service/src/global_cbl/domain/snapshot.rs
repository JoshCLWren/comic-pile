//! Snapshot reads for the participation builder and definition mutations.

use crate::{db, ApiError};
use tokio_postgres::Transaction;

use super::DefinitionSnapshot;

/// Snapshot read for the participation builder (no revision needed there).
pub(crate) async fn load_snapshot_for_participation(
    tx: &Transaction<'_>,
    definition_id: i32,
) -> Result<Option<DefinitionSnapshot>, ApiError> {
    Ok(load_snapshot(tx, definition_id, false)
        .await?
        .map(|(snapshot, _revision)| snapshot))
}

pub(crate) async fn load_snapshot(
    tx: &Transaction<'_>,
    definition_id: i32,
    for_update: bool,
) -> Result<Option<(DefinitionSnapshot, String)>, ApiError> {
    // The lock suffix is one of two literals chosen above, never caller text.
    let lock = if for_update { " FOR UPDATE" } else { "" };
    let row = tx
        .query_opt(
            &format!(
                "SELECT id, name, description, mode, authority_user_id, \
                        updated_at::text \
                 FROM global_cbl_definitions WHERE id = $1{lock}"
            ),
            &[&definition_id],
        )
        .await
        .map_err(db::query_error)?;
    let Some(row) = row else {
        return Ok(None);
    };
    let revision: String = row.get(5);
    Ok(Some((
        DefinitionSnapshot {
            id: row.get(0),
            name: row.get(1),
            description: row.get(2),
            mode: row.get(3),
            authority_user_id: row.get(4),
        },
        revision,
    )))
}
