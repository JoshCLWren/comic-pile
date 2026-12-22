//! Bulk queue exclusion and restore for reading containers (issue #5435).
//!
//! "Remove all series from Queue" / "Restore all to Queue" operate on a set of
//! thread IDs in one set-based write, recording which list/plan/crossover caused
//! a bulk removal so the Queue's excluded section can group and restore it as a
//! unit. Exclusion is non-destructive: it only moves active threads off the
//! queue (status `excluded`, queue_position 0) exactly like the per-thread
//! exclude path.

use crate::{auth::AuthenticatedUser, db, queue, ApiError, AppState};
use axum::{
    extract::{Path, State},
    Json,
};
use std::sync::Arc;

/// Maximum thread IDs accepted in one bulk queue exclusion/restore request.
const MAX_BULK_THREAD_IDS: usize = 1000;

/// Queue position where restored or resumed series enter (#7726).
pub(crate) const RESTORE_QUEUE_POSITION: i32 = 1;

mod types;
pub use types::*;

fn bad_request(detail: &str) -> ApiError {
    ApiError::BadRequest(detail.to_string())
}

fn validate_source(source: &QueueExclusionSource) -> Result<(), ApiError> {
    if !matches!(
        source.kind.as_str(),
        "reading_list" | "reading_plan" | "crossover"
    ) {
        return Err(bad_request(
            "source.kind must be reading_list, reading_plan, or crossover",
        ));
    }
    if source.id <= 0 {
        return Err(bad_request("source.id must be positive"));
    }
    if source.name.trim().is_empty() {
        return Err(bad_request("source.name must not be empty"));
    }
    if source.name.chars().count() > 500 {
        return Err(bad_request("source.name must be at most 500 characters"));
    }
    Ok(())
}

fn validate_thread_id_count(count: usize) -> Result<(), ApiError> {
    if count == 0 {
        return Err(bad_request("thread_ids must contain at least one id"));
    }
    if count > MAX_BULK_THREAD_IDS {
        return Err(bad_request(&format!(
            "thread_ids must contain at most {MAX_BULK_THREAD_IDS} ids"
        )));
    }
    Ok(())
}

/// Normalize a requested thread-id set: drop non-positive ids and de-duplicate
/// in ascending order (stable, bounded, no per-row SQL).
fn normalize_thread_ids(ids: Vec<i32>) -> Vec<i32> {
    let mut ids: Vec<i32> = ids.into_iter().filter(|id| *id > 0).collect();
    ids.sort_unstable();
    ids.dedup();
    ids
}

pub(crate) async fn renormalize_active_queue(
    transaction: &deadpool_postgres::Transaction<'_>,
    user_id: i32,
) -> Result<(), ApiError> {
    transaction
        .execute(
            "WITH ranked AS ( \
                 SELECT id, row_number() OVER (ORDER BY queue_position, id)::int AS pos \
                 FROM threads \
                 WHERE user_id = $1 AND status = 'active' AND queue_position >= 1 \
             ) \
             UPDATE threads t SET queue_position = ranked.pos \
             FROM ranked WHERE t.id = ranked.id AND t.queue_position <> ranked.pos",
            &[&user_id],
        )
        .await
        .map_err(db::query_error)?;
    Ok(())
}

/// Exclude reader-owned threads without inventing container provenance.
///
/// Caller must hold the per-reader queue advisory lock. Every requested id is
/// locked and validated before the set-based write, so a missing/foreign id is
/// indistinguishable from another missing id and no row is mutated on failure.
/// Exclusion deliberately does not touch `is_blocked`: it is distinct from
/// prerequisite blocking.
async fn exclude_manual_locked(
    transaction: &deadpool_postgres::Transaction<'_>,
    user_id: i32,
    thread_ids: &[i32],
) -> Result<Vec<i32>, ApiError> {
    let rows = transaction
        .query(
            "SELECT id, status FROM threads \
             WHERE user_id = $1 AND id = ANY($2::int[]) \
             ORDER BY id FOR UPDATE",
            &[&user_id, &thread_ids],
        )
        .await
        .map_err(db::query_error)?;

    // Normalization removes duplicates, so the owned row count must match the
    // requested set exactly. Missing and foreign ids return the same 404.
    if rows.len() != thread_ids.len() {
        return Err(ApiError::NotFound("Requested thread not found".to_string()));
    }

    let mut active_ids = Vec::with_capacity(rows.len());
    for row in &rows {
        let id: i32 = row.get(0);
        match row.get::<_, &str>(1) {
            "active" => active_ids.push(id),
            "excluded" => {}
            _ => {
                return Err(bad_request(&format!(
                    "Thread {id} is not active and cannot be excluded"
                )))
            }
        }
    }

    // Repeating a direct exclusion is an idempotent no-op: no group, no write.
    if active_ids.is_empty() {
        return Ok(Vec::new());
    }

    transaction
        .execute(
            "UPDATE threads SET status = 'excluded', queue_position = 0, \
                    queue_position_is_manual = false, queue_exclusion_group_id = NULL \
             WHERE user_id = $1 AND id = ANY($2::int[]) AND status = 'active'",
            &[&user_id, &active_ids],
        )
        .await
        .map_err(db::query_error)?;
    renormalize_active_queue(transaction, user_id).await?;
    Ok(active_ids)
}

