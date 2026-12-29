//! Remove a temporary snooze and optionally restore the pending roll and die.

use super::write_through;
use crate::{
    auth::{AuthenticatedUser, VerifiedAccessClaims},
    db, dice_api, option_inputs, ApiError, AppState,
};
use axum::{
    extract::{Query, State},
    Json,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::sync::Arc;
use tokio_postgres::IsolationLevel;
use uuid::Uuid;

/// Request body for unsnoozing a thread.
#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct UnsnoozeRequest {
    /// The thread ID to unsnooze. Idempotent: an already-removed snooze succeeds.
    pub thread_id: i32,
}

/// Response for unsnooze, mirroring the roll offer shape so the UI can rehydrate.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub(crate) struct UnsnoozeResponse {
    pub thread_id: i32,
    pub title: String,
    pub issues_remaining: i32,
    pub queue_position: i32,
    pub die_size: i32,
    pub result: i32,
    // not-pagination: legacy Roll offer display field kept for wire
    // compatibility; it is not a list page position.
    pub offset: i32,
    #[schema(required)]
    pub issue_id: Option<i32>,
    #[schema(required)]
    pub issue_number: Option<String>,
    #[schema(required)]
    pub next_issue_id: Option<i32>,
    #[schema(required)]
    pub next_issue_number: Option<String>,
    #[schema(required)]
    pub total_issues: Option<i32>,
    #[schema(required)]
    pub reading_progress: Option<String>,
    #[schema(required)]
    pub explanation: Option<String>,
    #[schema(required)]
    pub last_rolled_result: Option<i32>,
    #[schema(required)]
    pub unsnoozed_thread_id: Option<i32>,
    /// True when the pending roll and die were restored; false when only the
    /// snooze was removed (older snooze, later die choice, or an already-removed
    /// snooze replayed after a lost response).
    pub restored: bool,
    #[serde(flatten)]
    pub write_through: write_through::RollWriteThrough,
}

