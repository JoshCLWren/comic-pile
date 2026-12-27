//! Queue resources and the write-through a queue move or shuffle returns (#7514).
//!
//! A successful move or shuffle returns what it changed: the Roll die state,
//! the eligible pool, its pool version and the first Queue page. The browser
//! writes them into its cache and skips the follow-up reads. Each part is read
//! by the same code as its GET (`/api/v2/roll/die-state`,
//! `/api/v2/roll/eligible-issue-ids` and `/api/v2/threads`) after the write
//! commits, so it equals a fresh read. A part that fails to load is left out,
//! and the browser then reads it again as before.
use super::{create_queue_order, update_queue_entry, QueueEntryPatch, QueueOrderRequest};
use crate::{
    auth::{AuthenticatedUser, VerifiedAccessClaims},
    db,
    roll_offer::write_through::RollWriteThrough,
    roll_resources::{
        mutation_projection::{die_projection, eligible_projection},
        EligibleIssueIdsQuery, RollEligibleIssueIdsResponse,
    },
    thread_snoozes,
    threads::{list_threads, ThreadListQuery, ThreadListResponse},
    ApiError, AppState,
};
use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    Json,
};
use serde::Serialize;
use std::collections::HashSet;
use std::sync::Arc;

/// Rows in the first Queue page a write returns: the browser's Queue page size.
pub(super) const QUEUE_PAGE_SIZE: i64 = 50;

/// Resources a queue move or shuffle changed. Every field is absent on a read,
/// or when that part could not be loaded.
#[derive(Debug, Default, Serialize, utoipa::ToSchema)]
pub struct QueueWriteThrough {
    #[serde(flatten)]
    pub roll: RollWriteThrough,
    /// First Queue page in queue order, as
    /// `GET /api/v2/threads?sort=position&page_size=50` returns it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub queue_page: Option<ThreadListResponse>,
}

/// Queue entry resource returned by GET and PATCH.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct QueueEntryResponse {
    /// Canonical queue-entry identity: the owned Thread id.
    pub thread_id: i32,
    /// One-based dense reader-visible Queue ordinal.
    pub position: i32,
    /// Content revision of the reader's current queue order.
    ///
    /// Derived from the durable ordering state on every read, so it changes
    /// whenever any writer changes the order and stays equal while the order is
    /// unchanged. It is a change-detection token, not a persisted per-entry
    /// counter and not the #3227 sparse order key.
    pub ordering_version: i64,
    #[serde(flatten)]
    pub write_through: QueueWriteThrough,
}

/// Durable queue-order revision.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct QueueOrderResponse {
    /// Persisted `events.id` of this queue-order revision.
    pub event_id: i32,
    /// True when an identical `idempotency_key` was already committed.
    pub replayed: bool,
    /// Number of entries whose position this revision wrote.
    pub shuffled: i32,
    #[serde(flatten)]
    pub write_through: QueueWriteThrough,
}

/// The pool the eligible-issue GET returns: without the browser's snoozes and
/// without the reader's active saved ones. The reply still names only the
/// browser's list, because the browser compares it with its own.
async fn pool_without_snoozes(
    state: &AppState,
    claims: &VerifiedAccessClaims,
    browser: &HashSet<i32>,
) -> Result<RollEligibleIssueIdsResponse, ApiError> {
    let mut excluded = browser.clone();
    {
        let connection = db::checkout(state).await?;
        thread_snoozes::include_active(&connection, claims.username(), &mut excluded).await?;
    }
    Ok(eligible_projection(state, claims, &excluded).await?.0)
}

/// Read the Roll resources after a committed queue write. It runs the same
/// reads as the die-state and eligible-pool GETs. A failed read returns an
/// empty value so it never fails the committed write.
async fn read_after_commit(
    state: &AppState,
    claims: &VerifiedAccessClaims,
    snoozed: HashSet<i32>,
) -> RollWriteThrough {
    let pool = match pool_without_snoozes(state, claims, &snoozed).await {
        Ok(pool) => pool,
        Err(error) => {
            tracing::warn!(
                ?error,
                "queue write committed but the Roll pool is unavailable"
            );
            return RollWriteThrough::default();
        }
    };
    match die_projection(state, claims).await {
        Ok(die) if die.die == pool.die => {
            let mut snoozed_thread_ids: Vec<i32> = snoozed.into_iter().collect();
            snoozed_thread_ids.sort_unstable();
            RollWriteThrough {
                pool_version: Some(pool.pool_version),
                die_state: Some(die),
                eligible_issue_ids: Some(pool),
                snoozed_thread_ids: Some(snoozed_thread_ids),
            }
        }
        Ok(_) => RollWriteThrough::default(),
        Err(error) => {
            tracing::warn!(
                ?error,
                "queue write committed but the Roll die state is unavailable"
            );
            RollWriteThrough::default()
        }
    }
}

