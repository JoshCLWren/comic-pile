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
mod tests {
    use super::*;
    use crate::test_support;
    use utoipa::OpenApi;

    #[test]
    fn sessionless_undo_is_in_the_canonical_openapi() {
        let document = serde_json::to_value(UndoApplyApi::openapi()).expect("openapi");
        let path = "/api/v2/undo/snapshots/{snapshot_id}/restore";
        let operation = &document["paths"][path]["post"];
        assert!(operation["operationId"].is_string());
        assert!(operation["responses"]["204"].as_object().is_some());
        assert!(operation["responses"]["404"].as_object().is_some());
        assert!(operation["security"].is_array());
    }

    async fn sessionless_fixture() -> (
        Arc<AppState>,
        AuthenticatedUser,
        tokio::sync::MutexGuard<'static, ()>,
    ) {
        let state = test_support::test_state(2)
            .await
            .expect("RUST_ROLL_TEST_DATABASE_URL is required");
        let guard = test_support::reset_for_test(&state).await;
        let connection = db::checkout(&state).await.expect("fixture connection");
        connection
            .batch_execute(
                "INSERT INTO users (id, username) VALUES (9201, 'sessionless-undo');
                 INSERT INTO threads (id, user_id, title, issues_remaining, total_issues, reading_progress, queue_position, status, is_blocked)
                 VALUES (9301, 9201, 'Sessionless series', 1, 1, 'in_progress', 1, 'active', false);
                 INSERT INTO issues (id, thread_id, issue_number, status, read_at, created_at, position)
                 VALUES (9401, 9301, '1', 'read', NOW(), NOW(), 1),
                        (9402, 9301, '2', 'unread', NULL, NOW(), 2);
                 UPDATE threads SET next_unread_issue_id = 9402 WHERE id = 9301;
                 INSERT INTO events (id, user_id, type, timestamp, thread_id)
                 VALUES (9601, 9201, 'issues_created', NOW(), 9301);
                 INSERT INTO snapshots (id, user_id, event_id, created_at, expires_at, description, snapshot_kind, schema_version)
                 VALUES (9501, 9201, 9601, NOW(), NOW() + interval '90 days', 'Before Edit Series add', 'delta', 2);
                 SELECT public.snapshot_state_copy(9501,
                   '{\"_version\": 2, \"9301\": {\"uses_issue_tracking\": true, \"issue_changes\": [{\"id\": 9401, \"number\": \"1\", \"status\": \"unread\", \"read_at\": null, \"position\": 1, \"catalog_issue_id\": null}], \"created_issues\": [{\"id\": 9402}], \"issues_remaining\": 1, \"total_issues\": 1, \"next_unread_issue_id\": 9401, \"reading_progress\": \"in_progress\", \"last_rating\": null}}'::json,
                   '{}'::json);",
            )
            .await
            .expect("seed sessionless undo fixture");
        drop(connection);
        (state, AuthenticatedUser::for_test(9201), guard)
    }

    /// #3230: exact issue-create correction works without session storage,
    /// records its event-keyed undo event, and consumes only the evidence.
    #[tokio::test]
    async fn sessionless_restore_applies_the_delta_without_creating_a_session() {
        let (state, user, _guard) = sessionless_fixture().await;
        let status = undo_snapshot(Path(9501), user, State(state.clone()))
            .await
            .expect("sessionless restore");
        assert_eq!(status, StatusCode::NO_CONTENT);

        let connection = db::checkout(&state).await.expect("post-undo connection");
        let created: i64 = connection
            .query_one("SELECT count(*) FROM issues WHERE id = 9402", &[])
            .await
            .expect("created issue count")
            .get(0);
        assert_eq!(created, 0, "the created issue is removed by the correction");
        let restored: String = connection
            .query_one("SELECT status FROM issues WHERE id = 9401", &[])
            .await
            .expect("restored issue")
            .get(0);
        assert_eq!(
            restored, "unread",
            "the captured issue preimage is restored"
        );
        let undo_thread: i32 = connection
            .query_one(
                "SELECT thread_id FROM events WHERE type = 'undo' AND user_id = 9201",
                &[],
            )
            .await
            .map(|row| row.get(0))
            .expect("one owner-scoped undo event");
        assert_eq!(undo_thread, 9301, "history keeps the action's thread");
        let snapshots: i64 = connection
            .query_one("SELECT count(*) FROM snapshots WHERE id = 9501", &[])
            .await
            .expect("snapshot count")
            .get(0);
        assert_eq!(snapshots, 0, "applied evidence is consumed");
    }

