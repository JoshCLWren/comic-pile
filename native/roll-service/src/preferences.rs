//! Native cutover of browser-called users/me preferences (v2).
//!
//! Night Shift is the sole visual identity; preferences never read or persist
//! the retired theme column (#5980).

#![forbid(unsafe_code)]

use crate::{auth::AuthenticatedUser, db, ApiError, AppState};
use axum::{extract::State, Json};
use deadpool_postgres::GenericClient;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use utoipa_axum::router::OpenApiRouter;

/// Handler-level statement count for the preferences operations.
pub static PREFERENCES_STATEMENTS_ISSUED: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);

pub(crate) fn default_mode() -> String {
    "strict".to_string()
}

/// The reader's explicit preferred default, or `None` when unset.
///
/// An unset preference must not change any reader's effective behavior
/// (#7229 scope): manual lists keep the strict default and adoption keeps
/// seeding the definition's authored mode (#7227 owner decision).
pub(crate) async fn preferred_reading_list_mode(
    conn: &impl deadpool_postgres::GenericClient,
    user_id: i32,
) -> Result<Option<String>, ApiError> {
    let row = conn
        .query_opt(
            "SELECT default_reading_list_mode FROM user_preferences WHERE user_id = $1",
            &[&user_id],
        )
        .await
        .map_err(db::query_error)?;
    Ok(row.and_then(|r| r.get::<_, Option<String>>(0)))
}

/// The effective personal default for lists that do not specify a mode.
pub(crate) async fn default_reading_list_mode(
    conn: &impl deadpool_postgres::GenericClient,
    user_id: i32,
) -> Result<String, ApiError> {
    Ok(preferred_reading_list_mode(conn, user_id)
        .await?
        .unwrap_or_else(default_mode))
}

/// Liked threshold for a reader who never chose one (#7504).
///
/// A Roll rating at or above the threshold steps the die down and moves the
/// series to the front. 4.0 is the boundary Roll used before the preference
/// existed, so an unset reader keeps the same die and queue behavior.
pub(crate) const DEFAULT_LIKED_THRESHOLD: f64 = 4.0;

fn default_liked_threshold() -> f64 {
    DEFAULT_LIKED_THRESHOLD
}

/// The reader's liked threshold, or the default when no preference row exists.
pub(crate) async fn liked_threshold(
    conn: &impl tokio_postgres::GenericClient,
    user_id: i32,
) -> Result<f64, ApiError> {
    let row = conn
        .query_opt(
            "SELECT liked_threshold::float8 FROM user_preferences WHERE user_id = $1",
            &[&user_id],
        )
        .await
        .map_err(db::query_error)?;
    Ok(row.map_or_else(default_liked_threshold, |r| r.get(0)))
}

/// The reader's special faces switch, off when no preference row exists.
///
/// Deep Cut and Finish Him! show on the die only when this is on (#7528). The
/// owner keeps them off by default until they are redesigned.
pub(crate) async fn special_faces_enabled(
    conn: &impl tokio_postgres::GenericClient,
    user_id: i32,
) -> Result<bool, ApiError> {
    let row = conn
        .query_opt(SPECIAL_FACES_SELECT, &[&user_id])
        .await
        .map_err(db::query_error)?;
    Ok(row.is_some_and(|r| r.get(0)))
}

/// The special faces switch alone, for the Roll face plan readers (#7528).
pub(crate) const SPECIAL_FACES_SELECT: &str =
    "SELECT special_faces_enabled FROM user_preferences WHERE user_id = $1";

fn default_selection_animation_preference() -> String {
    "auto".to_string()
}

fn validate_selection_animation_preference(value: &str) -> Result<String, ApiError> {
    match value {
        "auto" | "die" | "wheel" | "longbox" | "deck" | "grid" => Ok(value.to_string()),
        _ => Err(ApiError::BadRequest(
            "selection_animation_preference must be one of auto, die, wheel, longbox, deck, grid"
                .to_string(),
        )),
    }
}

