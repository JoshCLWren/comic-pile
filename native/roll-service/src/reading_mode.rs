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
mod tests {
    use super::*;
    use axum::http::StatusCode;

    fn test_map(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn every_combination_maps_to_valid_mode() {
        // 3 brainpower x 4 pick = 12 combinations, mirroring Python all_answer_combinations.
        let brainpower = [
            ("easy", "light"),
            ("normal", "balanced"),
            ("substantial", "deep"),
        ];
        let picks = [
            ("momentum", "momentum"),
            ("familiar", "familiar"),
            ("explore", "explore"),
            ("random", "random"),
        ];
        let mut count = 0;
        for (brainpower_id, expected_bandwidth) in brainpower {
            for (pick_id, expected_intent) in picks {
                let (bandwidth, intent) = resolve_quiz_answers(&test_map(&[
                    ("brainpower", brainpower_id),
                    ("pick", pick_id),
                ]))
                .expect("valid combination");
                assert_eq!(bandwidth, expected_bandwidth);
                assert_eq!(intent, expected_intent);
                assert!(is_valid_reading_mode(&bandwidth, &intent));
                count += 1;
            }
        }
        assert_eq!(count, 12);
    }

    #[test]
    fn combination_axes_are_independent() {
        for (brainpower, expected_bandwidth) in [
            ("easy", "light"),
            ("normal", "balanced"),
            ("substantial", "deep"),
        ] {
            for pick in ["momentum", "familiar", "explore", "random"] {
                let (bandwidth, _) =
                    resolve_quiz_answers(&test_map(&[("brainpower", brainpower), ("pick", pick)]))
                        .expect("resolve");
                assert_eq!(bandwidth, expected_bandwidth);
            }
        }
        for (pick, expected_intent) in [
            ("momentum", "momentum"),
            ("familiar", "familiar"),
            ("explore", "explore"),
            ("random", "random"),
        ] {
            for brainpower in ["easy", "normal", "substantial"] {
                let (_, intent) =
                    resolve_quiz_answers(&test_map(&[("brainpower", brainpower), ("pick", pick)]))
                        .expect("resolve");
                assert_eq!(intent, expected_intent);
            }
        }
    }

    #[test]
    fn unknown_question_is_rejected() {
        let err =
            resolve_quiz_answers(&test_map(&[("not_a_question", "easy"), ("pick", "random")]))
                .expect_err("unknown question must fail");
        assert_eq!(err, "Unknown quiz question: 'not_a_question'");
    }

    #[test]
    fn unknown_answer_is_rejected() {
        let err = resolve_quiz_answers(&test_map(&[("brainpower", "unknown"), ("pick", "random")]))
            .expect_err("unknown answer must fail");
        assert_eq!(err, "Unknown answer 'unknown' for question 'brainpower'");
    }

    #[test]
    fn unknown_pick_answer_is_rejected() {
        let err = resolve_quiz_answers(&test_map(&[("brainpower", "easy"), ("pick", "nope")]))
            .expect_err("unknown pick answer must fail");
        assert_eq!(err, "Unknown answer 'nope' for question 'pick'");
    }

    #[test]
    fn partial_answers_are_rejected() {
        let err = resolve_quiz_answers(&test_map(&[("brainpower", "easy")]))
            .expect_err("partial answers must fail");
        assert_eq!(
            err,
            "Quiz answers did not resolve both bandwidth and intent"
        );
    }

    #[test]
    fn valid_mode_pairs() {
        assert!(is_valid_reading_mode("light", "momentum"));
        assert!(is_valid_reading_mode("balanced", "familiar"));
        assert!(is_valid_reading_mode("deep", "explore"));
        assert!(is_valid_reading_mode("deep", "random"));
        assert!(!is_valid_reading_mode("mystical", "momentum"));
        assert!(!is_valid_reading_mode("light", "unknown"));
        assert!(!is_valid_reading_mode("", ""));
    }

    #[test]
    fn invalid_source_message_matches_python() {
        let source = "forced-onboarding";
        let error = unprocessable(format!("Invalid reading-mode source: '{source}'"));
        assert_eq!(error.status(), StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(
            error.detail(),
            "Invalid reading-mode source: 'forced-onboarding'"
        );
    }

    #[test]
    fn invalid_values_message_matches_python() {
        let error = unprocessable(format!(
            "Invalid reading-mode values: '{}'/'{}'",
            "mystical", "momentum"
        ));
        assert_eq!(
            error.detail(),
            "Invalid reading-mode values: 'mystical'/'momentum'"
        );
    }

    #[test]
    fn response_shape_has_nullable_mode_and_bool_flag() {
        // Wire contract: {bandwidth: null|str, intent, source, suggested: bool}
        let null_body = serde_json::json!({
            "bandwidth": null,
            "intent": null,
            "source": null,
            "suggested": true
        });
        let parsed: ReadingModeResponse =
            serde_json::from_value(null_body).expect("deserialize null mode");
        assert!(
            parsed.bandwidth.is_none()
                && parsed.intent.is_none()
                && parsed.source.is_none()
                && parsed.suggested
        );
        let set_body = serde_json::json!({
            "bandwidth": "deep",
            "intent": "explore",
            "source": "quiz",
            "suggested": false
        });
        let parsed: ReadingModeResponse =
            serde_json::from_value(set_body).expect("deserialize set mode");
        assert_eq!(parsed.bandwidth.as_deref(), Some("deep"));
        assert_eq!(parsed.intent.as_deref(), Some("explore"));
        assert_eq!(parsed.source.as_deref(), Some("quiz"));
        assert!(!parsed.suggested);
    }

    async fn db_state() -> (
        std::sync::Arc<AppState>,
        tokio_postgres::Client,
        tokio::sync::MutexGuard<'static, ()>,
    ) {
        let _admin = crate::test_support::required_test_admin_url();
        let url = crate::test_support::database_url().await;
        let state = crate::test_support::test_state(2)
            .await
            .expect("disposable PostgreSQL required");
        let guard = crate::test_support::reset_for_test(&state).await;
        let (client, connection) = tokio_postgres::connect(&url, tokio_postgres::NoTls)
            .await
            .expect("disposable Postgres");
        tokio::spawn(async move {
            let _ = connection.await;
        });
        client
            .batch_execute("INSERT INTO users (id, username) VALUES (1, 'reader-1')")
            .await
            .expect("seed reader");
        (state, client, guard)
    }

    #[tokio::test]
    async fn set_reading_mode_persists_manual_selection_through_handler() {
        let (state, client, _db) = db_state().await;
        let Json(body) = set_reading_mode(
            State(state.clone()),
            AuthenticatedUser::for_test(1),
            Json(ReadingModeSetRequest {
                bandwidth: Some("deep".into()),
                intent: Some("explore".into()),
                answers: None,
                source: "manual".into(),
            }),
        )
        .await
        .expect("manual set must succeed");
        assert_eq!(body.bandwidth.as_deref(), Some("deep"));
        assert_eq!(body.intent.as_deref(), Some("explore"));
        assert_eq!(body.source.as_deref(), Some("manual"));
        assert!(!body.suggested);
        let row = client
            .query_one(
                "SELECT reading_bandwidth, reading_intent, reading_mode_source \
                 FROM sessions WHERE user_id=1",
                &[],
            )
            .await
            .expect("persisted session");
        assert_eq!(row.get::<_, Option<String>>(0).as_deref(), Some("deep"));
        assert_eq!(row.get::<_, Option<String>>(1).as_deref(), Some("explore"));
        assert_eq!(row.get::<_, Option<String>>(2).as_deref(), Some("manual"));
    }

    #[tokio::test]
    async fn suggest_then_dismiss_toggles_only_the_suggestion_flag() {
        let (state, client, _db) = db_state().await;
        let Json(suggested) =
            suggest_reading_mode(State(state.clone()), AuthenticatedUser::for_test(1))
                .await
                .expect("suggest must succeed");
        assert!(suggested.suggested);
        let Json(dismissed) =
            dismiss_reading_mode_suggestion(State(state.clone()), AuthenticatedUser::for_test(1))
                .await
                .expect("dismiss must succeed");
        assert!(!dismissed.suggested);
        let row = client
            .query_one(
                "SELECT reading_mode_suggested FROM sessions WHERE user_id=1",
                &[],
            )
            .await
            .expect("persisted session");
        assert!(!row.get::<_, bool>(0));
    }

    #[tokio::test]
    async fn get_reading_mode_without_a_session_creates_no_row() {
        let (state, client, _db) = db_state().await;
        let Json(body) = get_reading_mode(State(state.clone()), AuthenticatedUser::for_test(1))
            .await
            .expect("sessionless get must succeed");
        assert!(body.bandwidth.is_none() && body.intent.is_none() && body.source.is_none());
        assert!(!body.suggested);
        let count = client
            .query_one("SELECT count(*)::int FROM sessions", &[])
            .await
            .unwrap();
        assert_eq!(count.get::<_, i32>(0), 0);
    }

    #[tokio::test]
    async fn get_reading_mode_reads_the_live_session_without_creating_another() {
        let (state, client, _db) = db_state().await;
        client
            .batch_execute(
                "INSERT INTO sessions
                     (id, user_id, started_at, start_die, reading_bandwidth,
                      reading_intent, reading_mode_source, reading_mode_suggested)
                 VALUES (1, 1, NOW(), 6, 'deep', 'explore', 'quiz', true)",
            )
            .await
            .expect("seed live session");
        let Json(body) = get_reading_mode(State(state.clone()), AuthenticatedUser::for_test(1))
            .await
            .expect("live get must succeed");
        assert_eq!(body.bandwidth.as_deref(), Some("deep"));
        assert_eq!(body.intent.as_deref(), Some("explore"));
        assert_eq!(body.source.as_deref(), Some("quiz"));
        assert!(body.suggested);
        let count = client
            .query_one("SELECT count(*)::int FROM sessions", &[])
            .await
            .unwrap();
        assert_eq!(count.get::<_, i32>(0), 1);
    }

    #[tokio::test]
    async fn dismiss_without_a_session_creates_no_row() {
        let (state, client, _db) = db_state().await;
        let Json(body) =
            dismiss_reading_mode_suggestion(State(state.clone()), AuthenticatedUser::for_test(1))
                .await
                .expect("sessionless dismiss must succeed");
        assert!(body.bandwidth.is_none() && body.intent.is_none() && body.source.is_none());
        assert!(!body.suggested);
        let count = client
            .query_one("SELECT count(*)::int FROM sessions", &[])
            .await
            .unwrap();
        assert_eq!(count.get::<_, i32>(0), 0);
    }
}