    /// #3230: the per-reader lock makes a concurrent double restore apply the
    /// evidence exactly once; the loser answers as a missing snapshot.
    #[tokio::test]
    async fn concurrent_sessionless_restores_apply_exactly_once() {
        let (state, user, _guard) = sessionless_fixture().await;
        let first = undo_snapshot(Path(9501), user, State(state.clone()));
        let second = undo_snapshot(Path(9501), user, State(state.clone()));
        let (first, second) = tokio::join!(first, second);
        let outcomes = [first, second];
        assert_eq!(
            outcomes.iter().filter(|outcome| outcome.is_ok()).count(),
            1,
            "exactly one restore wins: {outcomes:?}"
        );
        let loser = outcomes
            .into_iter()
            .find_map(Result::err)
            .expect("one restore loses");
        assert_eq!(loser.status(), StatusCode::NOT_FOUND);

        let connection = db::checkout(&state).await.expect("post-undo connection");
        let undo_events: i64 = connection
            .query_one(
                "SELECT count(*) FROM events WHERE type = 'undo' AND user_id = 9201",
                &[],
            )
            .await
            .expect("undo events")
            .get(0);
        assert_eq!(undo_events, 1, "the correction is applied exactly once");
    }

    /// #3230: another reader's snapshot answers as missing and mutates nothing.
    #[tokio::test]
    async fn sessionless_restore_rejects_a_foreign_owner() {
        let (state, _user, _guard) = sessionless_fixture().await;
        let error = undo_snapshot(
            Path(9501),
            AuthenticatedUser::for_test(9202),
            State(state.clone()),
        )
        .await
        .expect_err("foreign evidence is not a restore point");
        assert_eq!(error.status(), StatusCode::NOT_FOUND);

        let connection = db::checkout(&state).await.expect("post-undo connection");
        let created: i64 = connection
            .query_one("SELECT count(*) FROM issues WHERE id = 9402", &[])
            .await
            .expect("created issue count")
            .get(0);
        assert_eq!(created, 1, "rejection mutates nothing");
    }

    /// #3230: expired evidence (past its 90-day bound) and full-replay
    /// payloads answer as missing, mutate nothing, and stay stored;
    /// expiration and rejection are non-destructive.
    #[tokio::test]
    async fn rejected_evidence_answers_as_missing_without_mutating_state() {
        // Expired evidence: past its 90-day bound. Scoped so the fixture's
        // reset guard drops before the next fixture call re-locks.
        {
            let (state, user, _guard) = sessionless_fixture().await;
            let connection = db::checkout(&state).await.expect("fixture connection");
            connection
                .execute(
                    "UPDATE snapshots SET expires_at = NOW() - interval '1 day' WHERE id = 9501",
                    &[],
                )
                .await
                .expect("expire evidence");
            drop(connection);
            let error = undo_snapshot(Path(9501), user, State(state.clone()))
                .await
                .expect_err("expired evidence is not a restore point");
            assert_eq!(error.status(), StatusCode::NOT_FOUND);
        }

        // Full-replay payload: retired restore-to-start shape.
        let (state, user, _guard) = sessionless_fixture().await;
        let connection = db::checkout(&state).await.expect("fixture connection");
        connection
            .batch_execute(
                "DELETE FROM public.snapshot_sessions WHERE snapshot_id = 9501;
                 DELETE FROM public.snapshot_snoozes WHERE snapshot_id = 9501;
                 DELETE FROM public.snapshot_queue_changes WHERE snapshot_id = 9501;
                 DELETE FROM public.snapshot_blocked_changes WHERE snapshot_id = 9501;
                 DELETE FROM public.snapshot_thread_states WHERE snapshot_id = 9501;
                 DELETE FROM public.snapshot_state_extras WHERE snapshot_id = 9501;
                 SELECT public.snapshot_state_copy(9501,
                   '{\"_version\": 2, \"9301\": {\"uses_issue_tracking\": true, \"issue_states\": [{\"id\": 9401, \"number\": \"1\", \"status\": \"unread\", \"position\": 1}]}}'::json,
                   '{}'::json);",
            )
            .await
            .expect("rewrite payload as full replay");
        drop(connection);
        let error = undo_snapshot(Path(9501), user, State(state.clone()))
            .await
            .expect_err("full replay payload is not a restore point");
        assert_eq!(error.status(), StatusCode::NOT_FOUND);

        let connection = db::checkout(&state)
            .await
            .expect("post-rejection connection");
        let surviving: i64 = connection
            .query_one("SELECT count(*) FROM issues WHERE id = 9402", &[])
            .await
            .expect("created issue count")
            .get(0);
        assert_eq!(surviving, 1, "rejection deletes nothing");
        let stored: i64 = connection
            .query_one("SELECT count(*) FROM snapshots WHERE id = 9501", &[])
            .await
            .expect("evidence row")
            .get(0);
        assert_eq!(stored, 1, "rejected evidence row remains stored");
    }