/// Read what a committed queue write changed. Call it after the write
/// connection is released. The write has committed, so a failed read leaves
/// its part out and never fails the request.
pub(super) async fn read(
    state: &Arc<AppState>,
    claims: VerifiedAccessClaims,
    snoozed: Option<&str>,
) -> QueueWriteThrough {
    let roll = match thread_snoozes::parse_snoozed(snoozed) {
        Ok(snoozed) => read_after_commit(state, &claims, snoozed).await,
        Err(_) => RollWriteThrough::default(),
    };
    // The same request the Queue page sends for its first page.
    let query = ThreadListQuery {
        sort: Some("position".to_owned()),
        page_size: Some(QUEUE_PAGE_SIZE),
        ..ThreadListQuery::default()
    };
    let queue_page = match list_threads(State(Arc::clone(state)), claims, Query(query)).await {
        Ok(page) => Some(page.0),
        Err(error) => {
            tracing::warn!(
                ?error,
                "queue write committed but the Queue page is unavailable"
            );
            None
        }
    };
    QueueWriteThrough { roll, queue_page }
}

/// Move one owned queue entry, then return what the move changed.
#[utoipa::path(
    patch,
    path = "/api/v2/queue-entries/{thread_id}",
    operation_id = "update_queue_entry",
    tag = "queue-entries",
    params(("thread_id" = i32, Path, description = "Owned Thread identifier"), EligibleIssueIdsQuery),
    request_body = QueueEntryPatch,
    responses(
        (status = 200, description = "Updated queue entry with the Roll pool and first Queue page it changed", body = QueueEntryResponse),
        (status = 400, description = "Invalid target position; a malformed path id or JSON body is plain text", body = crate::ErrorBody<'static>),
        (status = 401, description = "Not authenticated", body = crate::ErrorBody<'static>),
        (status = 404, description = "Queue entry not found", body = crate::ErrorBody<'static>),
        (status = 415, description = "Body is not application/json (plain text)"),
        (status = 422, description = "JSON body does not match the request schema (plain text)"),
        (status = 503, description = "Database temporarily unavailable", body = crate::ErrorBody<'static>)
    ),
    security(("HTTPBearer" = []))
)]
pub async fn patch_queue_entry(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    claims: VerifiedAccessClaims,
    path: Path<i32>,
    Query(query): Query<EligibleIssueIdsQuery>,
    patch: Json<QueueEntryPatch>,
) -> Result<Json<QueueEntryResponse>, ApiError> {
    let Json(mut response) =
        update_queue_entry(State(Arc::clone(&state)), user, path, patch).await?;
    response.write_through = read(&state, claims, query.snoozed.as_deref()).await;
    Ok(Json(response))
}

/// Shuffle the reader's queue, then return what the shuffle changed.
#[utoipa::path(
    post,
    path = "/api/v2/queue-orders",
    operation_id = "create_queue_order",
    tag = "queue-orders",
    params(EligibleIssueIdsQuery),
    request_body = QueueOrderRequest,
    responses(
        (status = 201, description = "Queue-order revision created, with the Roll pool and first Queue page it changed", body = QueueOrderResponse),
        (status = 200, description = "Idempotent replay of the recorded revision, with the current Roll pool and first Queue page", body = QueueOrderResponse),
        (status = 400, description = "Invalid idempotency key; malformed JSON is plain text", body = crate::ErrorBody<'static>),
        (status = 401, description = "Not authenticated", body = crate::ErrorBody<'static>),
        (status = 415, description = "Body is not application/json (plain text)"),
        (status = 422, description = "JSON body does not match the request schema (plain text)"),
        (status = 503, description = "Database temporarily unavailable", body = crate::ErrorBody<'static>)
    ),
    security(("HTTPBearer" = []))
)]
pub async fn post_queue_order(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    claims: VerifiedAccessClaims,
    Query(query): Query<EligibleIssueIdsQuery>,
    request: Json<QueueOrderRequest>,
) -> Result<(StatusCode, Json<QueueOrderResponse>), ApiError> {
    let (status, Json(mut response)) =
        create_queue_order(State(Arc::clone(&state)), user, request).await?;
    response.write_through = read(&state, claims, query.snoozed.as_deref()).await;
    Ok((status, Json(response)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_read_response_serializes_only_its_own_fields() {
        let value = serde_json::to_value(QueueEntryResponse {
            thread_id: 7,
            position: 2,
            ordering_version: 9,
            write_through: QueueWriteThrough::default(),
        })
        .unwrap();
        assert_eq!(
            value,
            serde_json::json!({"thread_id": 7, "position": 2, "ordering_version": 9})
        );
    }
}
