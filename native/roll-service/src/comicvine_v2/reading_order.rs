//! Reading-order placement shared by the single-issue and series imports. Split from `comicvine_v2.rs` (#7428).

use super::*;

// ---------------------------------------------------------------------------
// Reading-order placement shared by the single-issue import (chunk D, handler
// in `issue_import`) and the series import (chunk E), plus the confirmed
// series-mapping lookup both of them reuse.
// ---------------------------------------------------------------------------

/// 1-based insertion position between neighbor anchors. Mirrors the Python
/// `resolve_anchored_position` rules exactly.
pub(super) fn resolve_anchored_position(
    positions: &HashMap<i32, i32>,
    before: Option<i32>,
    after: Option<i32>,
    total_items: usize,
) -> i32 {
    let before_pos = before.and_then(|id| positions.get(&id)).copied();
    let after_pos = after.and_then(|id| positions.get(&id)).copied();
    match (before_pos, after_pos) {
        (Some(b), Some(a)) if b < a => a,
        (Some(b), _) => b + 1,
        (None, Some(a)) => a,
        (None, None) => (total_items + 1) as i32,
    }
}

/// Verify that a reading order belongs to the caller.
pub(super) async fn owned_reading_order(
    tx: &Transaction<'_>,
    user: i32,
    order_id: i32,
) -> Result<(), ApiError> {
    let exists = tx
        .query_opt(
            "SELECT id FROM reading_orders WHERE id = $1 AND user_id = $2",
            &[&order_id, &user],
        )
        .await
        .map_err(db::query_error)?
        .is_some();
    if exists {
        Ok(())
    } else {
        Err(not_found(format!("Reading order {order_id} not found")))
    }
}

/// Shift an existing reading order and insert the new thread at `target_pos`
/// (Python `apply_insert`: a thread already in the order is moved, not
/// duplicated).
pub(super) async fn insert_into_reading_order(
    tx: &Transaction<'_>,
    order_id: i32,
    thread_id: i32,
    target_pos: i32,
) -> Result<(), ApiError> {
    let current: Option<i32> = tx
        .query_opt(
            "SELECT position FROM reading_order_items \
             WHERE reading_order_id = $1 AND thread_id = $2 ORDER BY id LIMIT 1",
            &[&order_id, &thread_id],
        )
        .await
        .map_err(db::query_error)?
        .map(|row| row.get(0));
    if let Some(old_pos) = current {
        if old_pos < target_pos {
            tx.execute(
                "UPDATE reading_order_items SET position = position - 1 \
                 WHERE reading_order_id = $1 AND thread_id <> $2 \
                   AND position > $3 AND position <= $4",
                &[&order_id, &thread_id, &old_pos, &target_pos],
            )
            .await
            .map_err(db::query_error)?;
        } else if target_pos < old_pos {
            tx.execute(
                "UPDATE reading_order_items SET position = position + 1 \
                 WHERE reading_order_id = $1 AND thread_id <> $2 \
                   AND position >= $3 AND position < $4",
                &[&order_id, &thread_id, &target_pos, &old_pos],
            )
            .await
            .map_err(db::query_error)?;
        }
        tx.execute(
            "UPDATE reading_order_items SET position = $3 \
             WHERE reading_order_id = $1 AND thread_id = $2",
            &[&order_id, &thread_id, &target_pos],
        )
        .await
        .map_err(db::query_error)?;
    } else {
        tx.execute(
            "UPDATE reading_order_items SET position = position + 1 \
             WHERE reading_order_id = $1 AND position >= $2",
            &[&order_id, &target_pos],
        )
        .await
        .map_err(db::query_error)?;
        tx.execute(
            "INSERT INTO reading_order_items (reading_order_id, thread_id, position) \
             VALUES ($1, $2, $3)",
            &[&order_id, &thread_id, &target_pos],
        )
        .await
        .map_err(db::query_error)?;
    }
    Ok(())
}

/// Owned threads confirmed to one ComicVine volume, deduplicated in mapping
/// order. Series import and single-issue import share this lookup.
pub(super) async fn confirmed_series_threads(
    tx: &Transaction<'_>,
    user_id: i32,
    volume_id: i32,
) -> Result<Vec<i32>, ApiError> {
    let rows = tx
        .query(
            "SELECT t.id FROM thread_external_series_mappings m \
             JOIN threads t ON t.id = m.thread_id \
             JOIN external_identities e ON e.id = m.external_identity_id \
             WHERE t.user_id = $1 AND m.status = 'confirmed' \
               AND e.entity_type = 'series' AND e.provider = 'comicvine' \
               AND e.external_id = $2 ORDER BY m.id",
            &[&user_id, &volume_id.to_string()],
        )
        .await
        .map_err(db::query_error)?;
    let mut threads = Vec::new();
    for row in &rows {
        let thread_id: i32 = row.get(0);
        if !threads.contains(&thread_id) {
            threads.push(thread_id);
        }
    }
    Ok(threads)
}
