//! Native cutover of the blocked-roll prerequisite switch:
//! `POST /api/v2/roll/switch-prerequisite`.
//!
//! The Python handler chain (`app/api/roll_recovery_switch.py` ->
//! `app.roll_recovery_switch.switch_pending_roll_to_prerequisite`) is the
//! behavioral oracle. This module keeps the request/response contract, the
//! owner scope, the per-reader session serialization, the 404/409 conflict
//! shapes (including the refreshed roll-recovery payload), the
//! `dependency_recovery` roll event, and the session pointer move when a
//! legacy session row exists. No session is created (#4350): sessionless
//! readers derive the pending pointer from `events` under the same locks.
//!
//! Eligibility is the same Reading List authority the native Roll offer uses, and
//! the refreshed guidance is projected by the bounded recovery builder in
//! `roll_recovery`, so a client cannot be told a stale prerequisite is current.
#![forbid(unsafe_code)]
use crate::{
    auth::AuthenticatedUser,
    db, option_inputs, queue, reading_session,
    roll_recovery::{pending_roll_recovery, RollRecovery},
    ApiError, AppState,
};
use axum::{
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{collections::HashSet, sync::Arc};

/// Request body for accepting one current recovery recommendation.
#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct RollPrerequisiteSwitchRequest {
    /// Recommended continuity-node type. Only concrete issues are accepted.
    pub node_type: String,
    /// Recommended continuity-node identifier.
    pub node_id: i32,
}

/// Durable active-target state after accepting a recovery recommendation.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct RollPrerequisiteSwitchResponse {
    pub original_thread_id: i32,
    pub target_thread_id: i32,
    pub target_thread_title: String,
    pub target_issue_id: i32,
    pub target_issue_number: String,
    pub changed: bool,
}

/// The 409 shapes the Python handler emits, both as a structured FastAPI detail.
enum SwitchError {
    Api(ApiError),
    Conflict(Value),
}

impl From<ApiError> for SwitchError {
    fn from(error: ApiError) -> Self {
        Self::Api(error)
    }
}

impl IntoResponse for SwitchError {
    fn into_response(self) -> Response {
        match self {
            Self::Api(error) => error.into_response(),
            Self::Conflict(detail) => {
                (StatusCode::CONFLICT, Json(json!({ "detail": detail }))).into_response()
            }
        }
    }
}

/// Build the conflict detail that tells the client to refresh the guidance.
fn stale(recovery: Option<RollRecovery>) -> SwitchError {
    let mut detail = json!({
        "code": "stale_roll_recovery",
        "message": "The blocked-roll guidance changed. Refresh and choose a current prerequisite.",
    });
    if let Some(recovery) = recovery {
        if let Ok(value) = serde_json::to_value(&recovery) {
            detail["roll_recovery"] = value;
        }
    }
    SwitchError::Conflict(detail)
}

/// Build the no-pending-roll conflict detail.
fn no_pending_roll() -> SwitchError {
    SwitchError::Conflict(json!({
        "code": "no_pending_roll",
        "message": "There is no pending roll to recover.",
    }))
}

/// Whether the request targets the one supported continuity-node type.
fn is_supported_node_type(node_type: &str) -> bool {
    node_type == "issue"
}

/// The selected issue and its owning thread, scoped to the reader.
pub(crate) struct TargetRow {
    pub(crate) issue_id: i32,
    pub(crate) issue_number: String,
    pub(crate) issue_status: String,
    pub(crate) thread_id: i32,
    pub(crate) thread_title: String,
    pub(crate) thread_status: String,
}

