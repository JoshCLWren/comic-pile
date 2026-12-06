//! Native cutover of browser-called users/me preferences (v2).
//!
//! Night Shift is the sole visual identity; preferences never read or persist
//! the retired theme column (#5980). The request is intentionally empty so
//! legacy unknown fields cannot restore a retired appearance preference.

#![forbid(unsafe_code)]

use crate::{auth::AuthenticatedUser, ApiError};
use axum::Json;
use serde::{Deserialize, Serialize};

/// Handler-level statement count for the preferences operations.
///
/// Preferences handlers issue no SQL statements.
pub static PREFERENCES_STATEMENTS_ISSUED: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);

/// Current preference values for the authenticated user.
///
/// Night Shift is fixed, so no appearance field is exposed. The user id keeps
/// the existing endpoint shape available for unrelated preference fields.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct UserPreferencesResponse {
    pub user_id: i32,
}

/// Partial update of the authenticated user's preferences.
///
/// The request is intentionally empty. Serde ignores legacy unknown fields, so
/// an older client that still sends `theme` cannot restore or persist a retired
/// appearance preference.
#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct UserPreferencesPatchRequest {}

/// `GET /api/v2/users/me/preferences`
///
/// Night Shift is fixed. This returns only the authenticated user id and does
/// not consult the retired `user_preferences.theme` column.
pub async fn get_user_preferences(
    user: AuthenticatedUser,
) -> Result<Json<UserPreferencesResponse>, ApiError> {
    Ok(Json(UserPreferencesResponse { user_id: user.id() }))
}

/// `PATCH /api/v2/users/me/preferences`
///
/// The request has no writable appearance fields. Legacy unknown fields are
/// ignored by Serde, and no preference row is read, seeded, or updated.
pub async fn patch_user_preferences(
    user: AuthenticatedUser,
    Json(_request): Json<UserPreferencesPatchRequest>,
) -> Result<Json<UserPreferencesResponse>, ApiError> {
    Ok(Json(UserPreferencesResponse { user_id: user.id() }))
}

/// Documentation-only operation for reading user preferences.
#[utoipa::path(
    get,
    path = "/api/v2/users/me/preferences",
    tag = "users",
    responses(
        (status = 200, description = "The authenticated user's preferences", body = UserPreferencesResponse),
        (status = 401, description = "Not authenticated"),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
pub(crate) fn get_user_preferences_documentation() {}

/// Documentation-only operation for updating user preferences.
#[utoipa::path(
    patch,
    path = "/api/v2/users/me/preferences",
    tag = "users",
    request_body = UserPreferencesPatchRequest,
    responses(
        (status = 200, description = "The authenticated user's preferences", body = UserPreferencesResponse),
        (status = 401, description = "Not authenticated"),
        (status = 422, description = "Invalid request"),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
pub(crate) fn patch_user_preferences_documentation() {}

/// OpenAPI document for the native preferences surface.
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(get_user_preferences_documentation, patch_user_preferences_documentation),
    components(schemas(UserPreferencesResponse, UserPreferencesPatchRequest)),
    modifiers(&PreferencesSecurityAddon)
)]
pub struct PreferencesApi;

struct PreferencesSecurityAddon;
impl utoipa::Modify for PreferencesSecurityAddon {
    fn modify(&self, openapi: &mut utoipa::openapi::OpenApi) {
        if let Some(components) = openapi.components.as_mut() {
            components.add_security_scheme(
                "HTTPBearer",
                utoipa::openapi::security::SecurityScheme::Http(
                    utoipa::openapi::security::Http::new(
                        utoipa::openapi::security::HttpAuthScheme::Bearer,
                    ),
                ),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use utoipa::OpenApi;

    #[test]
    fn checked_in_openapi_contract_is_current() {
        let checked_in = include_str!("../../../native/contracts/preferences-v1.openapi.json");
        let generated = PreferencesApi::openapi()
            .to_pretty_json()
            .expect("serializable OpenAPI document");
        assert_eq!(checked_in.trim_end(), generated.trim_end());
    }

    #[test]
    fn legacy_theme_key_is_ignored() {
        let request: UserPreferencesPatchRequest =
            serde_json::from_str(r#"{"theme":"paper-cream"}"#).expect("request deserializes");
        assert_eq!(
            serde_json::to_value(request).expect("serializable"),
            serde_json::json!({})
        );
    }
}