/// Remove a temporary snooze. When it is the latest snooze and no later die
/// action exists, also restore it as the pending roll and revert the die.
#[utoipa::path(
    post,
    path = "/api/v2/roll/unsnooze",
    tag = "roll",
    operation_id = "unsnooze",
    request_body = UnsnoozeRequest,
    params(crate::roll_resources::EligibleIssueIdsQuery),
    responses(
        (status = 200, description = "Restored the previously snoozed roll", body = UnsnoozeResponse),
        (status = 400, description = "Body is not valid JSON (plain text)"),
        (status = 415, description = "Body is not application/json (plain text)"),
        (status = 401, description = "Not authenticated", body = crate::ErrorBody<'static>),
        (status = 404, description = "Thread not found", body = crate::ErrorBody<'static>),
        (status = 409, description = "Reading session changed", body = crate::ErrorBody<'static>),
        (status = 422, description = "The JSON body does not match the request schema (plain text)"),
        (status = 500, description = "Unsnooze projection unavailable", body = crate::ErrorBody<'static>),
        (status = 503, description = "Database temporarily unavailable", body = crate::ErrorBody<'static>)
    ),
    security(("HTTPBearer" = []))
)]
pub(crate) async fn unsnooze(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    claims: VerifiedAccessClaims,
    Query(query): Query<crate::roll_resources::EligibleIssueIdsQuery>,
    Json(request): Json<UnsnoozeRequest>,
) -> Result<Json<UnsnoozeResponse>, ApiError> {
    let snoozed = write_through::after_unsnooze(query.snoozed.as_deref(), request.thread_id)?;
    // Event-derived restore (#4350, completed by #3230): the newest-event
    // check, the die and the restored pending selection all come from
    // `events`/`dice_state`; no session is resolved, created or written.

    let mut pending = dice_api::Pending::new(db::checkout(&state).await?);
    let tx = pending
        .connection()
        .build_transaction()
        .isolation_level(IsolationLevel::ReadCommitted)
        .start()
        .await
        .map_err(db::query_error)?;

    // Per-reader advisory lock, same as offer.
    tx.query_one(
        "SELECT pg_advisory_xact_lock($1::bigint)",
        &[&(user.id() as i64)],
    )
    .await
    .map_err(db::query_error)?;

    crate::thread_snoozes::remove_snooze(&tx, user.id(), request.thread_id).await?;
    let version_before = write_through::version_before(&tx, user.id(), true).await?;
    // One snapshot, on the connection that already holds the lock (#7814).
    let validated = option_inputs::compact::load_contained_in_transaction(&tx, user).await?;
    let eligible_ids = crate::threads::eligible_candidate_ids(&validated)?;

    // Removing the cookie entry is still the client's job. The pending
    // roll and die are restored only when the newest event of any kind is the
    // snooze of this series, so an unsnooze never erases a newer decision
    // (manual pick, die choice, rating, undo, reset) and a replay after a lost
    // response (newest event: the unsnooze itself) changes nothing.
    let mut die_size = crate::dice_state::current_die(&tx, user).await?;
    let mut restored = false;
    let latest_event = tx
        .query_opt(
            "SELECT type, thread_id, die FROM events
             WHERE user_id = $1
             ORDER BY timestamp DESC, id DESC LIMIT 1",
            &[&user.id()],
        )
        .await
        .map_err(db::query_error)?;
    if let Some(event) = latest_event {
        let event_type: String = event.try_get(0).map_err(db::query_error)?;
        let event_thread: Option<i32> = event.try_get(1).map_err(db::query_error)?;
        // Non-dice events (e.g. queue `reorder`) carry a NULL die; read it
        // as optional and only use it for a matching snooze event.
        let event_die: Option<i32> = event.try_get(2).map_err(db::query_error)?;
        if let ("snooze", Some(thread), Some(die_before)) =
            (event_type.as_str(), event_thread, event_die)
        {
            // The series must still belong in the pool: removing it from the
            // Queue changes status without recording an event.
            let still_active: bool = tx
                .query_opt(
                    "SELECT status = 'active' FROM threads WHERE id = $1 AND user_id = $2",
                    &[&request.thread_id, &user.id()],
                )
                .await
                .map_err(db::query_error)?
                .map(|row| row.get(0))
                .unwrap_or(false);
            if thread == request.thread_id && still_active {
                // #3230: unsnooze event carries restored pending; no retired session bridge.
                let unsnooze_key = format!("{}-unsnooze", Uuid::new_v4());
                let context = json!({
                    "dice_command_key": unsnooze_key,
                    "dice_command": { "kind": "unsnooze", "thread_id": request.thread_id },
                });
                tx.execute(
                    "INSERT INTO events
                       (user_id, type, timestamp, die, die_after, thread_id, context, dice_command_key)
                     VALUES ($1, 'unsnooze', clock_timestamp(), $2, $3, $4, $5::text::json, $6)",
                    &[
                        &user.id(),
                        &die_before,
                        &die_before,
                        &request.thread_id,
                        &context.to_string(),
                        &unsnooze_key,
                    ],
                )
                .await
                .map_err(db::query_error)?;
                die_size = die_before;
                restored = true;
            }
        }
    }
    let snoozed_thread = request.thread_id;
    let pool = match write_through::committed_version(&tx, user.id(), version_before).await? {
        Some(version) => Some(
            write_through::pool_in(&tx, user.id(), &validated, &snoozed, die_size, version).await?,
        ),
        None => None,
    };
    tx.commit().await.map_err(db::query_error)?;

    // Fetch metadata for the restored thread.
    let metadata =
        super::offer_metadata(&*pending.connection(), user, snoozed_thread, eligible_ids).await?;
    pending.release();
    let write_through = write_through::project(&state, &claims, snoozed, pool).await;
    Ok(Json(UnsnoozeResponse {
        thread_id: metadata.thread_id,
        title: metadata.title,
        issues_remaining: metadata.issues_remaining,
        queue_position: metadata.queue_position,
        die_size,
        result: 0, // No roll result for unsnooze
        offset: 0,
        issue_id: metadata.next_unread_issue_id,
        issue_number: metadata.next_unread_issue_number.clone(),
        next_issue_id: metadata.next_unread_issue_id,
        next_issue_number: metadata.next_unread_issue_number,
        total_issues: metadata.total_issues,
        reading_progress: metadata.reading_progress,
        explanation: None,
        last_rolled_result: None,
        unsnoozed_thread_id: Some(snoozed_thread),
        restored,
        write_through,
    }))
}
