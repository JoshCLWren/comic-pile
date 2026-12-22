//! Explicit-id queue restore, split from `queue_exclusions` for the file cap.

use super::{
    delete_stop_reading_exclusions_for_restored_threads, normalize_thread_ids,
    restore_locked_excluded_ids,
};
use crate::{db, issue_service, queue, ApiError, AppState};

/// Restore a set of excluded threads to the queue in one set-based write.
pub(super) async fn restore_ids(
    state: &AppState,
    user_id: i32,
    thread_ids: Vec<i32>,
) -> Result<Vec<i32>, ApiError> {
    let thread_ids = normalize_thread_ids(thread_ids);
    if thread_ids.is_empty() {
        return Ok(Vec::new());
    }

    let mut connection = db::checkout(state).await?;
    let transaction = connection.transaction().await.map_err(db::query_error)?;
    queue::lock_queue(&transaction, user_id).await?;

    let rows = transaction
        .query(
            "SELECT id FROM threads \
             WHERE user_id = $1 AND id = ANY($2::int[]) AND status = 'excluded' \
             ORDER BY id FOR UPDATE",
            &[&user_id, &thread_ids],
        )
        .await
        .map_err(db::query_error)?;
    let excluded_ids: Vec<i32> = rows.iter().map(|row| row.get(0)).collect();
    if excluded_ids.is_empty() {
        transaction.commit().await.map_err(db::query_error)?;
        return Ok(Vec::new());
    }

    // A queue restore is a full re-entry: clear any stop-reading collection
    // exclusion left behind by stopReadingSeries (#7726).
    delete_stop_reading_exclusions_for_restored_threads(&transaction, user_id, &excluded_ids)
        .await?;
    let restored = restore_locked_excluded_ids(&transaction, user_id, &excluded_ids).await?;
    // Restoring a series brings its original blocking back, so recompute the
    // denormalized flags in the same transaction (#7755).
    issue_service::refresh_blocked_threads(&transaction, user_id).await?;
    transaction.commit().await.map_err(db::query_error)?;
    Ok(restored)
}
