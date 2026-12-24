//! Follow a series from its thread (#7406).
//!
//! A follow belongs to the thread: the only precondition is a confirmed
//! ComicVine series mapping. No Reading List is involved; a follow created
//! here appends released issues to the thread only. A follow made from a
//! Reading List (`/api/v2/releases/sources`) also names that list.

use super::metadata::provider_fields;
use super::{not_found, unprocessable};
use crate::{auth::AuthenticatedUser, db, ApiError, AppState};
use axum::{
    extract::{Path, State},
    http::StatusCode,
    Json,
};
use serde::Serialize;
use std::sync::Arc;
use utoipa::ToSchema;

/// Follow state of one thread.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct ThreadReleaseFollow {
    pub thread_id: i32,
    /// True when the thread has exactly one confirmed ComicVine series mapping.
    pub eligible: bool,
    pub following: bool,
    pub follow_id: Option<i32>,
    pub external_identity_id: Option<i32>,
    pub provider_volume_id: Option<String>,
    pub provider_title: Option<String>,
    pub provider_issue_count: Option<i32>,
    pub enabled: bool,
    /// Reading List that also receives released issues, when the follow was
    /// made from a list.
    pub append_list_id: Option<i32>,
    pub last_synced_at: Option<String>,
}

struct ConfirmedSeries {
    external_identity_id: i32,
    provider_volume_id: String,
    provider_title: Option<String>,
    provider_publisher: Option<String>,
    provider_start_year: Option<i32>,
    provider_issue_count: Option<i32>,
}

async fn require_owned_thread<C: deadpool_postgres::GenericClient + Sync>(
    client: &C,
    user_id: i32,
    thread_id: i32,
) -> Result<(), ApiError> {
    client
        .query_opt(
            "SELECT id FROM threads WHERE id = $1 AND user_id = $2",
            &[&thread_id, &user_id],
        )
        .await
        .map_err(db::query_error)?
        .ok_or_else(|| not_found(format!("Thread {thread_id} not found")))?;
    Ok(())
}

/// Every confirmed ComicVine series mapping of the thread.
async fn confirmed_series<C: deadpool_postgres::GenericClient + Sync>(
    client: &C,
    thread_id: i32,
) -> Result<Vec<ConfirmedSeries>, ApiError> {
    let rows = client
        .query(
            "SELECT ei.id, ei.external_id, \
                    cv.name, cv.publisher_name, cv.start_year, cv.issue_count \
             FROM thread_external_series_mappings tesm \
             JOIN external_identities ei ON ei.id = tesm.external_identity_id \
             LEFT JOIN comicvine_volumes cv ON cv.external_identity_id = ei.id \
             WHERE tesm.thread_id = $1 AND tesm.status = 'confirmed' \
               AND ei.provider = 'comicvine' AND ei.entity_type = 'series' \
             ORDER BY ei.id",
            &[&thread_id],
        )
        .await
        .map_err(db::query_error)?;
    Ok(rows
        .iter()
        .map(|row| ConfirmedSeries {
            external_identity_id: row.get(0),
            provider_volume_id: row.get(1),
            provider_title: row.get(2),
            provider_publisher: row.get(3),
            provider_start_year: row.get(4),
            provider_issue_count: row.get(5),
        })
        .collect())
}

async fn read_follow<C: deadpool_postgres::GenericClient + Sync>(
    client: &C,
    thread_id: i32,
) -> Result<ThreadReleaseFollow, ApiError> {
    let series = confirmed_series(client, thread_id).await?;
    let follow = client
        .query_opt(
            "SELECT f.id, f.external_identity_id, ei.external_id, \
                    cv.name, cv.publisher_name, cv.start_year, cv.issue_count, \
                    f.enabled, f.append_list_id, f.last_synced_at::text \
             FROM thread_release_follows f \
             JOIN external_identities ei ON ei.id = f.external_identity_id \
             LEFT JOIN comicvine_volumes cv ON cv.external_identity_id = ei.id \
             WHERE f.thread_id = $1 ORDER BY f.id LIMIT 1",
            &[&thread_id],
        )
        .await
        .map_err(db::query_error)?;
    let eligible = series.len() == 1;
    Ok(match follow {
        Some(row) => {
            let (provider_title, _, _, provider_issue_count) =
                provider_fields(row.get(3), row.get(4), row.get(5), row.get(6));
            ThreadReleaseFollow {
                thread_id,
                eligible,
                following: true,
                follow_id: Some(row.get(0)),
                external_identity_id: Some(row.get(1)),
                provider_volume_id: Some(row.get(2)),
                provider_title,
                provider_issue_count,
                enabled: row.get(7),
                append_list_id: row.get(8),
                last_synced_at: row.get(9),
            }
        }
        None => {
            let only = if eligible { series.first() } else { None };
            let (provider_title, _, _, provider_issue_count) = match only {
                Some(s) => provider_fields(
                    s.provider_title.as_deref(),
                    s.provider_publisher.as_deref(),
                    s.provider_start_year,
                    s.provider_issue_count,
                ),
                None => (None, None, None, None),
            };
            ThreadReleaseFollow {
                thread_id,
                eligible,
                following: false,
                follow_id: None,
                external_identity_id: only.map(|s| s.external_identity_id),
                provider_volume_id: only.map(|s| s.provider_volume_id.clone()),
                provider_title,
                provider_issue_count,
                enabled: false,
                append_list_id: None,
                last_synced_at: None,
            }
        }
    })
}