    /// #7926: undoing a rating retires the rating and its companion Roll dice
    /// event by joining on the typed `dice_command_key` / `issue_command_key`
    /// columns rather than `events.context` keys.
    #[tokio::test]
    async fn undo_rating_retires_the_rating_and_its_dice_companion() {
        let state = test_support::test_state(2)
            .await
            .expect("RUST_ROLL_TEST_DATABASE_URL is required");
        let _guard = test_support::reset_for_test(&state).await;
        let connection = db::checkout(&state).await.expect("fixture connection");
        connection
            .batch_execute(
                "INSERT INTO users (id, username) VALUES (9201, 'undo-rating');
                 INSERT INTO threads (id, user_id, title, issues_remaining, status, queue_position)
                 VALUES (9301, 9201, 'Rating series', 1, 'active', 1);
                 INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
                 VALUES (9401, 9301, '1', 'unread', NOW(), 1);
                 INSERT INTO events (id, user_id, type, timestamp, thread_id, issue_id,
                                     issue_number, rating, issues_read, context,
                                     dice_command_key, issue_command_key)
                 VALUES (9601, 9201, 'rate', NOW(), 9301, 9401, '1', 5.0, 1,
                         '{\"issue_command_key\":\"rate-key-1\"}'::json,
                         NULL, 'rate-key-1');
                 INSERT INTO events (id, user_id, type, timestamp, thread_id, issue_id,
                                     issue_number, rating, issues_read, context,
                                     dice_command_key, issue_command_key)
                 VALUES (9602, 9201, 'rate', NOW(), 9301, 9401, '1', NULL, NULL,
                         '{\"dice_command_key\":\"roll-rating-9301-rate-key-1\"}'::json,
                         'roll-rating-9301-rate-key-1', NULL);
                 INSERT INTO snapshots (id, user_id, event_id, created_at, expires_at, description, snapshot_kind, schema_version)
                 VALUES (9501, 9201, 9601, NOW(), NOW() + interval '90 days', 'Before rating', 'delta', 2);
                 SELECT public.snapshot_state_copy(9501,
                     '{\"_version\": 2, \"9301\": {\"uses_issue_tracking\": true, \"issue_changes\": []}}'::json,
                     '{}'::json);",
            )
            .await
            .expect("seed undo-rating fixture");
        drop(connection);
        let user = AuthenticatedUser::for_test(9201);

        let status = undo_snapshot(Path(9501), user, State(state.clone()))
            .await
            .expect("undo rating");
        assert_eq!(status, StatusCode::NO_CONTENT);

        let connection = db::checkout(&state).await.expect("post-undo connection");
        let undone: i32 = connection
            .query_one("SELECT undone_by_snapshot_id FROM events WHERE id = 9601", &[])
            .await
            .map(|row| row.get(0))
            .expect("the rating is retired");
        assert_eq!(undone, 9501, "the rating carries the undo snapshot id");
        let companion: i32 = connection
            .query_one("SELECT undone_by_snapshot_id FROM events WHERE id = 9602", &[])
            .await
            .map(|row| row.get(0))
            .expect("the dice companion is retired");
        assert_eq!(companion, 9501, "the companion dice event carries the undo snapshot id");
    }
}
