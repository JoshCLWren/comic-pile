//! Canonical Reading List release subscriptions.
//!
//! Following a ComicVine volume is a property of a reader-owned Reading List
//! and an owned Thread, not of the retired Reading Plan product. These
//! operations expose that ownership by Reading List id. The existing
//! `reading_plan_release_sources` table is reused as durable storage until the
//! storage-retirement issue removes the legacy Plan columns; no public request
//! or response here carries a Plan id.

use crate::{auth::AuthenticatedUser, db, ApiError, AppState};
use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    Json,
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use utoipa::ToSchema;

#[derive(Debug, Deserialize, ToSchema)]
pub struct ReleaseSourceListQuery {
    pub list_id: i32,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct ReadingListReleaseSource {
    pub source_id: i32,
    pub list_id: i32,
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
    ApiError::with_status(
        axum::http::StatusCode::UNPROCESSABLE_ENTITY,
        detail.into(),
    )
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

fn display_value(metadata: Option<&serde_json::Value>) -> serde_json::Value {
    let mut display = serde_json::Map::new();
    let Some(metadata) = metadata else {
        return serde_json::Value::Object(display);
    };
    for (target, keys) in [
        ("title", &["name", "title"][..]),
        ("publisher", &["publisher"][..]),
    ] {
        for key in keys {
            match metadata.get(*key) {
                Some(serde_json::Value::String(value)) if !value.trim().is_empty() => {
                    display.insert(
                        target.to_string(),
                        serde_json::Value::String(value.trim().to_string()),
                    );
                    break;
                }
                Some(serde_json::Value::Object(object)) if *key == "publisher" => {
                    if let Some(name) = object
                        .get("name")
                        .and_then(serde_json::Value::as_str)
                        .filter(|name| !name.trim().is_empty())
                    {
                        display.insert(
                            target.to_string(),
                            serde_json::Value::String(name.trim().to_string()),
                        );
                        break;
                    }
                }
                _ => {}
            }
        }
    }
    let start_year = metadata
        .get("start_year")
        .and_then(|value| {
            value
                .as_i64()
                .or_else(|| value.as_str().and_then(|text| text.trim().parse().ok()))
        });
    if let Some(year) = start_year.and_then(|year| i32::try_from(year).ok()) {
        display.insert("start_year".to_string(), serde_json::json!(year));
    }
    let issue_count = ["count_of_issues", "issue_count"]
        .iter()
        .find_map(|key| metadata.get(*key))
        .and_then(|value| {
            value
                .as_i64()
                .or_else(|| value.as_str().and_then(|text| text.trim().parse().ok()))
        })
        .and_then(|count| i32::try_from(count).ok());
    if let Some(count) = issue_count {
        display.insert("issue_count".to_string(), serde_json::json!(count));
    }
    serde_json::Value::Object(display)
}

fn provider_fields(
    metadata: Option<&serde_json::Value>,
) -> (Option<String>, Option<String>, Option<i32>, Option<i32>) {
    let display = display_value(metadata);
    (
        display
            .get("title")
            .and_then(serde_json::Value::as_str)
            .map(str::to_string),
        display
            .get("publisher")
            .and_then(serde_json::Value::as_str)
            .map(str::to_string),
        display
            .get("start_year")
            .and_then(serde_json::Value::as_i64)
            .and_then(|year| i32::try_from(year).ok()),
        display
            .get("issue_count")
            .and_then(serde_json::Value::as_i64)
            .and_then(|count| i32::try_from(count).ok()),
    )
}

/// `GET /api/v2/releases/sources?list_id=`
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
            SELECT rps.id, rps.custom_cbl_list_id, rps.thread_id,
                   rps.external_identity_id, ei.external_id, ei.metadata_json,
                   rps.enabled, rps.last_synced_at::text
            FROM reading_plan_release_sources rps
            JOIN custom_cbl_lists l ON l.id = rps.custom_cbl_list_id
            JOIN external_identities ei ON ei.id = rps.external_identity_id
            WHERE rps.custom_cbl_list_id = $1 AND l.user_id = $2
            ORDER BY rps.created_at, rps.id
            "#,
            &[&query.list_id, &user.id()],
        )
        .await
        .map_err(db::query_error)?;
    let sources = rows
        .iter()
        .map(|row| {
            let metadata: Option<serde_json::Value> = row.get(5);
            let (provider_title, provider_publisher, provider_start_year, provider_issue_count) =
                provider_fields(metadata.as_ref());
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
                enabled: row.get(6),
                last_synced_at: row.get(7),
            }
        })
        .collect();
    Ok(Json(sources))
}

