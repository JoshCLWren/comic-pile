//! Single-issue ComicVine import (chunk D) and its volume-qualified join.
//!
//! `POST /api/v2/comicvine/issues:import` creates a thread for one provider
//! issue. When the request also names the ComicVine series (`4050-<id>` or a
//! bare id) and exactly one owned thread already has a confirmed
//! `thread_external_series_mappings` row for that volume, the issue joins that
//! thread instead of creating a second, near-duplicate series: it is seated in
//! natural issue order, the thread's tracking counters and next unread issue
//! are re-derived, and the Queue slot stays valid. An occupied issue number
//! answers a structured 409 instead of a bare constraint failure, and a
//! newly created thread records the confirmed series mapping so the next issue
//! of the same volume joins it (mirroring series import).

use super::{
    confirmed_series_threads, de_lax_i32, de_lax_opt_i32, hydrate_confirmed_identity_if_configured,
    insert_into_reading_order, link_with_source, not_found, owned_reading_order,
    resolve_anchored_position, unprocessable, validation_failed,
};
use crate::{
    auth::AuthenticatedUser,
    comicvine_provider::MetadataHydration,
    db,
    thread_issues::{insert_issue_in_natural_order, settle_thread_after_issue_insert},
    ApiError, AppState,
};
use axum::{
    extract::{rejection::JsonRejection, State},
    http::StatusCode,
    Json,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{collections::HashMap, sync::Arc, time::Instant};
use tokio_postgres::Transaction;
/// Python `ImportIssueRequest`: `title` 1-200 characters (stored stripped),
/// `comicvine_issue_id > 0`, `issue_number` at most 50 characters, and the
/// optional reading-order ids `> 0`.
#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct ImportIssueRequest {
    pub title: String,
    #[serde(deserialize_with = "de_lax_i32")]
    pub comicvine_issue_id: i32,
    #[serde(default)]
    pub issue_number: Option<String>,
    /// ComicVine series reference (`4050-<id>` or a bare id). When it names
    /// exactly one owned thread's confirmed series mapping, the issue joins
    /// that thread instead of creating a duplicate series.
    #[serde(default, deserialize_with = "de_opt_volume_id")]
    pub comicvine_volume_id: Option<i32>,
    #[serde(default, deserialize_with = "de_lax_opt_i32")]
    pub reading_order_id: Option<i32>,
    #[serde(default, deserialize_with = "de_lax_opt_i32")]
    pub anchor_before_thread_id: Option<i32>,
    #[serde(default, deserialize_with = "de_lax_opt_i32")]
    pub anchor_after_thread_id: Option<i32>,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct ImportIssueResponse {
    pub thread_id: i32,
    pub issue_id: i32,
    pub external_identity_id: i32,
    pub reading_order_id: Option<i32>,
    pub position: Option<i32>,
    pub total_items: Option<i32>,
    /// Truthful result of the synchronous metadata hydration attempted for the
    /// exact imported issue after it commits (#5840). Omitted when no attempt was
    /// made, which keeps the response contract unchanged for callers without it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub metadata_hydration: Option<MetadataHydration>,
}

/// The bare series name with any legacy adoption prefix (`CBL:`) stripped.
/// Titles are stored and displayed without an import-source marker (#7202);
/// the strip is for legacy compatibility only — it never adds a prefix.
fn bare_title(title: &str) -> &str {
    let mut base = title.trim();
    while let Some(rest) = base.strip_prefix("CBL:") {
        base = rest.trim_start();
    }
    base
}

/// Preserve raw title bounds and legacy whitespace-only input, but do not
/// let removing a legacy import marker turn a nonempty title into a blank.
fn import_title(raw: &str) -> Option<&str> {
    if raw.is_empty() || raw.chars().count() > 200 {
        return None;
    }

    let title = raw.trim();
    let bare = bare_title(title);
    (title.is_empty() || !bare.is_empty()).then_some(bare)
}

/// Normalize an optional ComicVine series reference to the bare volume id:
/// `"4050-<id>"`, a bare numeric string and a JSON integer are equivalent.
fn de_opt_volume_id<'de, D>(deserializer: D) -> Result<Option<i32>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = Value::deserialize(deserializer)?;
    if value.is_null() {
        return Ok(None);
    }
    let parsed = match &value {
        Value::String(text) => {
            let trimmed = text.trim();
            let raw = trimmed.strip_prefix("4050-").unwrap_or(trimmed);
            if raw.is_empty() || !raw.bytes().all(|byte| byte.is_ascii_digit()) {
                return Err(serde::de::Error::custom("invalid comicvine_volume_id"));
            }
            raw.parse::<i128>().ok()
        }
        other => crate::bug_reports::pydantic_lax_int(other),
    }
    .and_then(|volume_id| i32::try_from(volume_id).ok())
    .ok_or_else(|| serde::de::Error::custom("invalid comicvine_volume_id"))?;
    Ok(Some(parsed))
}

