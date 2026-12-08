//! Authenticated series-mapping preview handlers (v1 alias + canonical v2).

use super::{
    count, issue_preview_token, parse_request, typed_provider_series, typed_row, PreviewError,
    SeriesMappingPreviewCounts, SeriesMappingPreviewProviderSeries, SeriesMappingPreviewRequest,
    SeriesMappingPreviewResponse, SeriesMappingPreviewRow, SeriesMappingPreviewScope,
    PREVIEW_TOKEN_TTL_SECONDS,
};
use crate::{auth::AuthenticatedUser, catalog_commit, db, AppState};
use axum::{body::Bytes, extract::State, Json};
use serde_json::Value;
use std::sync::Arc;

#[utoipa::path(
    post,
    path = "/api/v1/catalog/series-mappings/preview",
    operation_id = "preview_series_mapping_api_v1_catalog_series_mappings_preview_post",
    request_body = SeriesMappingPreviewRequest,
    responses(
        (status = 200, description = "Read-only series mapping preview", body = SeriesMappingPreviewResponse),
        (status = 401, description = "Unauthorized"),
        (status = 422, description = "Validation failed"),
    ),
    security(("HTTPBearer" = []))
)]
pub fn documentation() {}

/// Mounted handler for `POST /api/v1/catalog/series-mappings/preview`.
pub async fn preview_series_mapping_handler(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    body: Bytes,
) -> Result<Json<SeriesMappingPreviewResponse>, PreviewError> {
    let request = parse_request(&body)?;
    let connection = db::checkout(&state).await?;
    let plan = catalog_commit::build_plan_for_commit(
        &state.comicvine_limits,
        &state.outbound,
        &connection,
        user.id(),
        request.origin_issue_id,
        &request.provider,
        &request.provider_series_external_id,
        &request.scope_mode,
    )
    .await?;

    let scope_available = plan
        .get("scope")
        .and_then(|scope| scope.get("status"))
        .and_then(Value::as_str)
        == Some("available");
    let issued_at = catalog_commit::now_f64();
    let expires_at = if scope_available {
        Some(issued_at + PREVIEW_TOKEN_TTL_SECONDS)
    } else {
        None
    };
    let preview_token = if scope_available {
        Some(issue_preview_token(
            &state.preview_token_secret,
            user.id(),
            &request,
            &plan,
            issued_at,
            expires_at.unwrap_or(issued_at),
        )?)
    } else {
        None
    };
    let scope = plan.get("scope").cloned().unwrap_or(Value::Null);
    let response = SeriesMappingPreviewResponse {
        preview_token,
        scope: SeriesMappingPreviewScope {
            status: scope
                .get("status")
                .and_then(Value::as_str)
                .unwrap_or("unavailable")
                .to_string(),
            scope_key: scope
                .get("scope_key")
                .and_then(Value::as_str)
                .map(str::to_string),
            origin_issue_id: scope
                .get("origin_issue_id")
                .and_then(Value::as_i64)
                .and_then(|value| i32::try_from(value).ok())
                .unwrap_or(request.origin_issue_id),
            series_label: scope
                .get("series_label")
                .and_then(Value::as_str)
                .map(str::to_string),
            basis: scope
                .get("basis")
                .and_then(Value::as_str)
                .map(str::to_string),
        },
        provider_series: typed_provider_series(plan.get("provider_series")),
        counts: SeriesMappingPreviewCounts {
            already_confirmed: count(&plan, "already_confirmed"),
            safe_exact_match: count(&plan, "safe_exact_match"),
            needs_review_ambiguous: count(&plan, "needs_review_ambiguous"),
            needs_review_conflict: count(&plan, "needs_review_conflict"),
            unresolved: count(&plan, "unresolved"),
            excluded_special: count(&plan, "excluded_special"),
        },
        rows: plan
            .get("rows")
            .and_then(Value::as_array)
            .map(|rows| {
                rows.iter()
                    .map(|row| typed_row(row, request.origin_issue_id))
                    .collect()
            })
            .unwrap_or_default(),
        issued_at,
        expires_at,
    };
    Ok(Json(response))
}

/// Canonical v2 entry point: an AIP-136 stateless collection custom method.
///
/// It shares the read-only implementation with the retained v1 alias, so the
/// signed preview token, wire response, authorization, validation and state
/// digest stay identical. Preview never writes mappings, receipts, reading
/// history or provider cache entries; the durable commit remains
/// `POST /api/v2/series-mapping-commits`.
pub async fn preview_series_mappings_v2(
    state: State<Arc<AppState>>,
    user: AuthenticatedUser,
    body: Bytes,
) -> Result<Json<SeriesMappingPreviewResponse>, PreviewError> {
    preview_series_mapping_handler(state, user, body).await
}

#[utoipa::path(
    post,
    path = "/api/v2/seriesMappings:preview",
    operation_id = "preview_series_mappings",
    tag = "catalog",
    description = "Stateless AIP-136 collection custom method: build a read-only series-mapping preview and a signed idempotency token for the durable commit. No mappings, receipts, history or provider state are written.",
    request_body = SeriesMappingPreviewRequest,
    responses(
        (status = 200, description = "Read-only series mapping preview", body = SeriesMappingPreviewResponse),
        (status = 401, description = "Unauthorized"),
        (status = 422, description = "Validation failed"),
    ),
    security(("HTTPBearer" = []))
)]
pub fn preview_series_mappings_v2_documentation() {}
