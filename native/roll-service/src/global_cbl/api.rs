//! Authenticated v2 handlers and documented operations for global CBLs.

use crate::{
    auth::AuthenticatedUser,
    global_cbl::{
        GlobalCblDefinition, GlobalCblDefinitionEdit, GlobalCblEntry, GlobalCblEntryWrite,
        GlobalCblReconciliation, GlobalCblSummary,
    },
    ApiError, AppState,
};
use axum::{
    extract::{Path, State},
    http::StatusCode,
    Json,
};
use std::sync::Arc;

#[utoipa::path(
    get,
    path = "/api/v2/cbl/definitions",
    tag = "cbl-definitions",
    operation_id = "global_cbl_definitions_list",
    description = "Discover global CBL definitions with the reader's adoption flag.",
    responses((status = 200, description = "Global definitions", body = Vec<GlobalCblSummary>)),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
pub fn list_global_cbl_definitions_documentation() {}

#[utoipa::path(
    get,
    path = "/api/v2/cbl/definitions/{definition_key}",
    tag = "cbl-definitions",
    operation_id = "global_cbl_definition_get",
    params(("definition_key" = String, Path, description = "Stable global definition key")),
    responses(
        (status = 200, description = "Global definition", body = GlobalCblDefinition),
        (status = 404, description = "Definition not found")
    ),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
pub fn get_global_cbl_definition_documentation() {}

#[utoipa::path(
    post,
    path = "/api/v2/cbl/definitions/{definition_key}/adoption",
    tag = "cbl-definitions",
    operation_id = "global_cbl_definition_adopt",
    params(("definition_key" = String, Path, description = "Stable global definition key")),
    responses((status = 200, description = "Adopted definition", body = GlobalCblDefinition)),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
pub fn adopt_global_cbl_definition_documentation() {}

#[utoipa::path(
    delete,
    path = "/api/v2/cbl/definitions/{definition_key}/adoption",
    tag = "cbl-definitions",
    operation_id = "global_cbl_definition_remove_adoption",
    params(("definition_key" = String, Path, description = "Stable global definition key")),
    responses((status = 204, description = "Adoption removed")),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
pub fn remove_global_cbl_definition_adoption_documentation() {}

#[utoipa::path(
    patch,
    path = "/api/v2/cbl/definitions/{definition_key}",
    tag = "cbl-definitions",
    operation_id = "global_cbl_definition_edit",
    params(("definition_key" = String, Path, description = "Stable global definition key")),
    request_body = GlobalCblDefinitionEdit,
    responses(
        (status = 200, description = "Updated definition", body = GlobalCblDefinition),
        (status = 403, description = "Not a trusted author"),
        (status = 409, description = "Revision conflict")
    ),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
pub fn edit_global_cbl_definition_documentation() {}

#[utoipa::path(
    get,
    path = "/api/v2/cbl/definitions/{definition_key}/reconciliation",
    tag = "cbl-definitions",
    operation_id = "global_cbl_definition_reconciliation",
    params(("definition_key" = String, Path, description = "Stable global definition key")),
    responses((status = 200, description = "Identity-level reconciliation", body = GlobalCblReconciliation)),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
pub fn reconciliation_global_cbl_definition_documentation() {}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(
        list_global_cbl_definitions_documentation,
        get_global_cbl_definition_documentation,
        adopt_global_cbl_definition_documentation,
        remove_global_cbl_definition_adoption_documentation,
        edit_global_cbl_definition_documentation,
        reconciliation_global_cbl_definition_documentation
    ),
    components(schemas(
        GlobalCblEntry,
        GlobalCblDefinition,
        GlobalCblSummary,
        GlobalCblReconciliation,
        GlobalCblEntryWrite,
        GlobalCblDefinitionEdit
    )),
    modifiers(&GlobalCblSecurityAddon)
)]
pub(crate) struct GlobalCblApi;

struct GlobalCblSecurityAddon;

impl utoipa::Modify for GlobalCblSecurityAddon {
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

/// `GET /api/v2/cbl/definitions`
pub async fn list_definitions_handler(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
) -> Result<Json<Vec<GlobalCblSummary>>, ApiError> {
    Ok(Json(
        crate::global_cbl::domain::list_definitions(&state, user.id()).await?,
    ))
}

/// `GET /api/v2/cbl/definitions/{definition_key}`
pub async fn get_definition_handler(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Path(definition_key): Path<String>,
) -> Result<Json<GlobalCblDefinition>, ApiError> {
    Ok(Json(
        crate::global_cbl::domain::get_definition(&state, user.id(), &definition_key).await?,
    ))
}

/// `POST /api/v2/cbl/definitions/{definition_key}/adoption`
pub async fn adopt_definition_handler(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Path(definition_key): Path<String>,
) -> Result<Json<GlobalCblDefinition>, ApiError> {
    Ok(Json(
        crate::global_cbl::domain::adopt_definition(&state, user.id(), &definition_key).await?,
    ))
}

/// `DELETE /api/v2/cbl/definitions/{definition_key}/adoption`
pub async fn remove_adoption_handler(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Path(definition_key): Path<String>,
) -> Result<StatusCode, ApiError> {
    crate::global_cbl::domain::remove_adoption(&state, user.id(), &definition_key).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// `PATCH /api/v2/cbl/definitions/{definition_key}`
pub async fn edit_definition_handler(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Path(definition_key): Path<String>,
    Json(request): Json<GlobalCblDefinitionEdit>,
) -> Result<Json<GlobalCblDefinition>, ApiError> {
    Ok(Json(
        crate::global_cbl::domain::edit_definition(&state, user.id(), &definition_key, &request)
            .await?,
    ))
}

/// `GET /api/v2/cbl/definitions/{definition_key}/reconciliation`
pub async fn reconciliation_handler(
    State(state): State<Arc<AppState>>,
    _user: AuthenticatedUser,
    Path(definition_key): Path<String>,
) -> Result<Json<GlobalCblReconciliation>, ApiError> {
    Ok(Json(
        crate::global_cbl::domain::reconciliation(&state, &definition_key).await?,
    ))
}