/// `POST /api/v2/comicvine/issues:import` (Python `import_comicvine_issue`).
#[utoipa::path(
    post,
    path = "/api/v2/comicvine/issues:import",
    request_body = ImportIssueRequest,
    tag = "comicvine-v2",
    responses(
        (status = 201, description = "Imported thread, issue and identity", body = ImportIssueResponse),
        (status = 401, description = "Invalid or revoked access token"),
        (status = 403, description = "CSRF validation failed"),
        (status = 404, description = "Reading order not found"),
        (status = 409, description = "ComicVine issue already exists for this reader"),
        (status = 422, description = "Validation failed"),
    ),
    security(("HTTPBearer" = []))
)]
pub async fn import_issue(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    request: Result<Json<ImportIssueRequest>, JsonRejection>,
) -> Result<(StatusCode, Json<ImportIssueResponse>), ApiError> {
    let started = Instant::now();
    let Json(request) = request.map_err(|_| validation_failed())?;
    let title = import_title(&request.title).ok_or_else(|| unprocessable("Invalid title"))?;
    if request.comicvine_issue_id <= 0 {
        return Err(unprocessable("Invalid comicvine_issue_id"));
    }
    if request
        .issue_number
        .as_deref()
        .is_some_and(|n| n.chars().count() > 50)
    {
        return Err(unprocessable("Invalid issue number"));
    }
    if request
        .comicvine_volume_id
        .is_some_and(|volume_id| volume_id <= 0)
    {
        return Err(unprocessable("Invalid comicvine_volume_id"));
    }
    for id in [
        request.reading_order_id,
        request.anchor_before_thread_id,
        request.anchor_after_thread_id,
    ]
    .into_iter()
    .flatten()
    {
        if id <= 0 {
            return Err(unprocessable("Invalid reading order anchor"));
        }
    }
    // Python `request.issue_number or "1"`: empty is "1" too (#4636390879).
    let issue_number = request
        .issue_number
        .as_deref()
        .filter(|number| !number.is_empty())
        .unwrap_or("1")
        .to_owned();

    let mut connection = db::checkout(&state).await?;
    let tx = connection.transaction().await.map_err(db::query_error)?;
    // Lock order: queue advisory lock first, then thread/issue row locks; it
    // also serializes the duplicate check and queue-position assignment.
    crate::queue::lock_queue(&tx, user.id()).await?;
    let external_id = request.comicvine_issue_id.to_string();
    if let Some(order_id) = request.reading_order_id {
        owned_reading_order(&tx, user.id(), order_id).await?;
    }
    let duplicate: Option<(i32, i32, String)> = tx
        .query_opt(
            "SELECT i.id, t.id, t.title FROM external_identities e \
             JOIN issue_external_identity_mappings m ON m.external_identity_id = e.id \
             JOIN issues i ON i.id = m.issue_id \
             JOIN threads t ON t.id = i.thread_id \
             WHERE e.provider = 'comicvine' AND e.entity_type = 'issue' \
               AND e.external_id = $1 AND m.status = 'confirmed' AND t.user_id = $2 \
             ORDER BY (i.status = 'read') DESC, i.read_at ASC NULLS LAST, i.id \
             LIMIT 1",
            &[&external_id, &user.id()],
        )
        .await
        .map_err(db::query_error)?
        .map(|row| {
            (
                row.get::<_, i32>(0),
                row.get::<_, i32>(1),
                row.get::<_, String>(2),
            )
        });
    if let Some((existing_issue_id, thread_id, thread_title)) = duplicate {
        let message = format!(
            "ComicVine issue {} already exists as issue {}",
            request.comicvine_issue_id, existing_issue_id
        );
        return Err(ApiError::StructuredDetail {
            status: StatusCode::CONFLICT,
            message: message.clone(),
            detail: serde_json::json!({
                "code": "duplicate_physical_issue",
                "comicvine_issue_id": request.comicvine_issue_id,
                "existing_issue_id": existing_issue_id,
                "thread_id": thread_id,
                "thread_title": thread_title,
                "message": message,
            }),
        });
    }

    // A confirmed series mapping joins exactly one owned thread. Multiple
    // matches are ambiguous for a fresh placement, but if any already owns
    // this issue number we must surface that conflict instead of creating a
    // duplicate series thread (#6491).
    let joined_thread_id = match request.comicvine_volume_id {
        Some(volume_id) => {
            let matching = confirmed_series_threads(&tx, user.id(), volume_id).await?;
            match matching.len() {
                1 => Some(matching[0]),
                // Several owned threads claim this series. A fresh placement is
                // ambiguous, but an occupied issue number in one of them is a
                // conflict we must surface instead of creating another
                // duplicate (#6491). One set-based lookup avoids SQL per row.
                count if count > 1 => tx
                    .query_opt(
                        "SELECT thread_id FROM issues \
                         WHERE thread_id = ANY($1) AND issue_number = $2 \
                         ORDER BY thread_id LIMIT 1",
                        &[&matching, &issue_number],
                    )
                    .await
                    .map_err(db::query_error)?
                    .map(|row| row.get::<_, i32>(0)),
                _ => None,
            }
        }
        None => None,
    };

    let (thread_id, issue_id, external_identity_id, expected) = if let Some(thread_id) =
        joined_thread_id
    {
        let thread_title: String = tx
            .query_opt(
                "SELECT title FROM threads WHERE id = $1 AND user_id = $2 FOR UPDATE",
                &[&thread_id, &user.id()],
            )
            .await
            .map_err(db::query_error)?
            .ok_or_else(|| not_found(format!("Thread {thread_id} not found")))?
            .get(0);
        // The number is unique per thread; report the existing identity
        // instead of letting the insert fail with a bare constraint error.
        if let Some(existing_issue_id) = tx
            .query_opt(
                "SELECT id FROM issues WHERE thread_id = $1 AND issue_number = $2 \
                 ORDER BY id LIMIT 1",
                &[&thread_id, &issue_number],
            )
            .await
            .map_err(db::query_error)?
            .map(|row| row.get::<_, i32>(0))
        {
            let message =
                format!("Issue number {issue_number} already exists in thread {thread_id}");
            return Err(ApiError::structured(
                StatusCode::CONFLICT,
                serde_json::json!({
                    "code": "issue_number_conflict",
                    "thread_id": thread_id,
                    "thread_title": thread_title,
                    "issue_number": issue_number,
                    "existing_issue_id": existing_issue_id,
                    "message": message,
                }),
            ));
        }
        let issue_id = insert_issue_in_natural_order(&tx, thread_id, &issue_number).await?;
        // Hydration for the exact imported issue runs after the commit below.
        let (external_identity_id, expected) =
            link_with_source(&tx, issue_id, request.comicvine_issue_id, "user_confirmed").await?;
        settle_thread_after_issue_insert(&tx, user.id(), thread_id).await?;
        (thread_id, issue_id, external_identity_id, expected)
    } else {
        // No unique series mapping to join. Refuse to create a duplicate
        // thread when this user already owns the same issue in a same-titled
        // thread (CBL Add silently duplicated existing series; #6491).
        let title_conflict = if title.is_empty() {
            None
        } else {
            // Legacy compatibility only (#7202): a requested `CBL:` title
            // matches a bare stored title, and a bare requested title matches
            // a legacy prefixed stored title. The prefix is stripped, never
            // added, so no new thread name gains an import marker.
            tx.query_opt(
                "SELECT t.id, t.title, i.id FROM threads t \
                 JOIN issues i ON i.thread_id = t.id \
                 WHERE t.user_id = $1 AND i.issue_number = $2 \
                   AND (lower(t.title) = lower($3) OR lower($3) = lower('CBL: ' || t.title) OR lower(t.title) = lower('CBL: ' || $3)) \
                 ORDER BY t.id LIMIT 1",
                &[&user.id(), &issue_number, &title],
            )
            .await
            .map_err(db::query_error)?
            .map(|row| {
                (
                    row.get::<_, i32>(0),
                    row.get::<_, String>(1),
                    row.get::<_, i32>(2),
                )
            })
        };
        if let Some((existing_thread_id, existing_thread_title, existing_issue_id)) = title_conflict
        {
            let message = format!(
                "Issue number {issue_number} already exists in thread {existing_thread_id}"
            );
            return Err(ApiError::structured(
                StatusCode::CONFLICT,
                serde_json::json!({
                    "code": "issue_number_conflict",
                    "thread_id": existing_thread_id,
                    "thread_title": existing_thread_title,
                    "issue_number": issue_number,
                    "existing_issue_id": existing_issue_id,
                    "message": message,
                }),
            ));
        }
        let next_position: i32 = tx
            .query_one(
                "SELECT COALESCE(MAX(queue_position), 0) + 1 FROM threads WHERE user_id = $1",
                &[&user.id()],
            )
            .await
            .map_err(db::query_error)?
            .get(0);
        let thread_id: i32 = tx
            .query_one(
                "INSERT INTO threads \
                    (title, issues_remaining, total_issues, queue_position, status, \
                     user_id, created_at, is_test, is_blocked) \
                 VALUES ($1, 1, 1, $2, 'active', $3, now(), false, false) \
                 RETURNING id",
                &[&title, &next_position, &user.id()],
            )
            .await
            .map_err(db::query_error)?
            .get(0);
        let issue_id: i32 = tx
            .query_one(
                "INSERT INTO issues \
                    (thread_id, issue_number, position, status, created_at) \
                 VALUES ($1, $2, 1, 'unread', now()) RETURNING id",
                &[&thread_id, &issue_number],
            )
            .await
            .map_err(db::query_error)?
            .get(0);
        // Mirror series import: the next issue of this volume joins this
        // thread instead of creating another near-duplicate series.
        if let Some(volume_id) = request.comicvine_volume_id {
            record_series_mapping(&tx, thread_id, volume_id).await?;
        }
        // Hydration for the exact imported issue runs after the commit below.
        let (external_identity_id, expected) =
            link_with_source(&tx, issue_id, request.comicvine_issue_id, "user_confirmed").await?;
        (thread_id, issue_id, external_identity_id, expected)
    };
    let mut response = ImportIssueResponse {
        thread_id,
        issue_id,
        external_identity_id,
        reading_order_id: None,
        position: None,
        total_items: None,
        metadata_hydration: None,
    };
    if let Some(order_id) = request.reading_order_id {
        let items = tx
            .query(
                "SELECT thread_id, position FROM reading_order_items \
                 WHERE reading_order_id = $1 ORDER BY position, id",
                &[&order_id],
            )
            .await
            .map_err(db::query_error)?;
        let mut positions = HashMap::new();
        for row in &items {
            positions.insert(row.get::<_, i32>(0), row.get::<_, i32>(1));
        }
        let already_member = positions.contains_key(&thread_id);
        let target = resolve_anchored_position(
            &positions,
            request.anchor_before_thread_id,
            request.anchor_after_thread_id,
            items.len(),
        );
        // Appending resolves to one past the end; an existing member already
        // occupies a slot, so its move target cannot exceed the item count.
        let target = if already_member {
            target.min(items.len() as i32)
        } else {
            target
        };
        insert_into_reading_order(&tx, order_id, thread_id, target).await?;
        // Count after the write: a joined thread already in the order is
        // moved, not duplicated.
        let total: i64 = tx
            .query_one(
                "SELECT count(*) FROM reading_order_items WHERE reading_order_id = $1",
                &[&order_id],
            )
            .await
            .map_err(db::query_error)?
            .get(0);
        response.reading_order_id = Some(order_id);
        response.position = Some(target);
        response.total_items = Some(total as i32);
    }
    tx.commit().await.map_err(db::query_error)?;
    // One bounded, awaited provider fetch for this exact issue only. It runs
    // after the commit, outside any transaction or lock, and a failure never
    // undoes the import. (Series import deliberately does not fan out.)
    drop(connection);
    // `None` means no credential, so no attempt was made: keep the original
    // wire shape instead of inventing a `provider_not_configured` result.
    response.metadata_hydration = hydrate_confirmed_identity_if_configured(
        &state,
        user.id(),
        issue_id,
        Some(&expected),
        started,
        false,
    )
    .await;
    Ok((StatusCode::CREATED, Json(response)))
}

