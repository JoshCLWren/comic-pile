//! Native cutover of browser-called users/me preferences (v2).
//!
//! Night Shift is the sole visual identity; preferences never read or persist
//! the retired theme column (#5980). The same-path Taste Bank signal surface
//! (v1 reads/verdicts and the v2 verdict patch) was removed with the dead Roll
//! taste discovery feature (#6284); nothing populates `taste_signals`, so no
//! read, dismiss or verdict path remains.

#![forbid(unsafe_code)]

use crate::{auth::AuthenticatedUser, ApiError, AppState};
use axum::Json;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use utoipa_axum::router::OpenApiRouter;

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

/// Read the authenticated user's preferences.
///
/// Night Shift is fixed. This returns only the authenticated user id and does
/// not consult the retired `user_preferences.theme` column.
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
    user: AuthenticatedUser,
) -> Result<Json<UserPreferencesResponse>, ApiError> {
    Ok(Json(UserPreferencesResponse { user_id: user.id() }))
}

/// Update the authenticated user's preferences.
///
/// The request has no writable appearance fields. Legacy unknown fields are
/// ignored by Serde, and no preference row is read, seeded, or updated.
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
    user: AuthenticatedUser,
    Json(_request): Json<UserPreferencesPatchRequest>,
) -> Result<Json<UserPreferencesResponse>, ApiError> {
    Ok(Json(UserPreferencesResponse { user_id: user.id() }))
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
    use std::sync::atomic::Ordering;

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
        assert_eq!(
            document["components"]["schemas"]["UserPreferencesResponse"]["required"],
            serde_json::json!(["user_id"])
        );
    }

    async fn db_fixture() -> (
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
    async fn preferences_never_read_seed_or_update_the_retired_theme_column() {
        let (_state, client, _db) = db_fixture().await;
        client
            .execute(
                "INSERT INTO user_preferences (user_id, theme, created_at, updated_at) \
                 VALUES (1, 'ink-gold', NOW(), NOW())",
                &[],
            )
            .await
            .expect("seed legacy preference");
        let statements_before = PREFERENCES_STATEMENTS_ISSUED.load(Ordering::Relaxed);

        let Json(read) = get_user_preferences(AuthenticatedUser::for_test(1))
            .await
            .expect("preferences read must succeed");
        let Json(patched) = patch_user_preferences(
            AuthenticatedUser::for_test(1),
            Json(UserPreferencesPatchRequest {}),
        )
        .await
        .expect("empty patch must succeed");

        assert_eq!(read.user_id, 1);
        assert_eq!(patched.user_id, 1);
        assert_eq!(
            serde_json::to_value(read).expect("serializable response"),
            serde_json::json!({ "user_id": 1 })
        );
        let row = client
            .query_one("SELECT theme FROM user_preferences WHERE user_id=1", &[])
            .await
            .expect("legacy preference remains untouched");
        assert_eq!(row.get::<_, String>(0), "ink-gold");
        let rows = client
            .query_one("SELECT COUNT(*) FROM user_preferences WHERE user_id=2", &[])
            .await
            .expect("missing preference count");
        assert_eq!(rows.get::<_, i64>(0), 0);
        assert_eq!(
            PREFERENCES_STATEMENTS_ISSUED.load(Ordering::Relaxed),
            statements_before
        );
    }
}
