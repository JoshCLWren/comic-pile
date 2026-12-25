//! Release follows managed from a Reading List.
//!
//! Following a ComicVine volume is a property of a reader-owned Reading List
//! and an owned Thread, not of the retired Reading Plan product. These
//! operations expose that ownership by Reading List id; no public request or
//! response here carries a Plan id.
//!
//! A follow belongs to the thread (`thread_release_follows`, #7406; see
//! `thread_follow` for following straight from a thread). These list-keyed
//! operations create and show follows whose `append_list_id` is the list, so
//! released issues are also appended to it. Following from a list still
//! requires the thread to be part of that list, because that list is where
//! the new issues land.

use crate::{auth::AuthenticatedUser, db, ApiError, AppState};
use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    Json,
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use utoipa::ToSchema;

mod metadata;
pub mod thread_follow;
use metadata::provider_fields;

#[derive(Debug, Deserialize, ToSchema)]
pub struct ReleaseSourceListQuery {
    pub list_id: i32,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct ReadingListReleaseSource {
    pub source_id: i32,
    /// Reading List that also receives released issues, when the follow was
    /// made from a list. `None` for follows created from the thread.
    pub list_id: Option<i32>,
    pub thread_id: i32,
    pub external_identity_id: i32,
    pub provider_volume_id: String,
    pub provider_title: Option<String>,
    pub provider_publisher: Option<String>,
    pub provider_start_year: Option<i32>,
    pub provider_issue_count: Option<i32>,
    pub enabled: bool,
    pub last_synced_at: Option<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ReleaseSourceCreateRequest {
    pub list_id: i32,
    pub thread_id: i32,
    pub external_identity_id: i32,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ReleaseSourceUpdateRequest {
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct ReadingListReleaseCandidate {
    pub thread_id: i32,
    pub thread_title: String,
    pub external_identity_id: i32,
    pub provider_volume_id: String,
    pub provider_title: Option<String>,
    pub provider_publisher: Option<String>,
    pub provider_start_year: Option<i32>,
    pub provider_issue_count: Option<i32>,
    pub enableable: bool,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct ReadingListReleaseCandidatesResponse {
    pub candidates: Vec<ReadingListReleaseCandidate>,
}

fn not_found(detail: impl Into<String>) -> ApiError {
    ApiError::with_status(axum::http::StatusCode::NOT_FOUND, detail.into())
}

fn unprocessable(detail: impl Into<String>) -> ApiError {
    ApiError::with_status(axum::http::StatusCode::UNPROCESSABLE_ENTITY, detail.into())
}

/// Verify that the Reading List belongs to the caller.
async fn require_owned_list(
    conn: &deadpool_postgres::Client,
    user_id: i32,
    list_id: i32,
) -> Result<(), ApiError> {
    conn.query_opt(
        "SELECT id FROM custom_cbl_lists WHERE id = $1 AND user_id = $2",
        &[&list_id, &user_id],
    )
    .await
    .map_err(db::query_error)?
    .ok_or_else(|| not_found(format!("Reading List {list_id} not found")))?;
    Ok(())
}

/// `GET /api/v2/releases/sources?list_id=`
#[utoipa::path(get, path = "/api/v2/releases/sources", tag = "release-subscriptions", operation_id = "release_subscriptions_list", params(("list_id" = i32, Query)), responses((status = 200, body = Vec<ReadingListReleaseSource>)), security(("HTTPBearer" = [])))]
pub async fn list_release_sources(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Query(query): Query<ReleaseSourceListQuery>,
) -> Result<Json<Vec<ReadingListReleaseSource>>, ApiError> {
    let conn = db::checkout(&state).await?;
    require_owned_list(&conn, user.id(), query.list_id).await?;
    let rows = conn
        .query(
            r#"
            SELECT f.id, f.append_list_id, f.thread_id,
                   f.external_identity_id, ei.external_id,
                   cv.name, cv.publisher_name, cv.start_year, cv.issue_count,
                   f.enabled, f.last_synced_at::text
            FROM thread_release_follows f
            JOIN threads t ON t.id = f.thread_id
            JOIN external_identities ei ON ei.id = f.external_identity_id
            LEFT JOIN comicvine_volumes cv ON cv.external_identity_id = ei.id
            WHERE f.append_list_id = $1 AND t.user_id = $2
            ORDER BY f.created_at, f.id
            "#,
            &[&query.list_id, &user.id()],
        )
        .await
        .map_err(db::query_error)?;
    let sources = rows
        .iter()
        .map(|row| {
            let (provider_title, provider_publisher, provider_start_year, provider_issue_count) =
                provider_fields(row.get(5), row.get(6), row.get(7), row.get(8));
            ReadingListReleaseSource {
                source_id: row.get(0),
                list_id: row.get(1),
                thread_id: row.get(2),
                external_identity_id: row.get(3),
                provider_volume_id: row.get(4),
                provider_title,
                provider_publisher,
                provider_start_year,
                provider_issue_count,
                enabled: row.get(9),
                last_synced_at: row.get(10),
            }
        })
        .collect();
    Ok(Json(sources))
}

/// `POST /api/v2/releases/sources`
#[utoipa::path(post, path = "/api/v2/releases/sources", tag = "release-subscriptions", operation_id = "release_subscriptions_create", request_body = ReleaseSourceCreateRequest, responses((status = 201, body = ReadingListReleaseSource)), security(("HTTPBearer" = [])))]
pub async fn create_release_source(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Json(payload): Json<ReleaseSourceCreateRequest>,
) -> Result<(StatusCode, Json<ReadingListReleaseSource>), ApiError> {
    let mut conn = db::checkout(&state).await?;
    let tx = conn
        .build_transaction()
        .start()
        .await
        .map_err(db::query_error)?;
    tx.query_opt(
        "SELECT id FROM custom_cbl_lists WHERE id = $1 AND user_id = $2 FOR UPDATE",
        &[&payload.list_id, &user.id()],
    )
    .await
    .map_err(db::query_error)?
    .ok_or_else(|| not_found(format!("Reading List {} not found", payload.list_id)))?;

    tx.query_opt(
        "SELECT id FROM threads WHERE id = $1 AND user_id = $2",
        &[&payload.thread_id, &user.id()],
    )
    .await
    .map_err(db::query_error)?
    .ok_or_else(|| not_found(format!("Thread {} not found", payload.thread_id)))?;

    // A subscription targets a Thread that actually participates in this list.
    let in_list = tx
        .query_opt(
            r#"
            SELECT 1
            FROM custom_cbl_entries e
            JOIN issues i ON i.id = e.issue_id
            WHERE e.list_id = $1 AND i.thread_id = $2
            LIMIT 1
            "#,
            &[&payload.list_id, &payload.thread_id],
        )
        .await
        .map_err(db::query_error)?
        .is_some();
    if !in_list {
        return Err(unprocessable(
            "Thread must be part of this Reading List before following its releases",
        ));
    }

    let mapping = tx
        .query_opt(
            r#"
            SELECT ei.external_id,
                   cv.name, cv.publisher_name, cv.start_year, cv.issue_count
            FROM thread_external_series_mappings tesm
            JOIN external_identities ei ON ei.id = tesm.external_identity_id
            LEFT JOIN comicvine_volumes cv ON cv.external_identity_id = ei.id
            WHERE tesm.thread_id = $1
              AND tesm.external_identity_id = $2
              AND tesm.status = 'confirmed'
              AND ei.provider = 'comicvine'
              AND ei.entity_type = 'series'
            "#,
            &[&payload.thread_id, &payload.external_identity_id],
        )
        .await
        .map_err(db::query_error)?
        .ok_or_else(|| {
            unprocessable("Provider volume must be a confirmed mapping for the thread")
        })?;
    let provider_volume_id: String = mapping.get(0);

    let row = tx
        .query_one(
            r#"
            INSERT INTO thread_release_follows
              (append_list_id, thread_id, external_identity_id,
               enabled, created_at, updated_at)
            VALUES ($1, $2, $3, TRUE, NOW(), NOW())
            ON CONFLICT (thread_id, external_identity_id)
            DO UPDATE SET enabled = TRUE, append_list_id = EXCLUDED.append_list_id,
                          updated_at = NOW()
            RETURNING id, enabled, last_synced_at::text
            "#,
            &[
                &payload.list_id,
                &payload.thread_id,
                &payload.external_identity_id,
            ],
        )
        .await
        .map_err(db::query_error)?;
    tx.commit().await.map_err(db::query_error)?;

    let (provider_title, provider_publisher, provider_start_year, provider_issue_count) =
        provider_fields(mapping.get(1), mapping.get(2), mapping.get(3), mapping.get(4));
    Ok((
        StatusCode::CREATED,
        Json(ReadingListReleaseSource {
            source_id: row.get(0),
            list_id: Some(payload.list_id),
            thread_id: payload.thread_id,
            external_identity_id: payload.external_identity_id,
            provider_volume_id,
            provider_title,
            provider_publisher,
            provider_start_year,
            provider_issue_count,
            enabled: row.get(1),
            last_synced_at: row.get(2),
        }),
    ))
}

/// `PATCH /api/v2/releases/sources/{source_id}`
#[utoipa::path(patch, path = "/api/v2/releases/sources/{source_id}", tag = "release-subscriptions", operation_id = "release_subscriptions_update", params(("source_id" = i32, Path)), request_body = ReleaseSourceUpdateRequest, responses((status = 200, body = ReadingListReleaseSource)), security(("HTTPBearer" = [])))]
pub async fn update_release_source(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Path(source_id): Path<i32>,
    Json(payload): Json<ReleaseSourceUpdateRequest>,
) -> Result<Json<ReadingListReleaseSource>, ApiError> {
    let mut conn = db::checkout(&state).await?;
    let tx = conn
        .build_transaction()
        .start()
        .await
        .map_err(db::query_error)?;
    let source = tx
        .query_opt(
            r#"
            SELECT f.id, f.append_list_id, f.thread_id,
                   f.external_identity_id, ei.external_id,
                   cv.name, cv.publisher_name, cv.start_year, cv.issue_count,
                   f.last_synced_at::text
            FROM thread_release_follows f
            JOIN threads t ON t.id = f.thread_id
            JOIN external_identities ei ON ei.id = f.external_identity_id
            LEFT JOIN comicvine_volumes cv ON cv.external_identity_id = ei.id
            WHERE f.id = $1 AND t.user_id = $2
            FOR UPDATE OF f
            "#,
            &[&source_id, &user.id()],
        )
        .await
        .map_err(db::query_error)?
        .ok_or_else(|| not_found(format!("Release source {source_id} not found")))?;

    let thread_id: i32 = source.get(2);
    let external_identity_id: i32 = source.get(3);
    if payload.enabled {
        let mapping = tx
            .query_opt(
                r#"
                SELECT 1
                FROM thread_external_series_mappings tesm
                JOIN external_identities ei ON ei.id = tesm.external_identity_id
                WHERE tesm.thread_id = $1
                  AND tesm.external_identity_id = $2
                  AND tesm.status = 'confirmed'
                  AND ei.provider = 'comicvine'
                  AND ei.entity_type = 'series'
                "#,
                &[&thread_id, &external_identity_id],
            )
            .await
            .map_err(db::query_error)?;
        if mapping.is_none() {
            return Err(unprocessable("Mapping no longer confirmed"));
        }
    }
    tx.execute(
        "UPDATE thread_release_follows SET enabled = $1, updated_at = NOW() WHERE id = $2",
        &[&payload.enabled, &source_id],
    )
    .await
    .map_err(db::query_error)?;
    tx.commit().await.map_err(db::query_error)?;

    let (provider_title, provider_publisher, provider_start_year, provider_issue_count) =
        provider_fields(source.get(5), source.get(6), source.get(7), source.get(8));
    Ok(Json(ReadingListReleaseSource {
        source_id,
        list_id: source.get(1),
        thread_id,
        external_identity_id,
        provider_volume_id: source.get(4),
        provider_title,
        provider_publisher,
        provider_start_year,
        provider_issue_count,
        enabled: payload.enabled,
        last_synced_at: source.get(9),
    }))
}

/// `DELETE /api/v2/releases/sources/{source_id}`
#[utoipa::path(delete, path = "/api/v2/releases/sources/{source_id}", tag = "release-subscriptions", operation_id = "release_subscriptions_delete", params(("source_id" = i32, Path)), responses((status = 204, description = "Release source deleted")), security(("HTTPBearer" = [])))]
pub async fn delete_release_source(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Path(source_id): Path<i32>,
) -> Result<StatusCode, ApiError> {
    let conn = db::checkout(&state).await?;
    let deleted = conn
        .execute(
            r#"
            DELETE FROM thread_release_follows f
            USING threads t
            WHERE f.id = $1
              AND f.thread_id = t.id
              AND t.user_id = $2
            "#,
            &[&source_id, &user.id()],
        )
        .await
        .map_err(db::query_error)?;
    if deleted == 0 {
        return Err(not_found(format!("Release source {source_id} not found")));
    }
    Ok(StatusCode::NO_CONTENT)
}

/// `GET /api/v2/releases/sources/candidates?list_id=`
#[utoipa::path(get, path = "/api/v2/releases/sources/candidates", tag = "release-subscriptions", operation_id = "release_subscriptions_candidates", params(("list_id" = i32, Query)), responses((status = 200, body = ReadingListReleaseCandidatesResponse)), security(("HTTPBearer" = [])))]
pub async fn list_release_candidates(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Query(query): Query<ReleaseSourceListQuery>,
) -> Result<Json<ReadingListReleaseCandidatesResponse>, ApiError> {
    let conn = db::checkout(&state).await?;
    require_owned_list(&conn, user.id(), query.list_id).await?;
    let rows = conn
        .query(
            r#"
            SELECT DISTINCT ON (t.id, tesm.external_identity_id)
                   t.id, t.title, tesm.external_identity_id,
                   ei.external_id,
                   cv.name, cv.publisher_name, cv.start_year, cv.issue_count
            FROM custom_cbl_entries e
            JOIN issues i ON i.id = e.issue_id
            JOIN threads t ON t.id = i.thread_id AND t.user_id = $2
            JOIN thread_external_series_mappings tesm
              ON tesm.thread_id = t.id AND tesm.status = 'confirmed'
            JOIN external_identities ei
              ON ei.id = tesm.external_identity_id
             AND ei.provider = 'comicvine'
             AND ei.entity_type = 'series'
            LEFT JOIN comicvine_volumes cv ON cv.external_identity_id = ei.id
            WHERE e.list_id = $1
              AND NOT EXISTS (
                SELECT 1 FROM thread_release_follows f
                WHERE f.thread_id = t.id
                  AND f.external_identity_id = tesm.external_identity_id
              )
            ORDER BY t.id, tesm.external_identity_id
            "#,
            &[&query.list_id, &user.id()],
        )
        .await
        .map_err(db::query_error)?;
    let candidates = rows
        .iter()
        .map(|row| {
            let (provider_title, provider_publisher, provider_start_year, provider_issue_count) =
                provider_fields(row.get(4), row.get(5), row.get(6), row.get(7));
            ReadingListReleaseCandidate {
                thread_id: row.get(0),
                thread_title: row.get(1),
                external_identity_id: row.get(2),
                provider_volume_id: row.get(3),
                provider_title,
                provider_publisher,
                provider_start_year,
                provider_issue_count,
                enableable: true,
            }
        })
        .collect();
    Ok(Json(ReadingListReleaseCandidatesResponse { candidates }))
}

/// Register the Reading List release operations from their actual handlers.
pub(crate) fn contract_routes() -> utoipa_axum::router::OpenApiRouter<Arc<AppState>> {
    utoipa_axum::router::OpenApiRouter::new()
        .routes(utoipa_axum::routes!(
            list_release_sources,
            create_release_source
        ))
        .routes(utoipa_axum::routes!(list_release_candidates))
        .routes(utoipa_axum::routes!(
            update_release_source,
            delete_release_source
        ))
        .routes(utoipa_axum::routes!(
            crate::release_sync::get_sync_status
        ))
        .routes(utoipa_axum::routes!(
            crate::release_sync::sync_released_issues_endpoint
        ))
        .routes(utoipa_axum::routes!(
            thread_follow::get_thread_release_follow,
            thread_follow::follow_thread_releases,
            thread_follow::unfollow_thread_releases
        ))
}