/// Record a confirmed ComicVine series mapping for a newly imported issue
/// thread, mirroring series import, so the next issue of the same volume joins
/// it instead of creating another near-duplicate series.
pub(crate) async fn record_series_mapping(
    tx: &Transaction<'_>,
    thread_id: i32,
    volume_id: i32,
) -> Result<(), ApiError> {
    let series_identity_id: i32 = tx
        .query_one(
            "INSERT INTO external_identities \
                (provider, entity_type, external_id, external_url, metadata_json, created_at, updated_at) \
             VALUES ('comicvine', 'series', $1, $2, '{}'::json, now(), now()) \
             ON CONFLICT ON CONSTRAINT uq_external_identity_provider_entity \
             DO UPDATE SET external_url = EXCLUDED.external_url \
             RETURNING id",
            &[
                &volume_id.to_string(),
                &format!("https://comicvine.gamespot.com/volume/4050-{volume_id}/"),
            ],
        )
        .await
        .map_err(db::query_error)?
        .get(0);
    tx.execute(
        "INSERT INTO thread_external_series_mappings \
            (thread_id, external_identity_id, status, evidence_source, confidence, \
             created_at, updated_at) \
         VALUES ($1, $2, 'confirmed', 'comicvine_issue_import', 1.0, now(), now()) \
         ON CONFLICT ON CONSTRAINT uq_thread_external_series_mapping \
         DO UPDATE SET status = 'confirmed', evidence_source = EXCLUDED.evidence_source, \
                       confidence = 1.0, updated_at = now()",
        &[&thread_id, &series_identity_id],
    )
    .await
    .map_err(db::query_error)?;
    Ok(())
}