async fn delete_stop_reading_exclusions_for_restored_threads(
    transaction: &deadpool_postgres::Transaction<'_>,
    user_id: i32,
    thread_ids: &[i32],
) -> Result<(), ApiError> {
    if thread_ids.is_empty() {
        return Ok(());
    }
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
                             AND lower(e.provider) = lower(ce.provider) \
                             AND lower(e.external_id) = lower(ce.external_volume_id) \
                         ) \
                         OR EXISTS ( \
                           SELECT 1 FROM catalog_series cs \
                           JOIN external_identities e ON e.id = cs.canonical_external_identity_id \
                           WHERE cs.id = t.catalog_series_id \
                             AND lower(e.provider) = lower(ce.provider) \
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

/// Recompute issue counters for the given excluded thread IDs and restore them
/// to active/completed in one set-based write. Caller must hold the per-reader
/// queue advisory lock and have locked the candidate rows.
pub(crate) async fn restore_locked_excluded_ids(
    transaction: &deadpool_postgres::Transaction<'_>,
    user_id: i32,
    excluded_ids: &[i32],
) -> Result<Vec<i32>, ApiError> {
    if excluded_ids.is_empty() {
        return Ok(Vec::new());
    }

    // Recompute counters for issue-tracked threads, mirroring per-thread restore.
    transaction
        .execute(
            "WITH issue_threads AS ( \
                 SELECT id FROM threads \
                 WHERE user_id = $1 AND id = ANY($2::int[]) AND status = 'excluded' \
                   AND total_issues IS NOT NULL \
             ), stats AS ( \
                 SELECT i.thread_id, \
                        count(*)::int AS total, \
                        count(*) FILTER (WHERE i.status = 'unread')::int AS remaining, \
                        (array_agg(i.id ORDER BY i.position, i.id) \
                          FILTER (WHERE i.status = 'unread'))[1] AS next_unread \
                 FROM issues i JOIN issue_threads it ON it.id = i.thread_id WHERE i.merged_into_issue_id IS NULL \
                 GROUP BY i.thread_id \
             ) \
             UPDATE threads t SET \
                 total_issues = COALESCE(s.total, 0), \
                 issues_remaining = COALESCE(s.remaining, 0), \
                 next_unread_issue_id = s.next_unread, \
                 reading_progress = CASE \
                     WHEN COALESCE(s.remaining, 0) = 0 THEN 'completed' \
                     WHEN COALESCE(s.remaining, 0) = COALESCE(s.total, 0) THEN 'not_started' \
                     ELSE 'in_progress' END, \
                 is_blocked = CASE WHEN COALESCE(s.remaining, 0) = 0 THEN false ELSE t.is_blocked END \
             FROM stats s WHERE t.id = s.thread_id",
            &[&user_id, &excluded_ids],
        )
        .await
        .map_err(db::query_error)?;

    // Issue-tracked threads with no issue rows.
    transaction
        .execute(
            "UPDATE threads t SET \
                 total_issues = 0, issues_remaining = 0, next_unread_issue_id = NULL, \
                 reading_progress = 'completed', is_blocked = false \
             WHERE t.user_id = $1 AND t.id = ANY($2::int[]) AND t.status = 'excluded' \
               AND t.total_issues IS NOT NULL \
               AND NOT EXISTS (SELECT 1 FROM issues i WHERE i.thread_id = t.id AND i.merged_into_issue_id IS NULL)",
            &[&user_id, &excluded_ids],
        )
        .await
        .map_err(db::query_error)?;

    // Restore: active-bound rows enter at the front in id order and shift
    // existing active rows down; fully-read rows return to the completed shelf.
    // `ord` ranks only active-bound rows so a lower-id completed candidate
    // never pushes an active restored row past position 1 (#7726).
    transaction
        .execute(
            "WITH restoring AS (SELECT count(*)::int AS active_count FROM threads \
                 WHERE user_id = $1 AND id = ANY($3::int[]) AND status = 'excluded' \
                   AND issues_remaining > 0) \
             UPDATE threads t SET queue_position = t.queue_position + $2 + r.active_count - 1 \
             FROM restoring r WHERE t.user_id = $1 AND t.status = 'active' AND r.active_count > 0",
            &[&user_id, &RESTORE_QUEUE_POSITION, &excluded_ids],
        )
        .await
        .map_err(db::query_error)?;

    let restored_rows = transaction
        .query(
            "WITH candidates AS (SELECT t.id, \
                 CASE WHEN t.issues_remaining > 0 THEN 'active' ELSE 'completed' END AS new_status, \
                 row_number() OVER (PARTITION BY t.issues_remaining > 0 ORDER BY t.id)::int AS ord \
                 FROM threads t WHERE t.user_id = $1 AND t.id = ANY($3::int[]) AND t.status = 'excluded') \
             UPDATE threads t SET status = c.new_status, \
                 queue_position = CASE WHEN c.new_status = 'active' THEN $2 + c.ord - 1 ELSE 0 END, \
                 queue_position_is_manual = false, queue_exclusion_group_id = NULL \
             FROM candidates c WHERE t.id = c.id RETURNING t.id, t.status",
            &[&user_id, &RESTORE_QUEUE_POSITION, &excluded_ids],
        )
        .await
        .map_err(db::query_error)?;

    let restored_thread_ids: Vec<i32> = restored_rows.iter().map(|row| row.get(0)).collect();
    renormalize_active_queue(transaction, user_id).await?;
    Ok(restored_thread_ids)
}

/// Exclude active threads from the queue in one set-based write.
///
/// With a `source`, this is a container bulk action: missing, foreign,
/// already-excluded and non-active ids remain tolerated stale selections and a
/// provenance group is created when anything was excluded. With `source`
/// omitted, this is a direct per-thread removal: every id must be owned and
/// valid before the write, and no provenance group is invented.
#[utoipa::path(
    post,
    path = "/api/v2/queue-exclusions",
    tag = "queue-exclusions",
    request_body = BulkQueueExclusionRequest,
    responses(
        (status = 200, description = "Excluded thread ids and optional provenance group", body = BulkQueueExclusionResponse),
        (status = 400, description = "Invalid input or non-active requested thread; malformed JSON is plain text", body = crate::ErrorBody<'static>),
        (status = 401, description = "Not authenticated", body = crate::ErrorBody<'static>),
        (status = 404, description = "Requested thread not found for this reader", body = crate::ErrorBody<'static>),
        (status = 415, description = "Body is not application/json (plain text)"),
        (status = 422, description = "JSON body does not match the request schema (plain text)"),
        (status = 503, description = "Database temporarily unavailable", body = crate::ErrorBody<'static>)
    ),
    security(("HTTPBearer" = []))
)]
pub async fn bulk_exclude(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Json(request): Json<BulkQueueExclusionRequest>,
) -> Result<Json<BulkQueueExclusionResponse>, ApiError> {
    let source = match request.source.as_ref() {
        Some(source) => {
            validate_source(source)?;
            Some(source)
        }
        None => None,
    };
    let manual = source.is_none();
    validate_thread_id_count(request.thread_ids.len())?;
    if manual && request.thread_ids.iter().any(|id| *id <= 0) {
        return Err(ApiError::NotFound("Requested thread not found".to_string()));
    }
    let thread_ids = normalize_thread_ids(request.thread_ids);
    if thread_ids.is_empty() {
        return Err(bad_request(
            "thread_ids must contain at least one positive id",
        ));
    }

    let mut connection = db::checkout(&state).await?;
    let transaction = connection.transaction().await.map_err(db::query_error)?;
    queue::lock_queue(&transaction, user.id()).await?;

    if manual {
        let excluded_thread_ids =
            exclude_manual_locked(&transaction, user.id(), &thread_ids).await?;
        transaction.commit().await.map_err(db::query_error)?;
        return Ok(Json(BulkQueueExclusionResponse {
            group: None,
            excluded_thread_ids,
        }));
    }

    // Lock the owned active candidates so concurrent writers serialize on the
    // same rows after the per-reader queue advisory lock.
    let rows = transaction
        .query(
            "SELECT id FROM threads \
             WHERE user_id = $1 AND id = ANY($2::int[]) AND status = 'active' \
             ORDER BY id FOR UPDATE",
            &[&user.id(), &thread_ids],
        )
        .await
        .map_err(db::query_error)?;
    let excluded_thread_ids: Vec<i32> = rows.iter().map(|row| row.get(0)).collect();

    if excluded_thread_ids.is_empty() {
        transaction.commit().await.map_err(db::query_error)?;
        return Ok(Json(BulkQueueExclusionResponse {
            group: None,
            excluded_thread_ids,
        }));
    }

    let Some(source) = source else {
        return Err(bad_request("source is required for bulk exclusion"));
    };
    let group_row = transaction
        .query_one(
            "INSERT INTO queue_exclusion_groups (user_id, source_kind, source_id, source_name) \
             VALUES ($1, $2, $3, $4) \
             RETURNING id, source_kind, source_id, source_name, \
                       to_char(created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"')",
            &[&user.id(), &source.kind, &source.id, &source.name.trim()],
        )
        .await
        .map_err(db::query_error)?;

    transaction
        .execute(
            "UPDATE threads SET status = 'excluded', queue_position = 0, \
                    queue_position_is_manual = false, queue_exclusion_group_id = $3 \
             WHERE user_id = $1 AND id = ANY($2::int[]) AND status = 'active'",
            &[
                &user.id(),
                &excluded_thread_ids,
                &group_row.get::<_, i32>(0),
            ],
        )
        .await
        .map_err(db::query_error)?;

    renormalize_active_queue(&transaction, user.id()).await?;
    transaction.commit().await.map_err(db::query_error)?;

    Ok(Json(BulkQueueExclusionResponse {
        group: Some(QueueExclusionGroup {
            id: group_row.get(0),
            source_kind: group_row.get(1),
            source_id: group_row.get(2),
            source_name: group_row.get(3),
            created_at: group_row.get(4),
        }),
        excluded_thread_ids,
    }))
}

/// Restore a set of excluded threads to the queue in one set-based write.
async fn restore_ids(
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

    delete_stop_reading_exclusions_for_restored_threads(&transaction, user_id, &excluded_ids)
        .await?;
    let restored = restore_locked_excluded_ids(&transaction, user_id, &excluded_ids).await?;
    transaction.commit().await.map_err(db::query_error)?;
    Ok(restored)
}

/// `POST /api/v2/queue-exclusions/restore` — restore an explicit set of threads.
#[utoipa::path(
    post,
    path = "/api/v2/queue-exclusions/restore",
    tag = "queue-exclusions",
    request_body = BulkQueueRestoreRequest,
    responses(
        (status = 200, description = "Restored thread ids", body = BulkQueueRestoreResponse),
        (status = 400, description = "Empty or oversized id list; malformed JSON is plain text", body = crate::ErrorBody<'static>),
        (status = 401, description = "Not authenticated", body = crate::ErrorBody<'static>),
        (status = 415, description = "Body is not application/json (plain text)"),
        (status = 422, description = "JSON body does not match the request schema (plain text)"),
        (status = 503, description = "Database temporarily unavailable", body = crate::ErrorBody<'static>)
    ),
    security(("HTTPBearer" = []))
)]
pub async fn bulk_restore(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Json(request): Json<BulkQueueRestoreRequest>,
) -> Result<Json<BulkQueueRestoreResponse>, ApiError> {
    validate_thread_id_count(request.thread_ids.len())?;
    let restored_thread_ids = restore_ids(&state, user.id(), request.thread_ids).await?;
    Ok(Json(BulkQueueRestoreResponse {
        restored_thread_ids,
    }))
}

/// `POST /api/v2/queue-exclusions/status:check` — scoped excluded-status lookup.
///
/// Returns which of the requested thread IDs are currently excluded for the
/// reader. Read-only and owner-scoped; used by container bulk actions instead of
/// scanning the excluded library.
#[utoipa::path(
    post,
    path = "/api/v2/queue-exclusions/status:check",
    tag = "queue-exclusions",
    request_body = ExcludedStatusCheckRequest,
    responses(
        (status = 200, description = "Excluded and active ids among the requested owned threads", body = ExcludedStatusCheckResponse),
        (status = 400, description = "Empty, oversized or non-positive id list; malformed JSON is plain text", body = crate::ErrorBody<'static>),
        (status = 401, description = "Not authenticated", body = crate::ErrorBody<'static>),
        (status = 415, description = "Body is not application/json (plain text)"),
        (status = 422, description = "JSON body does not match the request schema (plain text)"),
        (status = 503, description = "Database temporarily unavailable", body = crate::ErrorBody<'static>)
    ),
    security(("HTTPBearer" = []))
)]
pub async fn check_excluded_status(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Json(request): Json<ExcludedStatusCheckRequest>,
) -> Result<Json<ExcludedStatusCheckResponse>, ApiError> {
    validate_thread_id_count(request.thread_ids.len())?;
    let thread_ids = normalize_thread_ids(request.thread_ids);
    if thread_ids.is_empty() {
        return Err(bad_request(
            "thread_ids must contain at least one positive id",
        ));
    }

    let connection = db::checkout(&state).await?;
    let rows = connection
        .query(
            "SELECT id, status FROM threads \
             WHERE user_id = $1 AND id = ANY($2::int[]) AND status IN ('excluded', 'active') \
             ORDER BY id",
            &[&user.id(), &thread_ids],
        )
        .await
        .map_err(db::query_error)?;
    let mut excluded_thread_ids = Vec::new();
    let mut active_thread_ids = Vec::new();
    for row in &rows {
        let id: i32 = row.get(0);
        let status: &str = row.get(1);
        match status {
            "excluded" => excluded_thread_ids.push(id),
            "active" => active_thread_ids.push(id),
            _ => {}
        }
    }
    Ok(Json(ExcludedStatusCheckResponse {
        excluded_thread_ids,
        active_thread_ids,
    }))
}

/// `POST /api/v2/queue-exclusion-groups/{group_id}/restore` — restore a whole group.
///
/// Member selection and restore run in one locked transaction with the group
/// constraint enforced on selection/write to avoid restoring threads re-excluded
/// into a different group between selection and restore.
#[utoipa::path(
    post,
    path = "/api/v2/queue-exclusion-groups/{group_id}/restore",
    tag = "queue-exclusions",
    params(("group_id" = i32, Path, description = "Owned queue exclusion group identifier")),
    responses(
        (status = 200, description = "Thread ids restored from the exclusion group", body = BulkQueueRestoreResponse),
        (status = 400, description = "Non-positive group id; a malformed path id is plain text", body = crate::ErrorBody<'static>),
        (status = 401, description = "Not authenticated", body = crate::ErrorBody<'static>),
        (status = 503, description = "Database temporarily unavailable", body = crate::ErrorBody<'static>)
    ),
    security(("HTTPBearer" = []))
)]
pub async fn restore_group(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Path(group_id): Path<i32>,
) -> Result<Json<BulkQueueRestoreResponse>, ApiError> {
    if group_id <= 0 {
        return Err(bad_request("group_id must be positive"));
    }

    let mut connection = db::checkout(&state).await?;
    let transaction = connection.transaction().await.map_err(db::query_error)?;
    queue::lock_queue(&transaction, user.id()).await?;

    let rows = transaction
        .query(
            "SELECT t.id FROM threads t \
             JOIN queue_exclusion_groups g ON g.id = t.queue_exclusion_group_id \
             WHERE g.id = $1 AND g.user_id = $2 AND t.user_id = $2 \
               AND t.status = 'excluded' AND t.queue_exclusion_group_id = $1 \
             ORDER BY t.id FOR UPDATE OF t",
            &[&group_id, &user.id()],
        )
        .await
        .map_err(db::query_error)?;
    let thread_ids: Vec<i32> = rows.iter().map(|row| row.get(0)).collect();
    if thread_ids.is_empty() {
        transaction.commit().await.map_err(db::query_error)?;
        return Ok(Json(BulkQueueRestoreResponse {
            restored_thread_ids: Vec::new(),
        }));
    }

    delete_stop_reading_exclusions_for_restored_threads(&transaction, user.id(), &thread_ids)
        .await?;
    let restored_thread_ids =
        restore_locked_excluded_ids(&transaction, user.id(), &thread_ids).await?;
    transaction.commit().await.map_err(db::query_error)?;
    Ok(Json(BulkQueueRestoreResponse {
        restored_thread_ids,
    }))
}

/// The queue-exclusion operations, registered and documented from their handlers.
pub(crate) fn contract_routes() -> utoipa_axum::router::OpenApiRouter<Arc<AppState>> {
    utoipa_axum::router::OpenApiRouter::new()
        .routes(utoipa_axum::routes!(bulk_exclude))
        .routes(utoipa_axum::routes!(bulk_restore))
        .routes(utoipa_axum::routes!(check_excluded_status))
        .routes(utoipa_axum::routes!(restore_group))
}

#[cfg(test)]
mod contract_tests;
