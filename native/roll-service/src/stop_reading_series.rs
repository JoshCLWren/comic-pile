//! Transactional stop-reading-series for one exact publishing series (#6744).
//!
//! Stopping a series is one owner-scoped transaction under the per-reader
//! queue advisory lock: a durable collection exclusion (confirmed volume when
//! the thread's volume identity is unambiguous, otherwise the exact thread),
//! personal per-list skips for the abandoned unread entries only, and queue
//! removal of the affected active threads. Dependencies are never rewritten:
//! the canonical evaluator bypasses abandoned prerequisite nodes while
//! retaining incoming-to-outgoing ordering (`excluded_bypass`), so stopping
//! Ultimate Black Panther leaves the other Ultimate series readable in order
//! with no fabricated reads or ratings and no history touched. The projected
//! graph is validated strictly before commit; a cycle or any other failure
//! rolls the whole operation back. Resume restores only the requested
//! thread. It removes thread-scoped rows for that exact thread and volume
//! rows a stop-reading call created (recorded as `origin_thread_id`, U1797215416);
//! a volume row that predates stop-reading is retained, because resume must
//! not delete durable exclusions no stop created. A stop-created volume row
//! is also retained while another owned thread carrying that volume is still
//! excluded, so one thread's resume cannot silently re-admit a sibling
//! series that the same stop excluded.

use crate::{
    auth::AuthenticatedUser,
    db, queue,
    queue_exclusions::{renormalize_active_queue, restore_locked_excluded_ids},
    stop_reading_support::{
        conflict, load_existing_exclusions, load_thread_volumes, lock_thread, lock_threads,
        parse_scope, parse_supplied_volume, resolve_scope, validate_and_refresh_blocked,
        validate_thread_id, validate_volume_key, EffectiveScope, ResumeReadingSeriesRequest,
        ResumeReadingSeriesResponse, StopReadingSeriesRequest, StopReadingSeriesResponse,
    },
    ApiError, AppState,
};
use axum::{extract::State, Json};
use std::sync::Arc;