/// Durable owner-scoped history counts that drive selection-animation unlocks
/// and rotation (#8125). Computed from existing history; no unlock schema.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct SelectionAnimationUnlock {
    pub completed_reads: i32,
    pub distinct_series_read: i32,
    pub completed_roll_count: i32,
    pub unlocked: Vec<String>,
}

impl Default for SelectionAnimationUnlock {
    fn default() -> Self {
        Self {
            completed_reads: 0,
            distinct_series_read: 0,
            completed_roll_count: 0,
            unlocked: unlocked_animation_ids(0, 0),
        }
    }
}

fn unlocked_animation_ids(completed_reads: i32, distinct_series_read: i32) -> Vec<String> {
    let mut unlocked = vec!["die".to_string(), "wheel".to_string()];
    if completed_reads >= 10 {
        unlocked.push("longbox".to_string());
    }
    if completed_reads >= 25 && distinct_series_read >= 3 {
        unlocked.push("deck".to_string());
    }
    if completed_reads >= 50 && distinct_series_read >= 7 {
        unlocked.push("grid".to_string());
    }
    unlocked
}

async fn selection_animation_unlock(
    conn: &impl deadpool_postgres::GenericClient,
    user_id: i32,
) -> Result<SelectionAnimationUnlock, ApiError> {
    let row = conn
        .query_one(SELECTION_ANIMATION_UNLOCK_SELECT, &[&user_id])
        .await
        .map_err(db::query_error)?;
    let completed_reads: i32 = row.get(0);
    let distinct_series_read: i32 = row.get(1);
    let completed_roll_count: i32 = row.get(2);
    Ok(SelectionAnimationUnlock {
        unlocked: unlocked_animation_ids(completed_reads, distinct_series_read),
        completed_reads,
        distinct_series_read,
        completed_roll_count,
    })
}

/// Owner-scoped history counts for selection-animation unlock/rotation (#8125).
/// Completed reads count durable read actions (rate with issues_read=1, and
/// issue_read events), excluding undone rows and dice companions. This stays
/// monotonic under unread compensations because compensations are not
/// subtracted here; unlocks are monotonic per spec.
const SELECTION_ANIMATION_UNLOCK_SELECT: &str = r#"
SELECT
    (SELECT COUNT(*)::int FROM events
      WHERE user_id = $1
        AND undone_by_snapshot_id IS NULL
        AND (
            (type = 'rate' AND COALESCE(issues_read, 0) = 1 AND dice_command_key IS NULL)
            OR type = 'issue_read'
        )) AS completed_reads,
    (SELECT COUNT(DISTINCT thread_id)::int FROM events
      WHERE user_id = $1
        AND undone_by_snapshot_id IS NULL
        AND thread_id IS NOT NULL
        AND (
            (type = 'rate' AND COALESCE(issues_read, 0) = 1 AND dice_command_key IS NULL)
            OR type = 'issue_read'
        )) AS distinct_series_read,
    (SELECT COUNT(*)::int FROM events WHERE user_id = $1 AND type = 'roll') AS completed_roll_count
"#;

/// Accept 0.5 to 5.0 in steps of 0.5, the rule the column check enforces.
fn validate_liked_threshold(value: f64) -> Result<f64, ApiError> {
    let doubled = value * 2.0;
    if value.is_finite() && (0.5..=5.0).contains(&value) && doubled == doubled.trunc() {
        Ok(value)
    } else {
        Err(ApiError::Unprocessable(
            "liked_threshold must be from 0.5 to 5.0 in steps of 0.5".to_string(),
        ))
    }
}

fn validate_default_reading_list_mode(mode: &str) -> Result<String, ApiError> {
    match mode {
        "strict" | "loose" | "unordered" => Ok(mode.to_string()),
        _ => Err(ApiError::BadRequest(
            "default_reading_list_mode must be strict, loose, or unordered".to_string(),
        )),
    }
}

