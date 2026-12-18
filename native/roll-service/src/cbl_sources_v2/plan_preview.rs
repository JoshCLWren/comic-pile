//! Read-only AIP-136 adoption planning and reading-graph calculations (#6504).
//!
//! Both custom methods delegate to the canonical shared handlers (the v1 routes
//! were retired by #6506). Axum cannot put a parameter and a colon action in one
//! path segment, so the family dispatcher receives `{source_id}` and preserves
//! the external `:{action}` URI contract.

use super::*;
use crate::{
    issue_identity_cbl_reading_graph_preview,
    preview_validation::{parse_path_int, validation_failed},
};
use axum::{
    body::Bytes,
    extract::rejection::PathRejection,
    response::{IntoResponse, Response},
};

/// Read-only adoption plan for one shared CBL source.
#[utoipa::path(
    post,
    path = "/api/v2/cblSources/{source_id}:planAdoption",
    tag = "cbl-sources",
    operation_id = "plan_cbl_source_adoption",
    params(("source_id" = i32, Path, description = "Shared catalog source list id")),
    request_body = issue_identity::CblAdoptionPlanRequest,
    responses(
        (status = 200, description = "Read-only adoption plan", body = issue_identity::CblAdoptionPreviewResponse),
        (status = 401, description = "Not authenticated"),
        (status = 404, description = "Source not found or not active"),
        (status = 422, description = "Invalid source id or request"),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
pub async fn plan_cbl_source_adoption(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    segment: Result<Path<String>, PathRejection>,
    body: Bytes,
) -> Response {
    let raw_id = match action_source_id(segment, "planAdoption") {
        Ok(value) => value,
        Err(response) => return response,
    };
    plan_adoption(state, user, &raw_id, body).await
}

/// Read-only prospective reading graph for one shared CBL source selection.
#[utoipa::path(
    post,
    path = "/api/v2/cblSources/{source_id}:previewReadingGraph",
    tag = "cbl-sources",
    operation_id = "preview_cbl_source_reading_graph",
    params(("source_id" = i32, Path, description = "Shared catalog source list id")),
    request_body = issue_identity_cbl_reading_graph_preview::ReadingGraphPreviewRequest,
    responses(
        (status = 200, description = "Read-only prospective reading graph", body = issue_identity_cbl_reading_graph_preview::ReadingGraphPreview),
        (status = 401, description = "Not authenticated"),
        (status = 404, description = "Source or target Reading List not found"),
        (status = 422, description = "Invalid source id, request, selection or overlap answer"),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
pub async fn preview_cbl_source_reading_graph(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    segment: Result<Path<String>, PathRejection>,
    body: Bytes,
) -> Response {
    let raw_id = match action_source_id(segment, "previewReadingGraph") {
        Ok(value) => value,
        Err(response) => return response,
    };
    issue_identity_cbl_reading_graph_preview::preview_cbl_reading_graph_handler(
        State(state),
        user,
        Ok(Path(raw_id)),
        body,
    )
    .await
    .into_response()
}

/// Extract the raw source id from a `:{action}` custom-method segment.
fn action_source_id(
    segment: Result<Path<String>, PathRejection>,
    action: &str,
) -> Result<String, Response> {
    let Path(segment) = match segment {
        Ok(path) => path,
        Err(_) => return Err(validation_failed().into_response()),
    };
    let Some((raw_id, found)) = segment.split_once(':') else {
        return Err(ApiError::MethodNotAllowed("Method Not Allowed".to_string()).into_response());
    };
    if found != action {
        return Err(ApiError::NotFound("Not Found".to_string()).into_response());
    }
    Ok(raw_id.to_string())
}

/// Dispatch `POST /api/v2/cblSources/{source_id}:{action}` without duplicating
/// either calculation or weakening the shared path/body validation.
pub async fn post_cbl_source_action(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    segment: Result<Path<String>, PathRejection>,
    body: Bytes,
) -> Response {
    let path = match segment {
        Ok(path) => path,
        Err(_) => return validation_failed().into_response(),
    };
    let Some((_, action)) = path.0.split_once(':') else {
        return ApiError::MethodNotAllowed("Method Not Allowed".to_string()).into_response();
    };
    match action {
        "planAdoption" => plan_cbl_source_adoption(State(state), user, Ok(path), body).await,
        "previewReadingGraph" => {
            preview_cbl_source_reading_graph(State(state), user, Ok(path), body).await
        }
        _ => ApiError::NotFound("Not Found".to_string()).into_response(),
    }
}

async fn plan_adoption(
    state: Arc<AppState>,
    user: AuthenticatedUser,
    raw_id: &str,
    body: Bytes,
) -> Response {
    let list_id = match parse_path_int(Ok(Path(raw_id.to_string()))) {
        Ok(value) => value,
        Err(error) => return error.into_response(),
    };
    // The shared catalog key is int4; an out-of-domain id is a missing source.
    let list_id = match i32::try_from(list_id) {
        Ok(value) => value,
        Err(_) => {
            return ApiError::NotFound(format!("CBL source list {list_id} not found or not active"))
                .into_response()
        }
    };
    let request = match serde_json::from_slice::<issue_identity::CblAdoptionPlanRequest>(&body) {
        Ok(value) => value,
        Err(_) => return validation_failed().into_response(),
    };
    issue_identity::cbl_adoption_plan(State(state), user, Path(list_id), Json(request))
        .await
        .into_response()
}

/// Contract routes for the canonical CBL source catalog family (#6760). Every
/// operation is declared on its mounted handler; colon custom methods publish
/// their exact `{source_id}:action` paths while axum mounts the shared
/// `{source_id}` dispatcher because matchit rejects a capture with a suffix.
pub(crate) fn contract_routes() -> utoipa_axum::router::OpenApiRouter<Arc<AppState>> {
    let (plan_schemas, plan_paths, _plan_router) = utoipa_axum::routes!(plan_cbl_source_adoption);
    let (preview_schemas, preview_paths, _preview_router) =
        utoipa_axum::routes!(preview_cbl_source_reading_graph);
    let mut router = utoipa_axum::router::OpenApiRouter::new()
        .routes(utoipa_axum::routes!(
            crate::cbl_sources_v2::list_cbl_sources
        ))
        .routes(utoipa_axum::routes!(crate::cbl_sources_v2::get_cbl_source))
        .route(
            "/api/v2/cblSources/{source_id}",
            axum::routing::post(post_cbl_source_action),
        )
        .routes(utoipa_axum::routes!(
            crate::cbl_sources_v2::list_cbl_occurrences
        ))
        .routes(utoipa_axum::routes!(
            crate::cbl_sources_v2::compare::compare_cbl_sources
        ));
    {
        let openapi = router.get_openapi_mut();
        for (path, item) in plan_paths.paths.into_iter().chain(preview_paths.paths) {
            if let Some(existing) = openapi.paths.paths.get_mut(&path) {
                existing.merge_operations(item);
            } else {
                openapi.paths.paths.insert(path, item);
            }
        }
        let components = openapi
            .components
            .get_or_insert_with(utoipa::openapi::Components::new);
        components.schemas.extend(plan_schemas);
        components.schemas.extend(preview_schemas);
    }
    router
}