/// Read the selected prerequisite only after the session lock is held.
async fn fetch_target(
    tx: &tokio_postgres::Transaction<'_>,
    node_id: i32,
    user_id: i32,
) -> Result<Option<TargetRow>, ApiError> {
    let row = tx
        .query_opt(
            "SELECT i.id, i.issue_number, i.status,
                    t.id, t.title, t.status
             FROM issues i
             JOIN threads t ON t.id = i.thread_id
             WHERE i.id = $1 AND t.user_id = $2",
            &[&node_id, &user_id],
        )
        .await
        .map_err(db::query_error)?;
    row.map(|row| -> Result<TargetRow, ApiError> {
        Ok(TargetRow {
            issue_id: row.try_get(0).map_err(db::query_error)?,
            issue_number: row.try_get(1).map_err(db::query_error)?,
            issue_status: row.try_get(2).map_err(db::query_error)?,
            thread_id: row.try_get(3).map_err(db::query_error)?,
            thread_title: row.try_get(4).map_err(db::query_error)?,
            thread_status: row.try_get(5).map_err(db::query_error)?,
        })
    })
    .transpose()
}

/// Read the durable snooze list of the optional legacy session bridge.
async fn fetch_snoozed_ids(
    tx: &tokio_postgres::Transaction<'_>,
    session_id: i32,
    user_id: i32,
) -> Result<Option<Vec<i32>>, ApiError> {
    let row = tx
        .query_one(
            // `snoozed_thread_ids` is a SQLAlchemy `json` column, so it is read
            // as text and decoded by `reading_session::decode_thread_ids`
            // (#4850); a direct `Vec<i32>` read is a client-side type mismatch.
            "SELECT snoozed_thread_ids::text
             FROM sessions
             WHERE id = $1 AND user_id = $2
             FOR UPDATE",
            &[&session_id, &user_id],
        )
        .await
        .map_err(db::query_error)?;
    let snoozed: Option<String> = row.try_get(0).map_err(db::query_error)?;
    reading_session::decode_thread_ids(snoozed)
}

/// Read the reader's current logical die for the event record.
async fn current_die(
    tx: &tokio_postgres::Transaction<'_>,
    user: AuthenticatedUser,
) -> Result<i32, ApiError> {
    crate::dice_state::current_die(tx, user).await
}

