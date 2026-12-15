//! Same-path Rust cutover for browser-called reading-mode operations (#4840, parent #4335).
//!
//! Preserves the Python wire contract at the same methods and exact paths (`GET/PUT
//! /api/v2/reading-mode`, `POST .../suggestion-dismissals` and `POST .../suggestions`);
//! only the implementation moves from
//! Python FastAPI to the native Roll binary. No frontend URL changes.
//!
//! Parity notes (Python oracle is `app/services/reading_mode.py` +
//! `app/services/reading_quiz.py`):
//! - Session resolution is `reading_session::initialize` (get-or-create with
//!   advisory lock, projection + start snapshot) on the write paths that
//!   must durably store mode state (PUT, suggestion), matching Python
//!   `get_or_create`. GET and dismissal are sessionless (#4350): they
//!   resolve the live session read-only and create no row — a reader
//!   without one gets the same null fields with `suggested=false` that a
//!   freshly created row would have returned. Mode state still lives only
//!   on the sessions row, so PUT/suggestion storage remains bridged until
//!   an event-derived home exists.
//! - `PUT /api/v2/reading-mode` validates `source` then resolves quiz answers
//!   before any session work (no session is created on a 422), mirroring the
//!   Python service order (`if source not in values`, `resolve_quiz_answers`,
//!   `is_valid_reading_mode`, then `_get_active_session`).
//! - Quiz mapping is the shared contract: `brainpower` easy/normal/substantial
//!   -> light/balanced/deep, `pick` momentum/familiar/explore/random ->
//!   momentum/familiar/explore/random. Both axes must resolve.
//! - Manual entries require both `bandwidth` and `intent` non-empty and valid.
//! - Every 200 body is `{bandwidth, intent, source, suggested}` (only `suggested` is never null).
//! - Business 422s return `{detail: "<python message>"}` with the exact
//!   Python strings: invalid source, provide-either, invalid values,
//!   unknown question, unknown answer, partial answers.
#![forbid(unsafe_code)]

use crate::{
    auth::AuthenticatedUser,
    db, queue,
    reading_session::{self, SessionPolicy},
    ApiError, AppState,
};
use axum::{extract::State, Json};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, sync::Arc};
use utoipa_axum::router::OpenApiRouter;

/// Current reading-mode state for the active session (wire response).
#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct ReadingModeResponse {
    #[schema(required)]
    pub bandwidth: Option<String>,
    #[schema(required)]
    pub intent: Option<String>,
    #[schema(required)]
    pub source: Option<String>,
    pub suggested: bool,
}

/// Set request: `source` is required; `answers` (quiz) or resolved
/// `bandwidth`+`intent` (manual) supplies the mode, as in Python.
#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct ReadingModeSetRequest {
    pub bandwidth: Option<String>,
    pub intent: Option<String>,
    pub answers: Option<BTreeMap<String, String>>,
    pub source: String,
}

fn unprocessable(detail: String) -> ApiError {
    ApiError::Unprocessable(detail)
}

fn is_valid_reading_mode(bandwidth: &str, intent: &str) -> bool {
    matches!(bandwidth, "light" | "balanced" | "deep")
        && matches!(intent, "momentum" | "familiar" | "explore" | "random")
}

/// Resolve quiz answers exactly like Python `resolve_quiz_answers`.
/// Returns `(bandwidth, intent)` or the Python `QuizResolutionError` detail string (mapped to 422 by callers).
fn resolve_quiz_answers(answers: &BTreeMap<String, String>) -> Result<(String, String), String> {
    let mut bandwidth: Option<String> = None;
    let mut intent: Option<String> = None;
    for (question_id, answer_id) in answers {
        match question_id.as_str() {
            "brainpower" => match answer_id.as_str() {
                "easy" => bandwidth = Some("light".to_string()),
                "normal" => bandwidth = Some("balanced".to_string()),
                "substantial" => bandwidth = Some("deep".to_string()),
                _ => {
                    return Err(format!(
                        "Unknown answer '{answer_id}' for question '{question_id}'"
                    ))
                }
            },
            "pick" => match answer_id.as_str() {
                "momentum" => intent = Some("momentum".to_string()),
                "familiar" => intent = Some("familiar".to_string()),
                "explore" => intent = Some("explore".to_string()),
                "random" => intent = Some("random".to_string()),
                _ => {
                    return Err(format!(
                        "Unknown answer '{answer_id}' for question '{question_id}'"
                    ))
                }
            },
            _ => return Err(format!("Unknown quiz question: '{question_id}'")),
        }
    }
    match (bandwidth, intent) {
        (Some(b), Some(i)) => Ok((b, i)),
        _ => Err("Quiz answers did not resolve both bandwidth and intent".to_string()),
    }
}

