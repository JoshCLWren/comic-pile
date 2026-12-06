//! Canonical v2 Taste Bank signal updates (#5717).
//!
//! `PATCH /api/v2/users/me/tasteSignals/{signal_id}` replaces the legacy
//! two-segment `PUT .../{signal_type}/{external_key}/verdict` identity with the
//! stable signal id and an AIP-135 `update_mask`. The v1 same-path contract
//! stays in [`super::PreferencesApi`].

use super::*;

/// Partial update of one owned Taste Bank signal.
#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
pub struct TasteSignalPatchRequest {
    pub user_verdict: Option<String>,
    pub update_mask: Option<Vec<String>>,
}

/// Return the verdict named by the request, enforcing the AIP-135 update mask.
///
/// A supplied mask must contain `user_verdict` and no other field; omitting the
/// mask is allowed only when `user_verdict` is present. Validation precedes any
/// database work.
fn verdict_to_apply(request: &TasteSignalPatchRequest) -> Result<&str, ApiError> {
    let verdict = request
        .user_verdict
        .as_deref()
        .ok_or_else(|| unprocessable("user_verdict is required"))?;
    if let Some(mask) = request.update_mask.as_deref() {
        if !mask.iter().any(|field| field == "user_verdict") {
            return Err(unprocessable("update_mask must include user_verdict"));
        }
        if let Some(unknown) = mask.iter().find(|field| *field != "user_verdict") {
            return Err(unprocessable(&format!(
                "unsupported update_mask field {unknown}"
            )));
        }
    }
    Ok(verdict)
}

/// `PATCH /api/v2/users/me/tasteSignals/{signal_id}` — set user verdict (v2).
pub async fn patch_taste_signal_v2(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Path(signal_id): Path<i32>,
    Json(request): Json<TasteSignalPatchRequest>,
) -> Result<Json<TasteSignalResponse>, ApiError> {
    let verdict = verdict_to_apply(&request)?;
    validate_verdict(verdict)?;

    let connection = db::checkout(&state).await?;
    let sql = format!(
        "UPDATE taste_signals SET \
             user_verdict = $1::varchar, \
             verdict_at = CASE WHEN user_verdict IS DISTINCT FROM $1::varchar THEN NOW() ELSE verdict_at END, \
             updated_at = CASE WHEN user_verdict IS DISTINCT FROM $1::varchar THEN NOW() ELSE updated_at END \
         WHERE id = $2 AND user_id = $3 \
         RETURNING {}",
        taste_signal_columns()
    );
    let row = connection
        .query_opt(&sql, &[&verdict, &signal_id, &user.id()])
        .await
        .map_err(db::query_error)?;
    let row = row.ok_or_else(|| ApiError::NotFound("Taste signal not found".to_string()))?;
    TASTE_STATEMENTS_ISSUED.fetch_add(1, Ordering::Relaxed);
    Ok(Json(taste_signal_from_row(&row)))
}

/// Documentation-only operation for patching a Taste Bank signal by id (v2).
#[utoipa::path(
    patch,
    path = "/api/v2/users/me/tasteSignals/{signal_id}",
    tag = "taste-signals",
    operation_id = "patch_taste_signal_v2",
    params(("signal_id" = i32, Path, description = "Owned taste signal identifier")),
    request_body = TasteSignalPatchRequest,
    responses(
        (status = 200, description = "The canonical updated signal after the verdict is persisted", body = TasteSignalResponse),
        (status = 401, description = "Not authenticated"),
        (status = 404, description = "Taste signal not found"),
        (status = 422, description = "Invalid update_mask or verdict"),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
pub fn patch_taste_signal_v2_documentation() {}

/// Canonical v2 contract for the Taste Bank signal update.
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(patch_taste_signal_v2_documentation),
    components(schemas(TasteSignalPatchRequest, TasteSignalResponse)),
    modifiers(&TasteSignalsV2SecurityAddon)
)]
pub struct TasteSignalsV2Api;

struct TasteSignalsV2SecurityAddon;

impl utoipa::Modify for TasteSignalsV2SecurityAddon {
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
    use axum::http::StatusCode;

    fn update(verdict: Option<&str>, mask: Option<Vec<&str>>) -> TasteSignalPatchRequest {
        TasteSignalPatchRequest {
            user_verdict: verdict.map(str::to_string),
            update_mask: mask.map(|fields| fields.into_iter().map(str::to_string).collect()),
        }
    }