/// `POST /api/v2/queue-exclusions:stopReadingSeries` — atomically stop
/// reading one exact series while every other series continues.
#[utoipa::path(
    post,
    path = "/api/v2/queue-exclusions:stopReadingSeries",
    tag = "queue-exclusions",
    operation_id = "stop_reading_series",
    // Kept byte-identical to the committed snapshot while the event-loop
    // lane cannot rebuild it; the exact-head drift guard compares the
    // generated contract with frontend/src/generated/openapi.json.
    summary = "Documentation-only operation for the stop-reading-series custom method.",
    request_body = StopReadingSeriesRequest,
    responses(
        (status = 200, description = "Series stopped; affected scopes and bypassed prerequisites", body = StopReadingSeriesResponse),
        (status = 400, description = "Invalid thread, scope, or volume identity"),
        (status = 401, description = "Not authenticated"),
        (status = 404, description = "Requested thread not found for this reader"),
        (status = 409, description = "Ambiguous volume identity or projected reading cycle; nothing was changed"),
        (status = 422, description = "Projected snapshot is invalid; nothing was changed"),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
pub async fn stop_reading_series(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Json(request): Json<StopReadingSeriesRequest>,
) -> Result<Json<StopReadingSeriesResponse>, ApiError> {
    validate_thread_id(request.thread_id)?;
    let scope_request = parse_scope(request.scope.as_deref())?;
    // Bound the supplied identity before opening the transaction: a value
    // longer than varchar(100) is a 400 here, not a database 500 at INSERT.
    let supplied_volume = parse_supplied_volume(request.comicvine_volume_id.as_deref())?;

    let mut connection = db::checkout(&state).await?;
    let tx = connection.transaction().await.map_err(db::query_error)?;
    queue::lock_queue(&tx, user.id()).await?;

    if lock_thread(&tx, user.id(), request.thread_id)
        .await?
        .is_none()
    {
        return Err(ApiError::NotFound("Requested thread not found".to_string()));
    }

    let evidence = load_thread_volumes(&tx, user.id()).await?;
    let target_volumes = evidence
        .get(&request.thread_id)
        .cloned()
        .unwrap_or_default();
    let effective = resolve_scope(&scope_request, supplied_volume.as_ref(), &target_volumes)
        .map_err(conflict)?;
    // The effective identity may come from the thread's confirmed mapping
    // rather than the caller; bound it before any write so an over-long
    // stored identity is also a 400 (transaction rolls back), never a 500.
    if let EffectiveScope::Volume(key) = &effective {
        validate_volume_key(key)?;
    }

    let (scope_name, volume_key, affected_thread_ids) = match &effective {
        EffectiveScope::Thread => ("thread".to_string(), None, vec![request.thread_id]),
        EffectiveScope::Volume(key) => {
            let ids: Vec<i32> = evidence
                .iter()
                .filter(|(_, volumes)| volumes.contains(key))
                .map(|(thread_id, _)| *thread_id)
                .collect();
            ("volume".to_string(), Some(key.clone()), ids)
        }
    };
    let locked = lock_threads(&tx, user.id(), &affected_thread_ids).await?;
    if !locked.contains_key(&request.thread_id) {
        return Err(ApiError::NotFound("Requested thread not found".to_string()));
    }

    let existing = load_existing_exclusions(&tx, user.id()).await?;
    let existing_volume_id = volume_key.as_ref().and_then(|key| {
        existing
            .iter()
            .find(|row| row.volume.as_ref() == Some(key))
            .map(|row| row.id)
    });
    let existing_thread_row = existing
        .iter()
        .find(|row| row.thread_id == Some(request.thread_id))
        .map(|row| row.id);
    let already_stopped = existing_volume_id.is_some() || existing_thread_row.is_some();

    let collection_exclusion_id = match &effective {
        EffectiveScope::Volume((provider, value)) => {
            if let Some(id) = existing_volume_id {
                id
            } else {
                tx.query_one(
                    "INSERT INTO collection_exclusions \
                         (user_id, provider, external_volume_id, origin_thread_id, created_at) \
                     VALUES ($1, $2, $3, $4, NOW()) RETURNING id",
                    &[&user.id(), provider, value, &request.thread_id],
                )
                .await
                .map_err(db::query_error)?
                .get(0)
            }
        }
        EffectiveScope::Thread => {
            if let Some(id) = existing_thread_row {
                id
            } else {
                tx.query_one(
                    "INSERT INTO collection_exclusions (user_id, thread_id, created_at) \
                     VALUES ($1, $2, NOW()) RETURNING id",
                    &[&user.id(), &request.thread_id],
                )
                .await
                .map_err(db::query_error)?
                .get(0)
            }
        }
    };

    let abandoned_issue_ids: Vec<i32> = tx
        .query(
            "SELECT id FROM issues \
             WHERE thread_id = ANY($1::int[]) AND status = 'unread' \
               AND merged_into_issue_id IS NULL ORDER BY id",
            &[&affected_thread_ids],
        )
        .await
        .map_err(db::query_error)?
        .iter()
        .map(|row| row.get(0))
        .collect();

    let bypassed_prerequisite_ids: Vec<i32> = if abandoned_issue_ids.is_empty() {
        Vec::new()
    } else {
        tx.query(
            "SELECT d.id FROM dependencies d \
             JOIN issues si ON si.id = d.source_issue_id \
             JOIN threads st ON st.id = si.thread_id \
             JOIN issues ti ON ti.id = d.target_issue_id \
             JOIN threads tt ON tt.id = ti.thread_id \
             WHERE st.user_id = $1 AND tt.user_id = $1 \
               AND d.source_issue_id = ANY($2::int[]) \
               AND NOT (d.target_issue_id = ANY($2::int[])) \
               AND (d.origin = 'reader' \
                    OR (d.origin IS NULL \
                        AND (d.note IS NULL \
                             OR (d.note NOT LIKE 'cbl-order:%' \
                                 AND d.note NOT LIKE 'canonical:rule:%')))) \
             ORDER BY d.id",
            &[&user.id(), &abandoned_issue_ids],
        )
        .await
        .map_err(db::query_error)?
        .iter()
        .map(|row| row.get(0))
        .collect()
    };

    let affected_list_ids: Vec<i32> = if abandoned_issue_ids.is_empty() {
        Vec::new()
    } else {
        tx.query(
            "SELECT DISTINCT e.list_id FROM custom_cbl_entries e \
             JOIN custom_cbl_lists l ON l.id = e.list_id \
             WHERE l.user_id = $1 AND e.issue_id = ANY($2::int[]) ORDER BY e.list_id",
            &[&user.id(), &abandoned_issue_ids],
        )
        .await
        .map_err(db::query_error)?
        .iter()
        .map(|row| row.get(0))
        .collect()
    };
    let newly_skipped_entry_count = if abandoned_issue_ids.is_empty() {
        0
    } else {
        tx.execute(
            "WITH affected AS ( \
                 SELECT e.id FROM custom_cbl_entries e \
                 JOIN custom_cbl_lists l ON l.id = e.list_id \
                 WHERE l.user_id = $1 AND e.issue_id = ANY($2::int[]) AND NOT e.skipped \
             ) \
             UPDATE custom_cbl_entries e SET skipped = true \
             FROM affected a WHERE e.id = a.id",
            &[&user.id(), &abandoned_issue_ids],
        )
        .await
        .map_err(db::query_error)? as usize
    };

    let excluded_thread_ids: Vec<i32> = locked
        .iter()
        .filter(|(_, status)| status.as_str() == "active")
        .map(|(thread_id, _)| *thread_id)
        .collect();
    if !excluded_thread_ids.is_empty() {
        tx.execute(
            "UPDATE threads SET status = 'excluded', queue_position = 0, \
                    queue_position_is_manual = false, queue_exclusion_group_id = NULL \
             WHERE user_id = $1 AND id = ANY($2::int[]) AND status = 'active'",
            &[&user.id(), &excluded_thread_ids],
        )
        .await
        .map_err(db::query_error)?;
        renormalize_active_queue(&tx, user.id()).await?;
    }

    validate_and_refresh_blocked(&tx, user).await?;
    tx.commit().await.map_err(db::query_error)?;

    Ok(Json(StopReadingSeriesResponse {
        thread_id: request.thread_id,
        scope: scope_name,
        provider: volume_key.as_ref().map(|key| key.0.clone()),
        external_volume_id: volume_key.as_ref().map(|key| key.1.clone()),
        collection_exclusion_id,
        already_stopped,
        affected_thread_ids,
        excluded_thread_ids,
        abandoned_issue_ids,
        affected_list_ids,
        newly_skipped_entry_count,
        bypassed_prerequisite_ids,
    }))
}

/// `POST /api/v2/queue-exclusions:resumeReadingSeries` — remove the durable
/// exclusions attributable to one exact thread and restore only that thread.
/// Thread-scoped rows are attributable by their thread id; volume rows are
/// removed only when a stop-reading call created them (recorded
/// `origin_thread_id`), never when they predate stop-reading. A volume row
/// still carried by other excluded threads is retained and reported via
/// `volume_exclusion_retained`. List skips and history are preserved.
#[utoipa::path(
    post,
    path = "/api/v2/queue-exclusions:resumeReadingSeries",
    tag = "queue-exclusions",
    operation_id = "resume_reading_series",
    // Kept byte-identical to the committed snapshot while the event-loop
    // lane cannot rebuild it; the exact-head drift guard compares the
    // generated contract with frontend/src/generated/openapi.json.
    summary = "Documentation-only operation for the resume-reading-series custom method.",
    request_body = ResumeReadingSeriesRequest,
    responses(
        (status = 200, description = "Series resumed for the requested thread only", body = ResumeReadingSeriesResponse),
        (status = 400, description = "Invalid thread identity"),
        (status = 401, description = "Not authenticated"),
        (status = 404, description = "Requested thread not found for this reader"),
        (status = 409, description = "Projected reading cycle after resume; nothing was changed"),
        (status = 422, description = "Projected snapshot is invalid; nothing was changed"),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
pub async fn resume_reading_series(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Json(request): Json<ResumeReadingSeriesRequest>,
) -> Result<Json<ResumeReadingSeriesResponse>, ApiError> {
    validate_thread_id(request.thread_id)?;

    let mut connection = db::checkout(&state).await?;
    let tx = connection.transaction().await.map_err(db::query_error)?;
    queue::lock_queue(&tx, user.id()).await?;

    let Some(status) = lock_thread(&tx, user.id(), request.thread_id).await? else {
        return Err(ApiError::NotFound("Requested thread not found".to_string()));
    };

    let evidence = load_thread_volumes(&tx, user.id()).await?;
    let target_volumes = evidence
        .get(&request.thread_id)
        .cloned()
        .unwrap_or_default();
    let sole_volume = (target_volumes.len() == 1)
        .then(|| target_volumes.iter().next().cloned())
        .flatten();

    let existing = load_existing_exclusions(&tx, user.id()).await?;
    let mut remove_ids: Vec<i32> = Vec::new();
    let mut removed_scopes: Vec<String> = Vec::new();
    let mut removed_volume: Option<(String, String)> = None;
    let mut volume_exclusion_retained = false;
    if let Some(key) = &sole_volume {
        // Provenance partition: a volume row a stop-reading call created
        // records its originating thread (U1797215416) and may be removed here (once
        // no excluded sibling still depends on it). A row without an origin
        // predates stop-reading — e.g. a legacy manual volume exclusion —
        // and resume must not delete a durable exclusion it did not create.
        let matched_stop_created: Vec<i32> = existing
            .iter()
            .filter(|row| row.volume.as_ref() == Some(key) && row.origin_thread_id.is_some())
            .map(|row| row.id)
            .collect();
        let matched_pre_existing: Vec<i32> = existing
            .iter()
            .filter(|row| row.volume.as_ref() == Some(key) && row.origin_thread_id.is_none())
            .map(|row| row.id)
            .collect();
        let matched = matched_stop_created.len() + matched_pre_existing.len();
        // A sole volume can still be shared with other owned threads that one
        // stop call excluded together with this one. Deleting the shared
        // volume row while a sibling thread remains status = 'excluded'
        // would silently re-admit that sibling's issues to Roll/reimport, so
        // retain the row (the sibling's durable exclusion) until the last
        // excluded sibling is resumed or the caller removes it explicitly.
        let sibling_ids: Vec<i32> = evidence
            .iter()
            .filter(|(thread_id, volumes)| {
                **thread_id != request.thread_id && volumes.contains(key)
            })
            .map(|(thread_id, _)| *thread_id)
            .collect();
        let shared_excluded_siblings = if sibling_ids.is_empty() {
            0
        } else {
            tx.query_one(
                "SELECT count(*) FROM threads \
                 WHERE user_id = $1 AND id = ANY($2::int[]) AND status = 'excluded'",
                &[&user.id(), &sibling_ids],
            )
            .await
            .map_err(db::query_error)?
            .get::<_, i64>(0)
        };
        if matched > 0 {
            if shared_excluded_siblings > 0 {
                volume_exclusion_retained = true;
            } else {
                if !matched_pre_existing.is_empty() {
                    // Deliberately retained: this row predates stop-reading,
                    // so removing it here would silently undo a durable
                    // exclusion the reader recorded through another path.
                    volume_exclusion_retained = true;
                }
                if !matched_stop_created.is_empty() {
                    removed_volume = Some(key.clone());
                    removed_scopes.push("volume".to_string());
                    remove_ids.extend(matched_stop_created);
                }
            }
        }
    } else if target_volumes.len() > 1
        && existing.iter().any(|row| {
            row.volume
                .as_ref()
                .is_some_and(|v| target_volumes.contains(v))
        })
    {
        volume_exclusion_retained = true;
    }
    let thread_rows: Vec<i32> = existing
        .iter()
        .filter(|row| row.thread_id == Some(request.thread_id))
        .map(|row| row.id)
        .collect();
    if !thread_rows.is_empty() {
        removed_scopes.push("thread".to_string());
        remove_ids.extend(thread_rows);
    }
    if !remove_ids.is_empty() {
        tx.execute(
            "DELETE FROM collection_exclusions WHERE user_id = $1 AND id = ANY($2::int[])",
            &[&user.id(), &remove_ids],
        )
        .await
        .map_err(db::query_error)?;
    }

    let restored_thread_ids = if status == "excluded" {
        restore_locked_excluded_ids(&tx, user.id(), &[request.thread_id]).await?
    } else {
        Vec::new()
    };

    validate_and_refresh_blocked(&tx, user).await?;
    tx.commit().await.map_err(db::query_error)?;

    Ok(Json(ResumeReadingSeriesResponse {
        thread_id: request.thread_id,
        removed_scopes,
        provider: removed_volume.as_ref().map(|key| key.0.clone()),
        external_volume_id: removed_volume.as_ref().map(|key| key.1.clone()),
        volume_exclusion_retained,
        restored_thread_ids,
        list_skips_preserved: true,
    }))
}

/// The stop/resume reading-series operations, registered and documented from
/// their handlers.
pub(crate) fn contract_routes() -> utoipa_axum::router::OpenApiRouter<Arc<AppState>> {
    utoipa_axum::router::OpenApiRouter::new()
        .routes(utoipa_axum::routes!(stop_reading_series))
        .routes(utoipa_axum::routes!(resume_reading_series))
}

#[cfg(test)]
mod tests {
    use super::contract_routes;
    use serde_json::Value;

    #[test]
    fn stop_resume_operations_are_in_canonical_contract() {
        let document: Value = serde_json::to_value(crate::openapi::canonical_openapi())
            .expect("canonical OpenAPI document");
        for (path, operation_id) in [
            (
                "/api/v2/queue-exclusions:stopReadingSeries",
                "stop_reading_series",
            ),
            (
                "/api/v2/queue-exclusions:resumeReadingSeries",
                "resume_reading_series",
            ),
        ] {
            assert_eq!(
                document["paths"][path]["post"]["operationId"], operation_id,
                "{path}"
            );
        }
        for schema in [
            "StopReadingSeriesRequest",
            "StopReadingSeriesResponse",
            "ResumeReadingSeriesRequest",
            "ResumeReadingSeriesResponse",
        ] {
            assert!(
                document["components"]["schemas"].get(schema).is_some(),
                "{schema}"
            );
        }
    }

    /// The contract ownership is the handler itself: `routes!` only compiles
    /// for a handler carrying `#[utoipa::path]`, so this document is exactly
    /// the two served operations and nothing documentation-only.
    #[test]
    fn contract_routes_publishes_the_served_operations() {
        let document: Value =
            serde_json::to_value(contract_routes().into_openapi()).expect("stop/resume OpenAPI");
        let paths = document["paths"].as_object().expect("paths");
        assert_eq!(paths.len(), 2, "only the two served custom methods");
        for (path, operation_id) in [
            (
                "/api/v2/queue-exclusions:stopReadingSeries",
                "stop_reading_series",
            ),
            (
                "/api/v2/queue-exclusions:resumeReadingSeries",
                "resume_reading_series",
            ),
        ] {
            assert_eq!(
                document["paths"][path]["post"]["operationId"], operation_id,
                "{path}"
            );
        }
        assert!(document["components"]["schemas"]["StopReadingSeriesRequest"].is_object());
        assert!(document["components"]["schemas"]["ResumeReadingSeriesResponse"].is_object());
    }

    /// No second registration shape for these operations: the family mount
    /// merges the contract router and declares no literal `.route(...)` of
    /// its own (a duplicate mount would shadow or drift from the contract).
    #[test]
    fn family_mount_has_no_duplicate_registration() {
        let mount = include_str!("routes/queue_exclusions.rs");
        assert!(
            !mount.contains(".route("),
            "queue_exclusions family must mount only contract routers"
        );
        assert!(mount.contains("stop_reading_series::contract_routes()"));
    }
}
