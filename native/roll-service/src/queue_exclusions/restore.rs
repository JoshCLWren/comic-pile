//! Explicit-id queue restore, split from `queue_exclusions` for the file cap.

use super::{normalize_thread_ids, restore_locked_excluded_ids};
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

/// Remove stop-reading collection exclusions for threads being restored.
///
/// Thread-scope rows are removed directly. Volume-scope rows created by
/// stopReadingSeries are removed only when no other excluded sibling still
/// shares that volume, so restoring one thread does not silently re-admit a
/// sibling series the same stop excluded (#7726).
pub(super) async fn delete_stop_reading_exclusions_for_restored_threads(
    transaction: &deadpool_postgres::Transaction<'_>,
    user_id: i32,
    thread_ids: &[i32],
) -> Result<(), ApiError> {
    if thread_ids.is_empty() {
        return Ok(());
    }
    // #7915: ck_external_identity_provider keeps e.provider lower case.
    // collection_exclusions.provider is guaranteed lower case by its writers,
    // so compare directly.
    transaction
        .execute(
            "DELETE FROM collection_exclusions ce \
             WHERE ce.user_id = $1 \
               AND ( \
                 ce.thread_id = ANY($2::int[]) \
                 OR ( \
                   ce.origin_thread_id = ANY($2::int[]) \
                   AND ce.provider IS NOT NULL AND ce.external_volume_id IS NOT NULL \
                   AND NOT EXISTS ( \
                     SELECT 1 FROM threads t \
                     WHERE t.user_id = $1 AND t.status = 'excluded' AND t.id <> ALL($2::int[]) \
                       AND ( \
                         EXISTS ( \
                           SELECT 1 FROM thread_external_series_mappings m \
                           JOIN external_identities e ON e.id = m.external_identity_id AND e.entity_type = 'series' \
                           WHERE m.thread_id = t.id AND m.status = 'confirmed' \
                             AND e.provider = ce.provider \
                             AND lower(e.external_id) = lower(ce.external_volume_id) \
                         ) \
                         OR EXISTS ( \
                           SELECT 1 FROM catalog_series cs \
                           JOIN external_identities e ON e.id = cs.canonical_external_identity_id \
                           WHERE cs.id = t.catalog_series_id \
                             AND e.provider = ce.provider \
                             AND lower(e.external_id) = lower(ce.external_volume_id) \
                         ) \
                       ) \
                   ) \
                 ) \
               )",
            &[&user_id, &thread_ids],
        )
        .await
        .map_err(db::query_error)?;
    Ok(())
}