/// `POST /api/v2/releases/sources`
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
            SELECT ei.external_id, ei.metadata_json
            FROM thread_external_series_mappings tesm
            JOIN external_identities ei ON ei.id = tesm.external_identity_id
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
    let metadata: Option<serde_json::Value> = mapping.get(1);

    let row = tx
        .query_one(
            r#"
            INSERT INTO reading_plan_release_sources
              (plan_id, custom_cbl_list_id, thread_id, external_identity_id,
               enabled, created_at, updated_at)
            VALUES (NULL, $1, $2, $3, TRUE, NOW(), NOW())
            ON CONFLICT (custom_cbl_list_id, thread_id, external_identity_id)
              WHERE custom_cbl_list_id IS NOT NULL
            DO UPDATE SET enabled = TRUE, updated_at = NOW()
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
        provider_fields(metadata.as_ref());
    Ok((
        StatusCode::CREATED,
        Json(ReadingListReleaseSource {
            source_id: row.get(0),
            list_id: payload.list_id,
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
            SELECT rps.id, rps.custom_cbl_list_id, rps.thread_id,
                   rps.external_identity_id, ei.external_id, ei.metadata_json,
                   rps.last_synced_at::text
            FROM reading_plan_release_sources rps
            JOIN custom_cbl_lists l ON l.id = rps.custom_cbl_list_id
            JOIN external_identities ei ON ei.id = rps.external_identity_id
            WHERE rps.id = $1 AND l.user_id = $2
            FOR UPDATE OF rps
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
        "UPDATE reading_plan_release_sources SET enabled = $1, updated_at = NOW() WHERE id = $2",
        &[&payload.enabled, &source_id],
    )
    .await
    .map_err(db::query_error)?;
    tx.commit().await.map_err(db::query_error)?;

    let metadata: Option<serde_json::Value> = source.get(5);
    let (provider_title, provider_publisher, provider_start_year, provider_issue_count) =
        provider_fields(metadata.as_ref());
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
        last_synced_at: source.get(6),
    }))
}

/// `DELETE /api/v2/releases/sources/{source_id}`
pub async fn delete_release_source(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Path(source_id): Path<i32>,
) -> Result<StatusCode, ApiError> {
    let conn = db::checkout(&state).await?;
    let deleted = conn
        .execute(
            r#"
            DELETE FROM reading_plan_release_sources rps
            USING custom_cbl_lists l
            WHERE rps.id = $1
              AND rps.custom_cbl_list_id = l.id
              AND l.user_id = $2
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
            SELECT DISTINCT t.id, t.title, tesm.external_identity_id,
                   ei.external_id, ei.metadata_json
            FROM custom_cbl_entries e
            JOIN issues i ON i.id = e.issue_id
            JOIN threads t ON t.id = i.thread_id AND t.user_id = $2
            JOIN thread_external_series_mappings tesm
              ON tesm.thread_id = t.id AND tesm.status = 'confirmed'
            JOIN external_identities ei
              ON ei.id = tesm.external_identity_id
             AND ei.provider = 'comicvine'
             AND ei.entity_type = 'series'
            WHERE e.list_id = $1
              AND NOT EXISTS (
                SELECT 1 FROM reading_plan_release_sources rps
                WHERE rps.custom_cbl_list_id = $1
                  AND rps.thread_id = t.id
                  AND rps.external_identity_id = tesm.external_identity_id
              )
            ORDER BY t.id, tesm.external_identity_id
            "#,
            &[&query.list_id, &user.id()],
        )
        .await
        .map_err(|error| {
            eprintln!("release candidates query error: {error:?}");
            db::query_error(error)
        })?;
    let candidates = rows
        .iter()
        .map(|row| {
            let metadata: Option<serde_json::Value> = row.get(4);
            let (provider_title, provider_publisher, provider_start_year, provider_issue_count) =
                provider_fields(metadata.as_ref());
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

#[utoipa::path(get, path = "/api/v2/releases/sources", tag = "release-subscriptions", operation_id = "release_subscriptions_list", params(("list_id" = i32, Query)), responses((status = 200, body = Vec<ReadingListReleaseSource>)), security(("HTTPBearer" = [])))]
pub fn list_documentation() {}

#[utoipa::path(post, path = "/api/v2/releases/sources", tag = "release-subscriptions", operation_id = "release_subscriptions_create", request_body = ReleaseSourceCreateRequest, responses((status = 201, body = ReadingListReleaseSource)), security(("HTTPBearer" = [])))]
pub fn create_documentation() {}

#[utoipa::path(patch, path = "/api/v2/releases/sources/{source_id}", tag = "release-subscriptions", operation_id = "release_subscriptions_update", params(("source_id" = i32, Path)), request_body = ReleaseSourceUpdateRequest, responses((status = 200, body = ReadingListReleaseSource)), security(("HTTPBearer" = [])))]
pub fn update_documentation() {}

#[utoipa::path(delete, path = "/api/v2/releases/sources/{source_id}", tag = "release-subscriptions", operation_id = "release_subscriptions_delete", params(("source_id" = i32, Path)), responses((status = 204, description = "Release source deleted")), security(("HTTPBearer" = [])))]
pub fn delete_documentation() {}

#[utoipa::path(get, path = "/api/v2/releases/sources/candidates", tag = "release-subscriptions", operation_id = "release_subscriptions_candidates", params(("list_id" = i32, Query)), responses((status = 200, body = ReadingListReleaseCandidatesResponse)), security(("HTTPBearer" = [])))]
pub fn candidates_documentation() {}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(
        list_documentation,
        create_documentation,
        update_documentation,
        delete_documentation,
        candidates_documentation,
    ),
    components(schemas(
        ReadingListReleaseSource,
        ReleaseSourceCreateRequest,
        ReleaseSourceUpdateRequest,
        ReadingListReleaseCandidate,
        ReadingListReleaseCandidatesResponse,
    ))
)]
pub struct ReleaseSubscriptionsApi;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provider_fields_reads_known_metadata_shapes() {
        let metadata = serde_json::json!({
            "name": "Saga",
            "publisher": { "name": "Image" },
            "start_year": "2012",
            "count_of_issues": 54
        });
        let (title, publisher, year, count) = provider_fields(Some(&metadata));
        assert_eq!(title.as_deref(), Some("Saga"));
        assert_eq!(publisher.as_deref(), Some("Image"));
        assert_eq!(year, Some(2012));
        assert_eq!(count, Some(54));
    }
}