/// Current preference values for the authenticated user.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct UserPreferencesResponse {
    pub user_id: i32,
    /// Preferred ordering mode for future adopted/manual Reading Lists.
    #[serde(default = "default_mode")]
    pub default_reading_list_mode: String,
    /// Roll rating at or above this value counts as liked (0.5 to 5.0).
    #[serde(default = "default_liked_threshold")]
    pub liked_threshold: f64,
    /// Whether Deep Cut and Finish Him! can show on the Roll die. Off by
    /// default (#7528).
    #[serde(default)]
    pub special_faces_enabled: bool,
    /// Selection animation preference for Roll (#8125).
    #[serde(default = "default_selection_animation_preference")]
    pub selection_animation_preference: String,
    /// Unlock progress and unlocked selection animations for this user (#8125).
    #[serde(default)]
    pub selection_animation_unlock: SelectionAnimationUnlock,
}

/// Partial update of the authenticated user's preferences.
#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema, Default)]
pub struct UserPreferencesPatchRequest {
    /// Preferred ordering mode for future adopted/manual Reading Lists.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_reading_list_mode: Option<String>,
    /// Roll rating at or above this value counts as liked: 0.5 to 5.0 in
    /// steps of 0.5. Any other value returns 422.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub liked_threshold: Option<f64>,
    /// Turn Deep Cut and Finish Him! on or off for new Roll offers. Only a
    /// JSON boolean is accepted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub special_faces_enabled: Option<bool>,
    /// Selection animation preference: auto, die, wheel, longbox, deck, or grid.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selection_animation_preference: Option<String>,
}

/// Read the authenticated user's preferences.
#[utoipa::path(
    get,
    path = "/api/v2/users/me/preferences",
    tag = "users",
    operation_id = "get_user_preferences",
    responses(
        (status = 200, description = "The authenticated user's preferences", body = UserPreferencesResponse),
        (status = 401, description = "Not authenticated", body = crate::ErrorBody<'static>),
        (status = 503, description = "Database temporarily unavailable while authenticating")
    ),
    security(("HTTPBearer" = []))
)]
pub async fn get_user_preferences(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
) -> Result<Json<UserPreferencesResponse>, ApiError> {
    let conn = db::checkout(&state).await?;
    PREFERENCES_STATEMENTS_ISSUED.fetch_add(2, std::sync::atomic::Ordering::Relaxed);
    let row = conn
        .query_opt(PREFERENCES_SELECT, &[&user.id()])
        .await
        .map_err(db::query_error)?;
    let unlock = selection_animation_unlock(&conn, user.id()).await?;
    Ok(Json(response(user.id(), row.as_ref(), unlock)))
}

/// The preference columns for one reader.
const PREFERENCES_SELECT: &str =
    "SELECT default_reading_list_mode, liked_threshold::float8, special_faces_enabled, \
            selection_animation_preference \
     FROM user_preferences WHERE user_id = $1";

/// Build the response from a preferences row, with defaults for a missing row.
fn response(
    user_id: i32,
    row: Option<&tokio_postgres::Row>,
    unlock: SelectionAnimationUnlock,
) -> UserPreferencesResponse {
    UserPreferencesResponse {
        user_id,
        default_reading_list_mode: row
            .and_then(|r| r.get::<_, Option<String>>(0))
            .unwrap_or_else(default_mode),
        liked_threshold: row.map_or_else(default_liked_threshold, |r| r.get(1)),
        special_faces_enabled: row.is_some_and(|r| r.get(2)),
        selection_animation_preference: row
            .and_then(|r| r.get::<_, Option<String>>(3))
            .unwrap_or_else(default_selection_animation_preference),
        selection_animation_unlock: unlock,
    }
}

