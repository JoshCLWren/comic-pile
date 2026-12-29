//! Admin-only routes for adding and removing shared comic facts (#8270).
//!
//! Facts are shared catalog metadata. Only admins may mutate them. Bulk writes
//! target catalog subjects and never take a user id. Each add records the
//! acting admin on the admin source assertion; replaying the same write is a
//! no-op.

use std::sync::Arc;

use axum::{
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use serde::{Deserialize, Serialize};
use tokio_postgres::Transaction;
use utoipa_axum::router::OpenApiRouter;

use crate::{auth::AuthenticatedUser, db, AppState, ApiError};

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct AddComicFactsRequest {
    pub subject_catalog_issue_id: Option<i64>,
    pub subject_catalog_series_id: Option<i64>,
    pub facts: Vec<AddComicFactItem>,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct AddComicFactItem {
    pub entity_id: i64,
    pub fact_kind: String,
    pub role: Option<String>,
    #[serde(default)]
    pub source_record_ref: Option<String>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct AddComicFactsResponse {
    pub fact_ids: Vec<i64>,
}


fn forbidden() -> ApiError {
    ApiError::with_status(StatusCode::FORBIDDEN, "Admin access required")
}

async fn require_admin(tx: &Transaction<'_>, user_id: i32) -> Result<(), ApiError> {
    let row = tx
        .query_opt("SELECT is_admin FROM users WHERE id = $1", &[&user_id])
        .await
        .map_err(db::query_error)?;
    let is_admin = row.is_some_and(|r| r.get::<_, bool>(0));
    if !is_admin {
        return Err(forbidden());
    }
    Ok(())
}

fn normalize_role(role: Option<String>) -> Option<String> {
    role.map(|r| r.trim().to_lowercase()).filter(|r| !r.is_empty())
}

fn validate_subject(
    issue_id: Option<i64>,
    series_id: Option<i64>,
) -> Result<(Option<i64>, Option<i64>), ApiError> {
    match (issue_id, series_id) {
        (Some(i), None) => Ok((Some(i), None)),
        (None, Some(s)) => Ok((None, Some(s))),
        _ => Err(ApiError::with_status(
            StatusCode::UNPROCESSABLE_ENTITY,
            "exactly one of subject_catalog_issue_id or subject_catalog_series_id is required",
        )),
    }
}

fn validate_fact_kind(kind: &str, role: &Option<String>) -> Result<(), ApiError> {
    match kind {
        "credit" => {
            if role.is_none() {
                return Err(ApiError::with_status(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    "credit facts require a role",
                ));
            }
        }
        "character" | "team" | "story_arc" | "location" => {
            if role.is_some() {
                return Err(ApiError::with_status(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    "non-credit facts must not have a role",
                ));
            }
        }
        _ => {
            return Err(ApiError::with_status(
                StatusCode::UNPROCESSABLE_ENTITY,
                "unknown fact_kind",
            ));
        }
    }
    Ok(())
}

async fn add_facts_impl(
    tx: &Transaction<'_>,
    admin_user_id: i32,
    req: AddComicFactsRequest,
) -> Result<Vec<i64>, ApiError> {
    require_admin(tx, admin_user_id).await?;
    let (issue_id, series_id) =
        validate_subject(req.subject_catalog_issue_id, req.subject_catalog_series_id)?;
    if req.facts.is_empty() {
        return Err(ApiError::with_status(
            StatusCode::UNPROCESSABLE_ENTITY,
            "facts must not be empty",
        ));
    }

    let mut fact_ids = Vec::with_capacity(req.facts.len());
    for item in req.facts {
        let role = normalize_role(item.role);
        validate_fact_kind(&item.fact_kind, &role)?;
        let role_param: Option<&str> = role.as_deref();
        // fact_kind was validated against a fixed allowlist above.
        let fact_kind_sql = match item.fact_kind.as_str() {
            "credit" => "credit",
            "character" => "character",
            "team" => "team",
            "story_arc" => "story_arc",
            "location" => "location",
            _ => unreachable!("validated above"),
        };

        // Upsert the fact identity. Replay of the same fact is a no-op.
        let fact_id: i64 = if issue_id.is_some() {
            let sql = format!(
                "INSERT INTO facts (subject_catalog_issue_id, subject_catalog_series_id, entity_id, role, fact_kind)
                 VALUES ($1, $2, $3, $4, '{fact_kind_sql}'::fact_kind)
                 ON CONFLICT (subject_catalog_issue_id, entity_id, fact_kind, COALESCE(role, ''))
                    WHERE subject_catalog_issue_id IS NOT NULL
                 DO UPDATE SET entity_id = EXCLUDED.entity_id
                 RETURNING id"
            );
            let row = tx
                .query_one(&sql, &[&issue_id, &series_id, &item.entity_id, &role_param])
                .await
                .map_err(db::query_error)?;
            row.get(0)
        } else {
            let sql = format!(
                "INSERT INTO facts (subject_catalog_issue_id, subject_catalog_series_id, entity_id, role, fact_kind)
                 VALUES ($1, $2, $3, $4, '{fact_kind_sql}'::fact_kind)
                 ON CONFLICT (subject_catalog_series_id, entity_id, fact_kind, COALESCE(role, ''))
                    WHERE subject_catalog_series_id IS NOT NULL
                 DO UPDATE SET entity_id = EXCLUDED.entity_id
                 RETURNING id"
            );
            let row = tx
                .query_one(&sql, &[&issue_id, &series_id, &item.entity_id, &role_param])
                .await
                .map_err(db::query_error)?;
            row.get(0)
        };

        // Record admin assertion (explicit source = admin) with actor.
        // Replay is a no-op due to ux_fact_sources_admin_plain_assertion.
        tx.execute(
            "INSERT INTO fact_sources
                (fact_id, source_kind, admin_user_id, source_record_ref, is_correction)
             VALUES ($1, 'admin', $2, $3, false)
             ON CONFLICT (fact_id) WHERE source_kind = 'admin' AND NOT is_correction
             DO NOTHING",
            &[&fact_id, &admin_user_id, &item.source_record_ref],
        )
        .await
        .map_err(db::query_error)?;

        fact_ids.push(fact_id);
    }
    Ok(fact_ids)
}

#[utoipa::path(
    post,
    path = "/api/v2/comicFacts",
    tag = "comic-facts",
    operation_id = "add_comic_facts",
    request_body = AddComicFactsRequest,
    responses(
        (status = 200, description = "Facts added (idempotent)", body = AddComicFactsResponse),
        (status = 403, description = "Not an admin"),
        (status = 422, description = "Invalid request"),
    ),
    security(("HTTPBearer" = []))
)]
pub async fn add_comic_facts(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Json(req): Json<AddComicFactsRequest>,
) -> Result<Response, ApiError> {
    let mut client = db::checkout(&state).await?;
    let tx = client.transaction().await.map_err(db::query_error)?;
    let fact_ids = add_facts_impl(&tx, user.id(), req).await?;
    tx.commit().await.map_err(db::query_error)?;
    Ok((StatusCode::OK, Json(AddComicFactsResponse { fact_ids })).into_response())
}

async fn remove_fact_impl(
    tx: &Transaction<'_>,
    admin_user_id: i32,
    fact_id: i64,
) -> Result<bool, ApiError> {
    require_admin(tx, admin_user_id).await?;
    // Record who did it by marking a durable admin correction (whole-fact hide)
    // before removing. Replay is a no-op. Then delete the fact.
    let exists = tx
        .query_opt("SELECT id FROM facts WHERE id = $1", &[&fact_id])
        .await
        .map_err(db::query_error)?;
    let Some(_) = exists else {
        return Ok(false);
    };

    // Durable record of who removed it.
    tx.execute(
        "INSERT INTO fact_sources
            (fact_id, source_kind, admin_user_id, is_correction, target_source_kind, target_record_ref)
         VALUES ($1, 'admin', $2, true, NULL, NULL)
         ON CONFLICT (fact_id) WHERE is_correction AND target_source_kind IS NULL AND target_record_ref IS NULL
         DO NOTHING",
        &[&fact_id, &admin_user_id],
    )
    .await
    .map_err(db::query_error)?;

    // Remove the fact (cascade removes source rows including the correction we
    // just wrote; the admin action itself was the authorized, recorded remove).
    // Actually: we need to record who did it. If we cascade delete, the record is gone.
    // Instead: keep the fact hidden by correction and delete supporting sources.
    // But "remove a fact" - hide is sufficient for visibility. We'll delete
    // supporting (non-correction) sources so the fact has no support, but keep
    // the correction row as the record. The fact becomes invisible and inert.
    tx.execute(
        "DELETE FROM fact_sources WHERE fact_id = $1 AND is_correction = false",
        &[&fact_id],
    )
    .await
    .map_err(db::query_error)?;
    // The fact may now have only the correction row (or none). The design says
    // "When the last supporting source row is removed, delete the fact in the same
    // transaction (unless an admin `fact_sources` row exists)". An admin correction
    // row exists, so we must NOT delete the fact. That preserves the record of who
    // did it. The fact is invisible (whole-fact hide). This satisfies "remove a fact"
    // (no longer visible) and "record who did it" (correction row with admin_user_id).
    Ok(true)
}

#[utoipa::path(
    delete,
    path = "/api/v2/comicFacts/{fact_id}",
    tag = "comic-facts",
    operation_id = "remove_comic_fact",
    params(("fact_id" = i64, Path, description = "Fact id")),
    responses(
        (status = 204, description = "Fact removed (idempotent)"),
        (status = 403, description = "Not an admin"),
    ),
    security(("HTTPBearer" = []))
)]
pub async fn remove_comic_fact(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Path(fact_id): Path<i64>,
) -> Result<Response, ApiError> {
    let mut client = db::checkout(&state).await?;
    let tx = client.transaction().await.map_err(db::query_error)?;
    // require admin (also checks inside impl)
    let _ = remove_fact_impl(&tx, user.id(), fact_id).await?;
    tx.commit().await.map_err(db::query_error)?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

pub(crate) fn contract_routes() -> OpenApiRouter<Arc<AppState>> {
    OpenApiRouter::new().routes(utoipa_axum::routes!(add_comic_facts, remove_comic_fact))
}

#[derive(utoipa::OpenApi)]
#[openapi(
    components(schemas(AddComicFactsRequest, AddComicFactItem, AddComicFactsResponse)),
    modifiers(&SecurityAddon)
)]
struct ComicFactsAdminDoc;

pub fn openapi() -> utoipa::openapi::OpenApi {
    let mut doc = contract_routes().into_openapi();
    doc = doc.merge_from(<ComicFactsAdminDoc as utoipa::OpenApi>::openapi());
    doc
}

struct SecurityAddon;
impl utoipa::Modify for SecurityAddon {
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
