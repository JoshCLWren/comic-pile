//! Read side of Reading List abandonment (#6745): owner-scoped operation views.

use super::{load_list, AbandonmentOperation};
use crate::{db, ApiError};
use deadpool_postgres::Transaction;

pub(crate) async fn existing_operation(
    tx: &Transaction<'_>,
    user_id: i32,
    list_id: i32,
    scope_hash: &str,
) -> Result<Option<i32>, ApiError> {
    let row = tx
        .query_opt(
            "SELECT id FROM reading_abandonment_operations \
             WHERE user_id = $1 AND list_id = $2 AND scope_hash = $3 AND status = 'committed'",
            &[&user_id, &list_id, &scope_hash],
        )
        .await
        .map_err(db::query_error)?;
    Ok(row.map(|row| row.get(0)))
}

pub(crate) async fn list_operations(
    tx: &Transaction<'_>,
    user_id: i32,
    list_id: i32,
) -> Result<Vec<AbandonmentOperation>, ApiError> {
    load_list(tx, user_id, list_id).await?;
    let rows = tx
        .query(
            "SELECT id FROM reading_abandonment_operations \
             WHERE user_id = $1 AND list_id = $2 ORDER BY id DESC",
            &[&user_id, &list_id],
        )
        .await
        .map_err(db::query_error)?;
    let mut operations = Vec::with_capacity(rows.len());
    for row in &rows {
        operations.push(load_operation(tx, user_id, list_id, row.get(0), false).await?);
    }
    Ok(operations)
}

pub(crate) async fn load_operation(
    tx: &Transaction<'_>,
    user_id: i32,
    list_id: i32,
    operation_id: i32,
    idempotent: bool,
) -> Result<AbandonmentOperation, ApiError> {
    let row = tx
        .query_opt(
            "SELECT id, list_id, mode, anchor_issue_id, status, scope_hash, \
                    queue_exclusion_group_id, \
                    to_char(created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"'), \
                    to_char(restored_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') \
             FROM reading_abandonment_operations \
             WHERE id = $1 AND user_id = $2 AND list_id = $3",
            &[&operation_id, &user_id, &list_id],
        )
        .await
        .map_err(db::query_error)?
        .ok_or_else(|| ApiError::NotFound("Abandonment not found".to_string()))?;
    let target_rows = tx
        .query(
            "SELECT thread_id, issue_id FROM reading_abandonment_targets \
             WHERE operation_id = $1 ORDER BY id",
            &[&operation_id],
        )
        .await
        .map_err(db::query_error)?;
    let entry_rows = tx
        .query(
            "SELECT entry_id FROM reading_abandonment_entries \
             WHERE operation_id = $1 ORDER BY id",
            &[&operation_id],
        )
        .await
        .map_err(db::query_error)?;
    let mut excluded_thread_ids = Vec::new();
    let mut excluded_issue_ids = Vec::new();
    for target in &target_rows {
        match target.get::<_, Option<i32>>(1) {
            Some(issue_id) => excluded_issue_ids.push(issue_id),
            None => excluded_thread_ids.push(target.get::<_, i32>(0)),
        }
    }
    Ok(AbandonmentOperation {
        id: row.get(0),
        list_id: row.get(1),
        mode: row.get(2),
        anchor_issue_id: row.get(3),
        status: row.get(4),
        scope_hash: row.get(5),
        queue_exclusion_group_id: row.get(6),
        created_at: row.get(7),
        restored_at: row.get(8),
        idempotent,
        excluded_thread_ids,
        excluded_issue_ids,
        skipped_entry_ids: entry_rows.iter().map(|row| row.get(0)).collect(),
    })
}
