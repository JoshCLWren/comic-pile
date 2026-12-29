//! Sessionless per-action undo restore (#3230).
//!
//! `POST /api/v2/undo/snapshots/{snapshot_id}/restore` is the durable
//! event/operation-keyed correction path. The legacy session-keyed route
//! (`/api/v2/undo/{session_id}/snapshots/{snapshot_id}/restore`) is deleted
//! (#3230) and tombstoned at the ingress. This path never touches session
//! storage: ownership comes from the snapshot and its bound event, and the
//! recorded undo event is owner/action-scoped so owner-scoped die/activity
//! projections see it.

use super::*;

const EVENT_OWNER_SQL: &str = "SELECT 1 FROM events WHERE id = $1 AND user_id = $2";

/// Apply the thread-scoped half of one delta payload.
///
/// Queue preimages and every captured thread state are restored with the same
/// bounded set-based reads the session route used. The blocked flags are derived
/// from the restored order instead: the saved ones may predate later changes. Session-only
/// fields (bandwidth/intent) are deliberately not part of this path.
pub(super) async fn apply_thread_states(
    tx: &tokio_postgres::Transaction<'_>,
    snapshot_thread_states: &Value,
    user_id: i32,
) -> Result<(), ApiError> {
    let empty_map = serde_json::Map::new();
    let thread_states = snapshot_thread_states.as_object().unwrap_or(&empty_map);

    // Handle queue position changes
    if let Some(queue_changes) = thread_states
        .get(QUEUE_CHANGES_KEY)
        .and_then(|v| v.as_object())
    {
        let mut changes: HashMap<i32, i32> = HashMap::new();
        for (thread_id_str, old_position) in queue_changes {
            if let (Ok(tid), Some(pos)) = (thread_id_str.parse::<i32>(), old_position.as_i64()) {
                changes.insert(tid, pos as i32);
            }
        }
        if !changes.is_empty() {
            for (tid, pos) in changes {
                tx.execute(
                    "UPDATE threads SET queue_position = $1 WHERE id = $2 AND user_id = $3",
                    &[&pos, &tid, &user_id],
                )
                .await
                .map_err(db::query_error)?;
            }
        }
    }

    // Restore threads from delta state
    let restore_thread_ids: Vec<i32> = thread_states
        .keys()
        .filter_map(|k| {
            let tid = k.parse::<i32>().ok()?;
            if !k.starts_with('_') {
                Some(tid)
            } else {
                None
            }
        })
        .collect();

    if !restore_thread_ids.is_empty() {
        let threads_rows = tx
            .query(
                "SELECT id, title, issues_remaining, total_issues, reading_progress, next_unread_issue_id, user_id FROM threads WHERE id = ANY($1)",
                &[&restore_thread_ids],
            )
            .await
            .map_err(db::query_error)?;
        let mut threads_by_id: HashMap<i32, tokio_postgres::Row> = HashMap::new();
        for row in threads_rows {
            let tid: i32 = row.try_get(0).map_err(|e| {
                tracing::debug!(
                    error_kind = crate::error_kind(&e),
                    "preserved underlying error before mapping"
                );
                internal()
            })?;
            threads_by_id.insert(tid, row);
        }

        for (thread_id_str, state_val) in thread_states {
            if thread_id_str.starts_with('_') {
                continue;
            }
            let tid: i32 = thread_id_str.parse().map_err(|_| internal())?;
            let thread = threads_by_id.get(&tid).cloned();

            restore_thread_from_state(tx, tid, state_val, user_id, thread).await?;
        }
    }

    crate::blocked_state::refresh_blocked_threads(tx, user_id).await
}

/// Clear issue references on the corrected event for counter-only threads.
///
/// The session route cleared every event of the session; an exact event-keyed
/// correction must not rewrite unrelated history, so only the event this
/// evidence corrects is touched.
async fn clear_corrected_event_issue_references(
    tx: &tokio_postgres::Transaction<'_>,
    event_id: i32,
    counter_thread_ids: &[i32],
) -> Result<(), ApiError> {
    if counter_thread_ids.is_empty() {
        return Ok(());
    }
    tx.execute(
        "UPDATE events SET issue_number = NULL WHERE id = $1 AND thread_id = ANY($2)",
        &[&event_id, &counter_thread_ids],
    )
    .await
    .map_err(db::query_error)?;
    Ok(())
}

