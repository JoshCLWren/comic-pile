//! Current replacement Undo availability for one Reading List.
//!
//! The editor restores Undo from this server projection after a reload or
//! remount. A snapshot is current only while the list still has the exact
//! version the replacement wrote; any newer save or Undo hides it.

use crate::{db, ApiError};

/// The current reversible replacement for one Reading List.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
pub struct ReplacementUndoAvailability {
    pub snapshot_id: i32,
    /// Version token the Undo body must echo as `expected_updated_at`.
    pub expected_updated_at: String,
    pub source_list_id: i32,
    pub source_label: String,
}

/// Load the latest un-undone replacement snapshot that still matches the
/// list's current version. Callers must already have checked list ownership.
pub(crate) async fn current_undo_snapshot(
    conn: &deadpool_postgres::Object,
    user_id: i32,
    list_id: i32,
) -> Result<Option<ReplacementUndoAvailability>, ApiError> {
    let row = conn
        .query_opt(
            r#"
            SELECT s.id, s.after_state_json->>'updated_at', s.source_list_id,
                   COALESCE(sl.name, '')
            FROM custom_cbl_replacement_snapshots s
            LEFT JOIN cbl_source_lists sl ON sl.id = s.source_list_id
            WHERE s.user_id = $1 AND s.list_id = $2 AND s.undone_at IS NULL
              AND s.after_state_json->>'updated_at' IS NOT NULL
              AND (s.after_state_json->>'updated_at')::timestamptz =
                  (SELECT l.updated_at FROM custom_cbl_lists l
                   WHERE l.id = $2 AND l.user_id = $1)
            ORDER BY s.id DESC
            LIMIT 1
            "#,
            &[&user_id, &list_id],
        )
        .await
        .map_err(db::query_error)?;
    Ok(row.map(|row| ReplacementUndoAvailability {
        snapshot_id: row.get(0),
        expected_updated_at: row.get(1),
        source_list_id: row.get(2),
        source_label: row.get(3),
    }))
}