/// Update the authenticated user's preferences.
#[utoipa::path(
    patch,
    path = "/api/v2/users/me/preferences",
    tag = "users",
    operation_id = "patch_user_preferences",
    request_body = UserPreferencesPatchRequest,
    responses(
        (status = 200, description = "The authenticated user's preferences", body = UserPreferencesResponse),
        (status = 400, description = "Request body is not valid JSON (plain-text Axum rejection)"),
        (status = 401, description = "Not authenticated", body = crate::ErrorBody<'static>),
        (status = 415, description = "Request is missing an application/json content type (plain-text Axum rejection)"),
        (status = 422, description = "Request body does not decode as a preferences patch (plain-text Axum rejection), or liked_threshold is not 0.5 to 5.0 in steps of 0.5"),
        (status = 503, description = "Database temporarily unavailable while authenticating")
    ),
    security(("HTTPBearer" = []))
)]
pub async fn patch_user_preferences(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Json(request): Json<UserPreferencesPatchRequest>,
) -> Result<Json<UserPreferencesResponse>, ApiError> {
    let mode = request
        .default_reading_list_mode
        .as_deref()
        .map(validate_default_reading_list_mode)
        .transpose()?;
    let threshold = request
        .liked_threshold
        .map(validate_liked_threshold)
        .transpose()?;
    let special_faces = request.special_faces_enabled;
    let selection_animation_preference = request
        .selection_animation_preference
        .as_deref()
        .map(validate_selection_animation_preference)
        .transpose()?;
    let conn = db::checkout(&state).await?;
    if let Some(pref) = selection_animation_preference.as_deref() {
        if pref != "auto" {
            let unlock = selection_animation_unlock(&conn, user.id()).await?;
            if !unlock.unlocked.iter().any(|id| id == pref) {
                return Err(ApiError::Unprocessable(
                    "selection_animation_preference is locked for this user".to_string(),
                ));
            }
        }
    }
    if mode.is_none()
        && threshold.is_none()
        && special_faces.is_none()
        && selection_animation_preference.is_none()
    {
        // An empty patch reads only, so it never creates a preference row.
        PREFERENCES_STATEMENTS_ISSUED.fetch_add(2, std::sync::atomic::Ordering::Relaxed);
        let row = conn
            .query_opt(PREFERENCES_SELECT, &[&user.id()])
            .await
            .map_err(db::query_error)?;
        let unlock = selection_animation_unlock(&conn, user.id()).await?;
        return Ok(Json(response(user.id(), row.as_ref(), unlock)));
    }
    // One upsert writes only the fields the patch names and keeps the rest.
    PREFERENCES_STATEMENTS_ISSUED.fetch_add(2, std::sync::atomic::Ordering::Relaxed);
    let row = conn
        .query_one(
            "INSERT INTO user_preferences
                 (user_id, default_reading_list_mode, liked_threshold,
                  special_faces_enabled, selection_animation_preference, created_at, updated_at)
             VALUES ($1, $2, ($4::float8)::numeric(2,1), COALESCE($5, false), $6, NOW(), NOW())
             ON CONFLICT (user_id) DO UPDATE
             SET default_reading_list_mode =
                     COALESCE($2, user_preferences.default_reading_list_mode),
                 liked_threshold =
                     COALESCE(($3::float8)::numeric(2,1), user_preferences.liked_threshold),
                 special_faces_enabled =
                     COALESCE($5, user_preferences.special_faces_enabled),
                 selection_animation_preference =
                     COALESCE($6, user_preferences.selection_animation_preference),
                 updated_at = NOW()
             RETURNING default_reading_list_mode, liked_threshold::float8, special_faces_enabled, selection_animation_preference",
            &[
                &user.id(),
                &mode,
                &threshold,
                &threshold.unwrap_or(DEFAULT_LIKED_THRESHOLD),
                &special_faces,
                &selection_animation_preference,
            ],
        )
        .await
        .map_err(db::query_error)?;
    let unlock = selection_animation_unlock(&conn, user.id()).await?;
    Ok(Json(response(user.id(), Some(&row), unlock)))
}

/// The runtime mount and canonical contract share one registration (#6753).
pub(crate) fn contract_routes() -> OpenApiRouter<Arc<AppState>> {
    OpenApiRouter::new().routes(utoipa_axum::routes!(
        get_user_preferences,
        patch_user_preferences
    ))
}

#[cfg(test)]
mod contract_tests;

#[cfg(test)]
mod liked_threshold_tests;
#[cfg(test)]
mod special_faces_tests;
#[cfg(test)]
mod selection_animation_tests;