    #[test]
    fn update_mask_rules_fail_closed_before_any_write() {
        for request in [
            update(None, None),
            update(None, Some(vec!["user_verdict"])),
            update(Some("confirmed"), Some(vec!["other_field"])),
            update(Some("confirmed"), Some(vec!["user_verdict", "other_field"])),
        ] {
            assert!(verdict_to_apply(&request).is_err(), "{request:?}");
        }
        assert_eq!(
            verdict_to_apply(&update(Some("confirmed"), None)).expect("mask omitted"),
            "confirmed"
        );
        assert_eq!(
            verdict_to_apply(&update(Some("rejected"), Some(vec!["user_verdict"]),))
                .expect("documented mask"),
            "rejected"
        );
        for verdict in ["confirmed", "sometimes", "rejected"] {
            assert!(validate_verdict(verdict).is_ok());
        }
        assert!(validate_verdict("love-it").is_err());
    }

    #[tokio::test]
    async fn v2_patch_requires_auth_through_service_router() {
        use crate::{config::Config, router, AppState};
        use axum::{
            body::Body,
            http::{Request, StatusCode},
        };
        use tower::ServiceExt;

        let config = Config::from_lookup(|name| match name {
            "RUST_ROLL_DATABASE_URL" => Some("postgresql://localhost/unused".into()),
            "RUST_ROLL_JWT_SECRET" => Some("synthetic-secret".into()),
            _ => None,
        })
        .unwrap();
        let app = router(Arc::new(AppState::new(config).unwrap()));
        let response = app
            .oneshot(
                Request::builder()
                    .method("PATCH")
                    .uri("/api/v2/users/me/tasteSignals/7")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        r#"{"user_verdict":"confirmed","update_mask":["user_verdict"]}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn v2_patch_is_owner_scoped_and_idempotent() {
        let state = crate::test_support::test_state(2)
            .await
            .expect("RUST_ROLL_TEST_DATABASE_URL is required");
        let guard = crate::test_support::reset_for_test(&state).await;
        let connection = db::checkout(&state).await.expect("fixture connection");
        connection
            .batch_execute(
                "INSERT INTO users (id, username) VALUES (7201, 'taste-v2-patch'), (7202, 'taste-v2-foreign');
                 INSERT INTO taste_signals (id, user_id, signal_type, external_key, display_name, affinity_estimate, evidence_count, distinct_thread_count, confidence, user_verdict, verdict_at, created_at, updated_at)
                 VALUES (8201, 7201, 'creator', 'creator:writer:jim-lee', 'Jim Lee', 0.9, 5, 3, 0.82, NULL, NULL, NOW(), NOW()),
                        (8202, 7202, 'creator', 'creator:writer:jim-lee', 'Jim Lee', 0.9, 5, 3, 0.82, NULL, NULL, NOW(), NOW());",
            )
            .await
            .expect("seed taste v2 patch fixture");
        drop(connection);

        let Json(first) = patch_taste_signal_v2(
            State(state.clone()),
            AuthenticatedUser::for_test(7201),
            Path(8201),
            Json(update(Some("sometimes"), Some(vec!["user_verdict"]))),
        )
        .await
        .expect("owned verdict update");
        assert_eq!(first.id, 8201);
        assert_eq!(first.user_verdict.as_deref(), Some("sometimes"));

        let Json(second) = patch_taste_signal_v2(
            State(state.clone()),
            AuthenticatedUser::for_test(7201),
            Path(8201),
            Json(update(Some("sometimes"), Some(vec!["user_verdict"]))),
        )
        .await
        .expect("duplicate verdict update");
        assert_eq!(
            second.verdict_at, first.verdict_at,
            "duplicate PATCH is idempotent"
        );

        let foreign = patch_taste_signal_v2(
            State(state.clone()),
            AuthenticatedUser::for_test(7201),
            Path(8202),
            Json(update(Some("confirmed"), None)),
        )
        .await
        .expect_err("foreign signal must 404");
        assert_eq!(foreign.status(), StatusCode::NOT_FOUND);

        let connection = db::checkout(&state).await.expect("verify connection");
        let foreign = connection
            .query_one(
                "SELECT user_verdict, verdict_at IS NOT NULL FROM taste_signals WHERE id = 8202",
                &[],
            )
            .await
            .expect("verify foreign row");
        drop(connection);
        assert_eq!(foreign.get::<_, Option<String>>(0), None);
        assert!(!foreign.get::<_, bool>(1));
        drop(guard);
    }
}