/// Return the active session's current reading mode (read + get-or-create).
#[utoipa::path(
    get,
    path = "/api/v2/reading-mode",
    tag = "reading-mode",
    operation_id = "get_reading_mode",
    responses(
        (status = 200, description = "Current reading-mode state", body = ReadingModeResponse),
        (status = 401, description = "Not authenticated", body = crate::ErrorBody<'static>),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
pub async fn get_reading_mode(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
) -> Result<Json<ReadingModeResponse>, ApiError> {
    // Sessionless (#4350): resolve the live session read-only under the
    // per-reader advisory lock initialize used to take, and create nothing.
    // No live row returns the same null fields + suggested=false that a
    // freshly created row would have carried.
    let mut conn = db::checkout(&state).await?;
    let tx = conn.transaction().await.map_err(db::query_error)?;
    tx.query_one(
        "SELECT pg_advisory_xact_lock($1::bigint)",
        &[&(user.id() as i64)],
    )
    .await
    .map_err(db::query_error)?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs_f64())
        .unwrap_or(0.0);
    let session_id =
        reading_session::current_session_id(&tx, user, now, SessionPolicy::default()).await?;
    let response = match session_id {
        Some(id) => {
            let row = tx
                .query_one(
                    "SELECT reading_bandwidth, reading_intent, reading_mode_source,
                            reading_mode_suggested
                     FROM sessions WHERE id=$1 AND user_id=$2",
                    &[&id, &user.id()],
                )
                .await
                .map_err(db::query_error)?;
            ReadingModeResponse {
                bandwidth: row.get(0),
                intent: row.get(1),
                source: row.get(2),
                suggested: row.get(3),
            }
        }
        None => ReadingModeResponse {
            bandwidth: None,
            intent: None,
            source: None,
            suggested: false,
        },
    };
    tx.commit().await.map_err(db::query_error)?;
    Ok(Json(response))
}

/// Set the active session reading mode (quiz answers or manual pair).
#[utoipa::path(
    put,
    path = "/api/v2/reading-mode",
    tag = "reading-mode",
    operation_id = "set_reading_mode",
    request_body = ReadingModeSetRequest,
    responses(
        (status = 200, description = "Newly stored reading-mode state", body = ReadingModeResponse),
        (status = 400, description = "Request body is not valid JSON (plain-text Axum rejection)"),
        (status = 401, description = "Not authenticated", body = crate::ErrorBody<'static>),
        (status = 415, description = "Request is missing an application/json content type (plain-text Axum rejection)"),
        (status = 422, description = "Invalid source, quiz resolution, or mode values; a body without `source` is a plain-text Axum rejection", body = crate::ErrorBody<'static>),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
pub async fn set_reading_mode(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Json(payload): Json<ReadingModeSetRequest>,
) -> Result<Json<ReadingModeResponse>, ApiError> {
    if payload.source != "quiz" && payload.source != "manual" {
        let source = &payload.source;
        return Err(unprocessable(format!(
            "Invalid reading-mode source: '{source}'"
        )));
    }

    // Mirror Python `if answers: ... elif bandwidth and intent: ... else: raise`.
    // Empty map is falsy in Python, so an explicit len check preserves that.
    let (bandwidth, intent) = match payload.answers.as_ref() {
        Some(map) if !map.is_empty() => resolve_quiz_answers(map).map_err(unprocessable)?,
        _ => match (
            payload.bandwidth.as_deref().filter(|s| !s.is_empty()),
            payload.intent.as_deref().filter(|s| !s.is_empty()),
        ) {
            (Some(b), Some(i)) => (b.to_string(), i.to_string()),
            _ => {
                return Err(unprocessable(
                    "Provide either quiz answers or both bandwidth and intent".to_string(),
                ))
            }
        },
    };

    if !is_valid_reading_mode(&bandwidth, &intent) {
        return Err(unprocessable(format!(
            "Invalid reading-mode values: '{bandwidth}'/'{intent}'"
        )));
    }

    let initialized =
        reading_session::initialize(&state, user, None, SessionPolicy::default()).await?;

    let conn = db::checkout(&state).await?;
    let row = conn
        .query_one(
            "UPDATE sessions
             SET reading_bandwidth=$1, reading_intent=$2, reading_mode_source=$3, reading_mode_suggested=false
             WHERE id=$4 AND user_id=$5
             RETURNING reading_bandwidth, reading_intent, reading_mode_source, reading_mode_suggested",
            &[&bandwidth, &intent, &payload.source, &initialized.session.id, &user.id()],
        )
        .await
        .map_err(db::query_error)?;

    Ok(Json(ReadingModeResponse {
        bandwidth: row.get(0),
        intent: row.get(1),
        source: row.get(2),
        suggested: row.get(3),
    }))
}

/// Dismiss the suggestion without changing the current mode.
#[utoipa::path(
    post,
    path = "/api/v2/reading-mode/suggestion-dismissals",
    tag = "reading-mode",
    operation_id = "dismiss_reading_mode_suggestion",
    responses(
        (status = 200, description = "Unchanged reading-mode state with suggestion cleared", body = ReadingModeResponse),
        (status = 401, description = "Not authenticated", body = crate::ErrorBody<'static>),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
pub async fn dismiss_reading_mode_suggestion(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
) -> Result<Json<ReadingModeResponse>, ApiError> {
    // Sessionless when no live row exists (#4350): dismissal only clears a
    // flag that is already false on the fresh-row defaults, so no row is
    // created. Global lock order first (queue advisory, then the per-reader
    // session lock), then the optional bridged update.
    let mut conn = db::checkout(&state).await?;
    let tx = conn.transaction().await.map_err(db::query_error)?;
    queue::lock_queue(&tx, user.id()).await?;
    tx.query_one(
        "SELECT pg_advisory_xact_lock($1::bigint)",
        &[&(user.id() as i64)],
    )
    .await
    .map_err(db::query_error)?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs_f64())
        .unwrap_or(0.0);
    let session_id =
        reading_session::current_session_id(&tx, user, now, SessionPolicy::default()).await?;
    let response = match session_id {
        Some(id) => {
            let row = tx
                .query_one(
                    "UPDATE sessions
                     SET reading_mode_suggested=false
                     WHERE id=$1 AND user_id=$2
                     RETURNING reading_bandwidth, reading_intent, reading_mode_source, reading_mode_suggested",
                    &[&id, &user.id()],
                )
                .await
                .map_err(db::query_error)?;
            ReadingModeResponse {
                bandwidth: row.get(0),
                intent: row.get(1),
                source: row.get(2),
                suggested: row.get(3),
            }
        }
        None => ReadingModeResponse {
            bandwidth: None,
            intent: None,
            source: None,
            suggested: false,
        },
    };
    tx.commit().await.map_err(db::query_error)?;
    Ok(Json(response))
}

/// Mark the active session as a candidate for the reading-mode quiz.
#[utoipa::path(
    post,
    path = "/api/v2/reading-mode/suggestions",
    tag = "reading-mode",
    operation_id = "suggest_reading_mode",
    responses(
        (status = 200, description = "Reading-mode state with suggestion enabled", body = ReadingModeResponse),
        (status = 401, description = "Not authenticated", body = crate::ErrorBody<'static>),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
pub async fn suggest_reading_mode(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
) -> Result<Json<ReadingModeResponse>, ApiError> {
    let initialized =
        reading_session::initialize(&state, user, None, SessionPolicy::default()).await?;

    let conn = db::checkout(&state).await?;
    let row = conn
        .query_one(
            "UPDATE sessions
             SET reading_mode_suggested=true
             WHERE id=$1 AND user_id=$2
             RETURNING reading_bandwidth, reading_intent, reading_mode_source, reading_mode_suggested",
            &[&initialized.session.id, &user.id()],
        )
        .await
        .map_err(db::query_error)?;

    Ok(Json(ReadingModeResponse {
        bandwidth: row.get(0),
        intent: row.get(1),
        source: row.get(2),
        suggested: row.get(3),
    }))
}

/// The runtime mount and canonical contract share one registration (#6764).
pub(crate) fn contract_routes() -> OpenApiRouter<Arc<AppState>> {
    // utoipa-axum registers one path per `routes!` call.
    OpenApiRouter::new()
        .routes(utoipa_axum::routes!(get_reading_mode, set_reading_mode))
        .routes(utoipa_axum::routes!(dismiss_reading_mode_suggestion))
        .routes(utoipa_axum::routes!(suggest_reading_mode))
}

#[cfg(test)]
mod contract_tests;

#[cfg(test)]
mod tests;
