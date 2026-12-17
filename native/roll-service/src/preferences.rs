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

pub(crate) async fn default_reading_list_mode(
    conn: &impl deadpool_postgres::GenericClient,
    user_id: i32,
) -> Result<String, ApiError> {
    let row = conn
        .query_opt(
            "SELECT default_reading_list_mode FROM user_preferences WHERE user_id = $1",
            &[&user_id],
        )
        .await
        .map_err(db::query_error)?;
    Ok(row
        .and_then(|r| r.get::<_, Option<String>>(0))
        .unwrap_or_else(default_mode))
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
}

/// Partial update of the authenticated user's preferences.
#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema, Default)]
pub struct UserPreferencesPatchRequest {
    /// Preferred ordering mode for future adopted/manual Reading Lists.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_reading_list_mode: Option<String>,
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
    PREFERENCES_STATEMENTS_ISSUED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let row = conn
        .query_opt(
            "SELECT default_reading_list_mode FROM user_preferences WHERE user_id = $1",
            &[&user.id()],
        )
        .await
        .map_err(db::query_error)?;
    let default_reading_list_mode = row
        .and_then(|r| r.get::<_, Option<String>>(0))
        .unwrap_or_else(default_mode);
    Ok(Json(UserPreferencesResponse {
        user_id: user.id(),
        default_reading_list_mode,
    }))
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
        (status = 422, description = "Request body does not decode as a preferences patch (plain-text Axum rejection)"),
        (status = 503, description = "Database temporarily unavailable while authenticating")
    ),
    security(("HTTPBearer" = []))
)]
pub async fn patch_user_preferences(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Json(request): Json<UserPreferencesPatchRequest>,
) -> Result<Json<UserPreferencesResponse>, ApiError> {
    let conn = db::checkout(&state).await?;
    let default_reading_list_mode = if let Some(mode) = request.default_reading_list_mode.as_deref()
    {
        let mode = validate_default_reading_list_mode(mode)?;
        PREFERENCES_STATEMENTS_ISSUED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        conn.execute(
            "INSERT INTO user_preferences (user_id, theme, default_reading_list_mode, created_at, updated_at)
             VALUES ($1, 'classic', $2, NOW(), NOW())
             ON CONFLICT (user_id) DO UPDATE
             SET default_reading_list_mode = EXCLUDED.default_reading_list_mode, updated_at = NOW()",
            &[&user.id(), &mode],
        )
        .await
        .map_err(db::query_error)?;
        mode
    } else {
        PREFERENCES_STATEMENTS_ISSUED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let row = conn
            .query_opt(
                "SELECT default_reading_list_mode FROM user_preferences WHERE user_id = $1",
                &[&user.id()],
            )
            .await
            .map_err(db::query_error)?;
        row.and_then(|r| r.get::<_, Option<String>>(0))
            .unwrap_or_else(default_mode)
    };
    Ok(Json(UserPreferencesResponse {
        user_id: user.id(),
        default_reading_list_mode,
    }))
}

/// The runtime mount and canonical contract share one registration (#6753).
pub(crate) fn contract_routes() -> OpenApiRouter<Arc<AppState>> {
    OpenApiRouter::new().routes(utoipa_axum::routes!(
        get_user_preferences,
        patch_user_preferences
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_theme_fields_are_ignored_without_restoring_a_preference() {
        let request: UserPreferencesPatchRequest = serde_json::from_value(serde_json::json!({
            "theme": "command-center"
        }))
        .expect("legacy unknown fields are ignored");
        let serialized = serde_json::to_value(request).expect("serializable request");
        assert_eq!(serialized, serde_json::json!({}));
    }

    #[test]
    fn handler_registration_is_the_preferences_contract() {
        let document =
            serde_json::to_value(contract_routes().into_openapi()).expect("preferences OpenAPI");
        let path = &document["paths"]["/api/v2/users/me/preferences"];
        let methods: Vec<&str> = path
            .as_object()
            .expect("preferences path item")
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(methods, ["get", "patch"]);
        for (method, statuses) in [
            ("get", &["200", "401", "503"][..]),
            ("patch", &["200", "400", "401", "415", "422", "503"][..]),
        ] {
            let operation = &path[method];
            assert_eq!(
                operation["operationId"],
                format!("{method}_user_preferences")
            );
            assert_eq!(operation["tags"], serde_json::json!(["users"]));
            assert_eq!(
                operation["security"],
                serde_json::json!([{"HTTPBearer": []}])
            );
            let documented: Vec<&str> = operation["responses"]
                .as_object()
                .expect("responses")
                .keys()
                .map(String::as_str)
                .collect();
            assert_eq!(documented, statuses, "{method} statuses");
            assert_eq!(
                operation["responses"]["200"]["content"]["application/json"]["schema"]["$ref"],
                "#/components/schemas/UserPreferencesResponse"
            );
            assert_eq!(
                operation["responses"]["401"]["content"]["application/json"]["schema"]["$ref"],
                "#/components/schemas/ErrorBody"
            );
        }
        assert_eq!(
            path["patch"]["requestBody"]["content"]["application/json"]["schema"]["$ref"],
            "#/components/schemas/UserPreferencesPatchRequest"
        );
    }
}
