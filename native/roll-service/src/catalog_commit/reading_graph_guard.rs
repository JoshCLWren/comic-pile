//! Graph guard for catalog mapping commits.

use crate::{auth::AuthenticatedUser, db, ApiError};
use serde_json::Value;

pub(super) use crate::reading_graph::write_guard::shared_catalog::SharedIssueReaders;

pub(super) fn issue_keys(rows: &[Value], provider: &str) -> Vec<String> {
    rows.iter()
        .filter(|row| row.get("provider").and_then(Value::as_str) == Some(provider))
        .filter_map(|row| row["external_id"].as_str().map(str::to_owned))
        .collect()
}

/// Detect when a new series link may remove the acting reader's existing
/// overlap volume key, and capture that graph before applying the link.
pub(super) async fn before_overlap_volume_change(
    tx: &tokio_postgres::Transaction<'_>,
    user: AuthenticatedUser,
    approved_rows: &[Value],
    provider: &str,
    external_id: &str,
) -> Result<Option<crate::option_inputs::OptionInputs>, ApiError> {
    let thread_ids: Vec<i32> = approved_rows
        .iter()
        .filter_map(|row| row.get("thread_id")?.as_i64()?.try_into().ok())
        .collect();
    let affected: bool = tx
        .query_one(
            "SELECT EXISTS (
            SELECT 1 FROM custom_cbl_overlap_decisions d
            JOIN custom_cbl_entries ce ON ce.list_id = d.list_id AND NOT ce.skipped
            JOIN issues i ON i.id = ce.issue_id AND i.merged_into_issue_id IS NULL
            JOIN threads t ON t.id = i.thread_id AND t.user_id = $1
            WHERE d.user_id = $1 AND t.id = ANY($2::int[])
            AND NOT EXISTS (
                SELECT 1 FROM thread_external_series_mappings m
                JOIN external_identities e ON e.id = m.external_identity_id
                WHERE m.thread_id = t.id AND m.status = 'confirmed'
                  AND e.provider = $3 AND e.entity_type = 'series' AND e.external_id = $4
            )
        )",
            &[&user.id(), &thread_ids, &provider, &external_id],
        )
        .await
        .map_err(db::query_error)?
        .get(0);
    if affected {
        return crate::option_inputs::load_inputs_in_transaction(tx, user)
            .await
            .map(Some);
    }
    Ok(None)
}
