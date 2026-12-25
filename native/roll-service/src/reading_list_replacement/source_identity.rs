//! Resolve shared template references from the exact previewed source, not
//! from a reader's issue number, list position, or old template position.
use super::{db, AdoptionProjection, ApiError, AppState, Arc, HashMap};
use serde::{Deserialize, Serialize};

/// One projected list entry. `gate`/`skipped`/checkpoint intents are carried so
/// an Undo restores the exact stored list rather than just issue membership.
#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct ReplacementEntryView {
    pub issue_id: i32,
    /// Unambiguous catalog identity for an adopted source row, absent on personal extras.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub external_issue_identity_id: Option<i32>,
    pub position: i32,
    pub series_name: String,
    pub issue_number: String,
    pub is_checkpoint: bool,
    #[serde(default)]
    pub checkpoint_target_issue_ids: Vec<i32>,
    pub gate: String,
    pub skipped: bool,
    /// True when the entry was on the list before the reviewed replacement.
    #[serde(default)]
    pub saved: bool,
    /// True when the entry is a reader-added comic absent from the source CBL.
    #[serde(default)]
    pub manual: bool,
}

pub(super) async fn source_identities(
    state: &Arc<AppState>,
    user_id: i32,
    projection: &AdoptionProjection,
) -> Result<HashMap<i32, i32>, ApiError> {
    let conn = db::checkout(state).await?;
    let rows = conn
        .query(
            r#"SELECT p.resolved_issue_id, MIN(e.external_issue_identity_id)
           FROM jsonb_to_recordset($1::jsonb)
                AS p(cbl_entry_id int, resolved_issue_id int, adopted boolean)
           JOIN cbl_source_entries e ON e.id = p.cbl_entry_id AND e.list_id = $2
           JOIN cbl_source_lists sl ON sl.id = e.list_id
             AND sl.content_hash = $3 AND sl.revision_sha = $4
           JOIN issues i ON i.id = p.resolved_issue_id AND i.merged_into_issue_id IS NULL
           JOIN threads t ON t.id = i.thread_id AND t.user_id = $5
           JOIN issue_external_identity_mappings m ON m.issue_id = i.id
             AND m.external_identity_id = e.external_issue_identity_id AND m.status = 'confirmed'
           WHERE p.adopted
           GROUP BY p.resolved_issue_id
           HAVING COUNT(DISTINCT e.external_issue_identity_id) = 1"#,
            &[
                &serde_json::Value::Array(projection.adoption_entries.clone()),
                &projection.source_list_id,
                &projection.content_hash,
                &projection.revision_sha,
                &user_id,
            ],
        )
        .await
        .map_err(db::query_error)?;
    Ok(rows.iter().map(|row| (row.get(0), row.get(1))).collect())
}