/// Accept one current blocked-roll prerequisite and move the session pointer.
#[utoipa::path(
    post,
    path = "/api/v2/roll/switch-prerequisite",
    tag = "roll",
    operation_id = "switch_prerequisite",
    request_body = RollPrerequisiteSwitchRequest,
    responses(
        (status = 200, description = "Durable active target after accepting the prerequisite", body = RollPrerequisiteSwitchResponse),
        (status = 400, description = "Body is not valid JSON (plain text)"),
        (status = 415, description = "Body is not application/json (plain text)"),
        (status = 401, description = "Not authenticated", body = crate::ErrorBody<'static>),
        (status = 404, description = "Selected issue was not found for this reader", body = crate::ErrorBody<'static>),
        (status = 409, description = "No pending roll, or the guidance is stale", body = crate::ErrorBody<'static>),
        (status = 422, description = "Unsupported continuity-node type, or the JSON body does not match the request schema (plain text)", body = crate::ErrorBody<'static>),
        (status = 500, description = "Invalid reading constraints", body = crate::ErrorBody<'static>),
        (status = 503, description = "Database temporarily unavailable", body = crate::ErrorBody<'static>)
    ),
    security(("HTTPBearer" = []))
)]
pub async fn switch_prerequisite(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Json(request): Json<RollPrerequisiteSwitchRequest>,
) -> Response {
    match switch(state, user, request).await {
        Ok(body) => Json(body).into_response(),
        Err(error) => error.into_response(),
    }
}

async fn switch(
    state: Arc<AppState>,
    user: AuthenticatedUser,
    request: RollPrerequisiteSwitchRequest,
) -> Result<RollPrerequisiteSwitchResponse, SwitchError> {
    if !is_supported_node_type(&request.node_type) {
        return Err(SwitchError::Api(ApiError::Unprocessable(
            "Only issue prerequisites can be selected".to_string(),
        )));
    }

    // No session is resolved or initialized before the locked transaction
    // (#4350): the optional pending bridge and the event-derived pending
    // offer resolve inside it (see `pending_offer_thread`).
    // Read-only Reading List snapshot before the write connection so this request
    // never nests two pool checkouts.
    let validated = option_inputs::load_option_inputs_contained(&state, user).await?;
    let candidates = validated.eligible_frontiers().map_err(|e| {
        tracing::debug!(
            error_kind = crate::error_kind(&e),
            "preserved underlying error before mapping"
        );
        SwitchError::Api(ApiError::Internal(
            "Invalid reading constraints".to_string(),
        ))
    })?;

    let mut pending = crate::dice_api::Pending::new(db::checkout(&state).await?);
    let tx = pending
        .connection()
        .build_transaction()
        .isolation_level(tokio_postgres::IsolationLevel::ReadCommitted)
        .start()
        .await
        .map_err(db::query_error)?;
    // Global lock order (queue advisory, then per-reader session lock, then
    // row locks), as in setCurrentIssue: the pending pointer is derived or
    // locked only after both advisory locks are held.
    queue::lock_queue(&tx, user.id()).await?;
    tx.query_one(
        "SELECT pg_advisory_xact_lock($1::bigint)",
        &[&(user.id() as i64)],
    )
    .await
    .map_err(db::query_error)?;

    // The owner-scoped prerequisite lookup runs before the pending-pointer
    // gate: a missing or foreign issue keeps its documented 404 even for a
    // reader with no pending offer at all (the retired session gate used to
    // answer 404 here; #4350 sessionless readers have no session gate, so the
    // named issue is checked first and the no-pending case is the precise 409).
    let target = fetch_target(&tx, request.node_id, user.id()).await?;
    let target = match target {
        Some(target) => target,
        None => {
            tx.rollback().await.map_err(db::query_error)?;
            return Err(SwitchError::Api(ApiError::NotFound(format!(
                "Issue {} not found",
                request.node_id
            ))));
        }
    };

    let (session_id, original_thread_id) =
        crate::reading_session_write::pending_offer_thread(&tx, user).await?;
    let snoozed = match session_id {
        Some(id) => fetch_snoozed_ids(&tx, id, user.id()).await?,
        None => None,
    };
    let original_thread_id = match original_thread_id {
        Some(thread_id) => thread_id,
        None => {
            tx.rollback().await.map_err(db::query_error)?;
            return Err(no_pending_roll());
        }
    };

    // A selected prerequisite must still be the unread frontier of an eligible,
    // active series owned by this reader.
    let frontier = candidates
        .iter()
        .find(|candidate| candidate.thread_id == target.thread_id);
    let stale_target = target.issue_status != "unread"
        || frontier.is_none_or(|candidate| candidate.issue_id != target.issue_id)
        || target.thread_status != "active";
    if stale_target {
        let recovery = pending_roll_recovery(
            &validated,
            Some(original_thread_id),
            &HashSet::new(),
            &candidates,
        )
        .map_err(SwitchError::Api)?;
        tx.rollback().await.map_err(db::query_error)?;
        return Err(stale(recovery));
    }

    // Already pointing at the selected prerequisite: success without another
    // event, matching the Python idempotency for a repeated request.
    if original_thread_id == target.thread_id {
        tx.rollback().await.map_err(db::query_error)?;
        return Ok(RollPrerequisiteSwitchResponse {
            original_thread_id,
            target_thread_id: target.thread_id,
            target_thread_title: target.thread_title,
            target_issue_id: target.issue_id,
            target_issue_number: target.issue_number,
            changed: false,
        });
    }

    // The refreshed guidance must still list exactly this prerequisite.
    let recovery = pending_roll_recovery(
        &validated,
        Some(original_thread_id),
        &HashSet::new(),
        &candidates,
    )
    .map_err(SwitchError::Api)?;
    let recovery = match recovery {
        Some(recovery) => recovery,
        None => {
            tx.rollback().await.map_err(db::query_error)?;
            return Err(stale(None));
        }
    };
    let allowed = recovery.readable_prerequisites.iter().any(|prerequisite| {
        prerequisite.get("node_type").and_then(|v| v.as_str()) == Some("issue")
            && prerequisite.get("node_id").and_then(|v| v.as_i64()) == Some(target.issue_id as i64)
    });
    if !allowed {
        tx.rollback().await.map_err(db::query_error)?;
        return Err(stale(Some(recovery)));
    }

    // Clear only the durable session snooze for the newly selected series; the
    // original blocked roll and its audit trail stay intact.
    let had_snooze_row = snoozed.is_some();
    let mut snoozed_ids = snoozed.clone().unwrap_or_default();
    snoozed_ids.retain(|thread_id| *thread_id != target.thread_id);

    let die = current_die(&tx, user).await?;
    persist_switch_prerequisite(
        &tx,
        user,
        session_id,
        &target,
        die,
        &snoozed_ids,
        had_snooze_row,
    )
    .await?;

    tx.commit().await.map_err(db::query_error)?;
    pending.release();

    Ok(RollPrerequisiteSwitchResponse {
        original_thread_id,
        target_thread_id: target.thread_id,
        target_thread_title: target.thread_title,
        target_issue_id: target.issue_id,
        target_issue_number: target.issue_number,
        changed: true,
    })
}

/// Persist the accepted prerequisite: the `dependency_recovery` roll event,
/// the optional session-snooze cleanup, and the session pointer move when a
/// legacy session row exists. Sessionless switches stamp the event with a
/// NULL session and create nothing; the event itself then carries the
/// pending offer for event-derived readers. Extracted so the real write
/// path can be exercised against disposable PostgreSQL.
pub(crate) async fn persist_switch_prerequisite(
    tx: &tokio_postgres::Transaction<'_>,
    user: AuthenticatedUser,
    session_id: Option<i32>,
    target: &TargetRow,
    die: i32,
    snoozed_ids: &[i32],
    had_snooze_row: bool,
) -> Result<(), ApiError> {
    tx.execute(
        "INSERT INTO events
           (type,user_id,session_id,selected_thread_id,issue_id,issue_number,
            die,result,selection_method,timestamp)
         VALUES ('roll',$1,$2,$3,$4,$5,$6,0,'dependency_recovery',NOW())",
        &[
            &user.id(),
            &session_id,
            &target.thread_id,
            &target.issue_id,
            &target.issue_number,
            &die,
        ],
    )
    .await
    .map_err(db::query_error)?;

    if had_snooze_row {
        if let Some(session_id) = session_id {
            tx.execute(
                "UPDATE sessions SET snoozed_thread_ids = $1::text::json
                 WHERE id = $2 AND user_id = $3",
                &[
                    &serde_json::to_string(snoozed_ids)
                        .map_err(|_| ApiError::Internal("Invalid snooze state".to_string()))?,
                    &session_id,
                    &user.id(),
                ],
            )
            .await
            .map_err(db::query_error)?;
        }
    }

    if let Some(session_id) = session_id {
        let updated = tx
            .execute(
                "UPDATE sessions
                 SET pending_thread_id=$1,pending_issue_id=$2,pending_thread_updated_at=NOW()
                 WHERE id=$3 AND user_id=$4",
                &[&target.thread_id, &target.issue_id, &session_id, &user.id()],
            )
            .await
            .map_err(db::query_error)?;
        if updated != 1 {
            return Err(ApiError::Conflict(
                "Reading session changed; try again".to_string(),
            ));
        }
    }
    Ok(())
}

/// The documented operations in this module, registered from their handlers
/// for both the application router and the canonical OpenAPI document (#6758).
pub(crate) fn contract_routes() -> utoipa_axum::router::OpenApiRouter<Arc<AppState>> {
    utoipa_axum::router::OpenApiRouter::new().routes(utoipa_axum::routes!(switch_prerequisite))
}

#[cfg(test)]
mod tests;