/// `POST /api/v2/undo/snapshots/{snapshot_id}/restore`.
///
/// The snapshot and its bound event must belong to the authenticated reader,
/// be a live per-action delta, and be the reader's latest live delta. The
/// restore rewrites only the captured thread/issue preimages, records an
/// owner-scoped undo event, retires the undone rating, and consumes the
/// evidence. It creates no session and answers `204 No Content`.
pub async fn undo_snapshot(
    Path(snapshot_id): Path<i32>,
    user: AuthenticatedUser,
    State(state): State<Arc<AppState>>,
) -> Result<StatusCode, ApiError> {
    const MAX_RETRIES: u32 = 3;
    const INITIAL_DELAY_MS: u64 = 100;
    const MAX_DELAY_MS: u64 = 1_000;

    for attempt in 0..MAX_RETRIES {
        let mut pending = db::checkout(&state).await?;
        let tx = pending
            .build_transaction()
            .start()
            .await
            .map_err(db::tx_error)?;

        tx.query_one(
            "SELECT pg_advisory_xact_lock($1::bigint)",
            &[&(user.id() as i64)],
        )
        .await
        .map_err(db::query_error)?;

        let result = async {
            let snapshot_row = tx
                .query_opt(SNAPSHOT_SQL, &[&snapshot_id, &user.id()])
                .await
                .map_err(db::tx_error)?
                .ok_or_else(snapshot_not_found)?;
            let snapshot_event_id: Option<i32> = snapshot_row.try_get(1).ok().flatten();
            let snapshot_thread_states: Value = snapshot_row.try_get(2).map_err(|e| {
                tracing::debug!(
                    error_kind = crate::error_kind(&e),
                    "preserved underlying error before mapping"
                );
                internal()
            })?;
            let snapshot_session_state: Option<Value> = snapshot_row.try_get(3).ok();

            if !live_delta_payload(&snapshot_thread_states) {
                return Err(snapshot_not_found());
            }
            let Some(snapshot_event_id) = snapshot_event_id else {
                return Err(snapshot_not_found());
            };
            let bound_event = tx
                .query_opt(EVENT_OWNER_SQL, &[&snapshot_event_id, &user.id()])
                .await
                .map_err(db::tx_error)?;
            if bound_event.is_none() {
                return Err(snapshot_not_found());
            }
            let latest_delta_row = tx
                .query_opt(LATEST_DELTA_SQL, &[&user.id()])
                .await
                .map_err(db::tx_error)?;
            let latest_delta_id: Option<i32> =
                latest_delta_row.and_then(|row| row.try_get(0).ok().flatten());
            if latest_delta_id != Some(snapshot_id) {
                return Err(conflict_only_latest());
            }

            apply_thread_states(&tx, &snapshot_thread_states, user.id()).await?;

            let counter_thread_ids: Vec<i32> = snapshot_thread_states
                .as_object()
                .map(|obj| {
                    obj.iter()
                        .filter_map(|(k, v)| {
                            let tid = k.parse::<i32>().ok()?;
                            if v.get(USES_ISSUE_TRACKING_KEY).and_then(|v| v.as_bool())
                                == Some(false)
                            {
                                Some(tid)
                            } else {
                                None
                            }
                        })
                        .collect()
                })
                .unwrap_or_default();
            clear_corrected_event_issue_references(&tx, snapshot_event_id, &counter_thread_ids)
                .await?;

            record_undo_event(
                &tx,
                user.id(),
                snapshot_id,
                Some(snapshot_event_id),
                &snapshot_session_state,
            )
            .await?;
            invalidate_rating_events(&tx, user.id(), snapshot_event_id, snapshot_id).await?;
            delete_delta_snapshot(&tx, snapshot_id).await?;
            Ok(())
        }
        .await;

        match result {
            Ok(()) => {
                tx.commit().await.map_err(db::tx_error)?;
                return Ok(StatusCode::NO_CONTENT);
            }
            Err(error) => {
                let is_deadlock = matches!(&error, ApiError::DeadlockDetected);
                if is_deadlock && attempt < MAX_RETRIES - 1 {
                    tokio::time::sleep(std::time::Duration::from_millis(
                        INITIAL_DELAY_MS
                            .saturating_mul(2_u64.saturating_pow(attempt))
                            .min(MAX_DELAY_MS),
                    ))
                    .await;
                    continue;
                }
                return Err(error);
            }
        }
    }

    Err(ApiError::with_status(
        StatusCode::INTERNAL_SERVER_ERROR,
        format!("Failed to undo snapshot after {MAX_RETRIES} retries"),
    ))
}

/// Documentation-only operation for the sessionless undo restore.
#[utoipa::path(
    post,
    path = "/api/v2/undo/snapshots/{snapshot_id}/restore",
    tag = "undo",
    params(
        ("snapshot_id" = i32, Path, description = "Owner-scoped undo snapshot")
    ),
    responses(
        (status = 204, description = "Correction applied"),
        (status = 401, description = "Not authenticated"),
        (status = 404, description = "Snapshot not found"),
        (status = 409, description = "Only the latest rating can be undone"),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
pub fn undo_snapshot_documentation() {}


#[cfg(test)]
mod sessionless_tests;