#[utoipa::path(
    get,
    path = "/api/v2/threads/{thread_id}/release-follow",
    tag = "release-subscriptions",
    operation_id = "thread_release_follow_get",
    params(("thread_id" = i32, Path)),
    responses(
        (status = 200, description = "Follow state of the thread", body = ThreadReleaseFollow),
        (status = 404, description = "Thread not found")
    ),
    security(("HTTPBearer" = []))
)]
pub async fn get_thread_release_follow(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Path(thread_id): Path<i32>,
) -> Result<Json<ThreadReleaseFollow>, ApiError> {
    let conn = db::checkout(&state).await?;
    require_owned_thread(&conn, user.id(), thread_id).await?;
    Ok(Json(read_follow(&conn, thread_id).await?))
}

#[utoipa::path(
    put,
    path = "/api/v2/threads/{thread_id}/release-follow",
    tag = "release-subscriptions",
    operation_id = "thread_release_follow_put",
    params(("thread_id" = i32, Path)),
    responses(
        (status = 200, description = "Thread is followed", body = ThreadReleaseFollow),
        (status = 404, description = "Thread not found"),
        (status = 422, description = "Thread has no single confirmed ComicVine series")
    ),
    security(("HTTPBearer" = []))
)]
pub async fn follow_thread_releases(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Path(thread_id): Path<i32>,
) -> Result<Json<ThreadReleaseFollow>, ApiError> {
    let mut conn = db::checkout(&state).await?;
    let tx = conn
        .build_transaction()
        .start()
        .await
        .map_err(db::query_error)?;
    tx.query_opt(
        "SELECT id FROM threads WHERE id = $1 AND user_id = $2 FOR UPDATE",
        &[&thread_id, &user.id()],
    )
    .await
    .map_err(db::query_error)?
    .ok_or_else(|| not_found(format!("Thread {thread_id} not found")))?;
    let series = confirmed_series(&tx, thread_id).await?;
    let [only] = series.as_slice() else {
        return Err(unprocessable(if series.is_empty() {
            "Thread has no confirmed ComicVine series to follow".to_string()
        } else {
            format!(
                "Thread has {} confirmed ComicVine series; resolve the mapping before following",
                series.len()
            )
        }));
    };
    // Re-following keeps an existing Reading List link and sync stamp.
    tx.execute(
        "INSERT INTO thread_release_follows \
           (thread_id, external_identity_id, enabled, created_at, updated_at) \
         VALUES ($1, $2, TRUE, NOW(), NOW()) \
         ON CONFLICT (thread_id, external_identity_id) \
         DO UPDATE SET enabled = TRUE, updated_at = NOW()",
        &[&thread_id, &only.external_identity_id],
    )
    .await
    .map_err(db::query_error)?;
    let follow = read_follow(&tx, thread_id).await?;
    tx.commit().await.map_err(db::query_error)?;
    Ok(Json(follow))
}

#[utoipa::path(
    delete,
    path = "/api/v2/threads/{thread_id}/release-follow",
    tag = "release-subscriptions",
    operation_id = "thread_release_follow_delete",
    params(("thread_id" = i32, Path)),
    responses(
        (status = 204, description = "Thread is no longer followed"),
        (status = 404, description = "Thread not found")
    ),
    security(("HTTPBearer" = []))
)]
pub async fn unfollow_thread_releases(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Path(thread_id): Path<i32>,
) -> Result<StatusCode, ApiError> {
    let conn = db::checkout(&state).await?;
    require_owned_thread(&conn, user.id(), thread_id).await?;
    conn.execute(
        "DELETE FROM thread_release_follows WHERE thread_id = $1",
        &[&thread_id],
    )
    .await
    .map_err(db::query_error)?;
    Ok(StatusCode::NO_CONTENT)
}
