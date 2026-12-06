//! Canonical v2 taste discovery operations (#5717).
//!
//! matchit (axum 0.8) requires a capture to own its whole path segment, so the
//! mounted route captures the final segment and this module dispatches on the
//! exact `:dismiss` suffix. The published URL stays
//! `POST /api/v2/users/me/tasteDiscoveries/{id}:dismiss`.
//!
//! Both v1 and v2 dismiss share [`dismiss_owned`], so owner scoping and the
//! suppression-only write cannot drift between the two surfaces.

use super::*;
use axum::extract::{rejection::PathRejection, Path};
use tokio_postgres::IsolationLevel;

mod inference;

/// `GET /api/v2/users/me/tasteDiscoveries` — ranked prompt-eligible discoveries.
pub async fn list_taste_discoveries_v2(
    State(state): State<Arc<AppState>>,
    raw_query: RawQuery,
    claims: VerifiedAccessClaims,
) -> Result<Json<TasteDiscoveryListResponse>, ApiError> {
    // #6273: the discovery card had no writer after the inference service was
    // retired, so the live v2 listing refreshes the reader's derived creator
    // signals before ranking them. The legacy v1 listing keeps read-only wire
    // parity and never writes.
    let user = auth::authenticate_claims(&state, &claims).await?;
    let connection = db::checkout(&state).await?;
    inference::recompute(&connection, user.id()).await?;
    drop(connection);
    list_taste_discoveries(State(state), raw_query, claims).await
}

/// `POST /api/v2/users/me/tasteDiscoveries/{id}:dismiss`.
pub async fn dismiss_taste_discovery_v2(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    custom_method: Result<Path<String>, PathRejection>,
) -> Result<Json<TasteDismissResponse>, ApiError> {
    let Path(segment) =
        custom_method.map_err(|_| ApiError::BadRequest("Validation failed".to_string()))?;
    let signal_id = dismiss_target(&segment)?;
    dismiss_owned(state, user, signal_id).await
}

/// Parse `{id}:dismiss`, rejecting unknown custom methods and non-integer ids.
fn dismiss_target(segment: &str) -> Result<i32, ApiError> {
    let raw_id = segment
        .strip_suffix(":dismiss")
        .ok_or_else(|| ApiError::NotFound("Not Found".to_string()))?;
    raw_id
        .parse::<i32>()
        .map_err(|_| ApiError::BadRequest("Validation failed".to_string()))
}

/// Owner-scoped dismissal shared by the v1 and v2 methods.
///
/// Writes only `prompt_suppressed_until` and `updated_at`; a missing or foreign
/// signal is a 404 and never writes. Repeating the request is idempotent.
pub(crate) async fn dismiss_owned(
    state: Arc<AppState>,
    user: AuthenticatedUser,
    signal_id: i32,
) -> Result<Json<TasteDismissResponse>, ApiError> {
    let mut connection = db::checkout(&state).await?;
    let tx = connection
        .build_transaction()
        .isolation_level(IsolationLevel::ReadCommitted)
        .start()
        .await
        .map_err(db::query_error)?;
    let updated = tx
        .query_opt(DISMISS_SQL, &[&signal_id, &user.id()])
        .await
        .map_err(db::query_error)?;
    if updated.is_none() {
        tx.rollback().await.map_err(db::query_error)?;
        return Err(not_found(signal_id));
    }
    tx.commit().await.map_err(db::query_error)?;
    Ok(Json(TasteDismissResponse { dismissed: true }))
}

/// Documentation-only operation for the v2 discovery listing.
#[utoipa::path(
    get,
    path = "/api/v2/users/me/tasteDiscoveries",
    tag = "taste",
    operation_id = "taste_discoveries_list_v2",
    description = "Return ranked prompt-eligible taste discoveries for the authenticated reader (v2).",
    params(TasteDiscoveryQuery),
    responses(
        (status = 200, description = "Ranked discoveries", body = TasteDiscoveryListResponse),
        (status = 401, description = "Not authenticated"),
        (status = 422, description = "limit is outside the allowed range"),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
pub fn list_v2_documentation() {}

/// Documentation-only operation for the v2 dismiss custom method.
#[utoipa::path(
    post,
    path = "/api/v2/users/me/tasteDiscoveries/{id}:dismiss",
    tag = "taste",
    operation_id = "taste_discoveries_dismiss_v2",
    description = "Dismiss one owner-scoped taste discovery without recording a verdict (v2).",
    params(("id" = i32, Path, description = "Owned taste signal identifier")),
    responses(
        (status = 200, description = "Dismissed", body = TasteDismissResponse),
        (status = 401, description = "Not authenticated"),
        (status = 404, description = "Taste discovery not found"),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
pub fn dismiss_v2_documentation() {}

/// Canonical v2 contract for the browser-called taste discovery surface.
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(list_v2_documentation, dismiss_v2_documentation),
    components(schemas(
        TasteDismissResponse,
        TasteDiscovery,
        TasteDiscoveryListResponse
    )),
    modifiers(&TasteV2SecurityAddon)
)]
pub struct TasteDiscoveriesV2Api;

struct TasteV2SecurityAddon;

impl utoipa::Modify for TasteV2SecurityAddon {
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
    use crate::{db, test_support};

    #[test]
    fn dismiss_target_accepts_only_the_documented_suffix() {
        assert_eq!(dismiss_target("41:dismiss").expect("owned id"), 41);
        for segment in [
            "41",
            "41:archive",
            "x:dismiss",
            "41:dismiss/extra",
            ":dismiss",
        ] {
            assert!(
                dismiss_target(segment).is_err(),
                "{segment} must be rejected"
            );
        }
    }

    #[tokio::test]
    async fn v2_dismiss_is_owner_scoped_and_repeatable() {
        let state = test_support::test_state(2)
            .await
            .expect("RUST_ROLL_TEST_DATABASE_URL is required");
        let guard = test_support::reset_for_test(&state).await;
        let connection = db::checkout(&state).await.expect("fixture connection");
        connection
            .batch_execute(
                "INSERT INTO users (id, username) VALUES (7101, 'taste-v2-owner'), (7102, 'taste-v2-other');
                 INSERT INTO taste_signals (id, user_id, signal_type, external_key, display_name, affinity_estimate, evidence_count, distinct_thread_count, confidence, user_verdict, verdict_at, created_at, updated_at)
                 VALUES (8101, 7101, 'creator', 'creator:writer:alan-moore', 'Alan Moore', 0.9, 5, 3, 0.82, NULL, NULL, NOW(), NOW()),
                        (8102, 7102, 'creator', 'creator:writer:alan-moore', 'Alan Moore', 0.9, 5, 3, 0.82, NULL, NULL, NOW(), NOW());",
            )
            .await
            .expect("seed taste v2 fixture");
        drop(connection);

        for _ in 0..2 {
            let Json(response) = dismiss_taste_discovery_v2(
                State(state.clone()),
                AuthenticatedUser::for_test(7101),
                Ok(Path("8101:dismiss".to_string())),
            )
            .await
            .expect("owned dismissal is repeatable");
            assert!(response.dismissed);
        }

        let foreign = dismiss_taste_discovery_v2(
            State(state.clone()),
            AuthenticatedUser::for_test(7101),
            Ok(Path("8102:dismiss".to_string())),
        )
        .await
        .expect_err("foreign signal must 404");
        assert_eq!(foreign.status(), StatusCode::NOT_FOUND);

        let connection = db::checkout(&state).await.expect("verify connection");
        let owned = connection
            .query_one(
                "SELECT prompt_suppressed_until IS NOT NULL, user_verdict, verdict_at IS NOT NULL FROM taste_signals WHERE id = 8101",
                &[],
            )
            .await
            .expect("verify owned row");
        let foreign = connection
            .query_one(
                "SELECT prompt_suppressed_until IS NOT NULL FROM taste_signals WHERE id = 8102",
                &[],
            )
            .await
            .expect("verify foreign row");
        drop(connection);
        assert!(owned.get::<_, bool>(0));
        assert_eq!(owned.get::<_, Option<String>>(1), None);
        assert!(!owned.get::<_, bool>(2));
        assert!(!foreign.get::<_, bool>(0));
        drop(guard);
    }
}
