//! Single-issue ComicVine import (chunk D) and its volume-qualified join.
//!
//! `POST /api/v2/comicvine/issues:import` creates a thread for one provider
//! issue. When the request also names the ComicVine series (`4050-<id>` or a
//! bare id) and exactly one owned thread already has a confirmed
//! `thread_external_series_mappings` row for that volume, the issue joins that
//! thread instead of creating a second, near-duplicate series: it is seated in
//! natural issue order, the thread's tracking counters and next unread issue
//! are re-derived, and the Queue slot stays valid. Series adopted before
//! mappings existed are recognized by their dialog/CBL title instead of
//! creating another duplicate; several matching threads answer a structured
//! conflict that names them. An occupied issue number answers a structured 409
//! instead of a bare constraint failure, and a newly created or adopted thread
//! records the confirmed series mapping so the next issue of the same volume
//! joins it (mirroring series import).

use super::{
    de_lax_i32, de_lax_opt_i32, hydrate_confirmed_identity_if_configured,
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
pub async fn import_issue(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    request: Result<Json<ImportIssueRequest>, JsonRejection>,
) -> Result<(StatusCode, Json<ImportIssueResponse>), ApiError> {
    let started = Instant::now();
    let Json(request) = request.map_err(|_| validation_failed())?;
    // Python `title: Field(min_length=1, max_length=200)` bounds the raw
    // string; the service then stores `title.strip()` (possibly empty).
    let title = request.title.trim();
    if request.title.is_empty() || request.title.chars().count() > 200 {
        return Err(unprocessable("Invalid title"));
    }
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

    // Join an existing owned thread for this series instead of silently
    // creating a near-duplicate. A confirmed ComicVine volume mapping is the
    // strongest signal; the dialog title (and its CBL-prefixed variant) covers
    // series adopted before mappings were recorded. Several matches are
    // ambiguous: name them instead of guessing or creating another thread.
    let volume_external_id = request
        .comicvine_volume_id
        .map(|volume_id| volume_id.to_string());
    let title_variants = series_title_variants(title);
    let existing_series: Vec<(i32, String)> = tx
        .query(
            "SELECT t.id, t.title FROM threads t \
             WHERE t.user_id = $1 \
               AND ( \
                 ($2::text IS NOT NULL AND EXISTS ( \
                    SELECT 1 FROM thread_external_series_mappings m \
                    JOIN external_identities e ON e.id = m.external_identity_id \
                    WHERE m.thread_id = t.id AND m.status = 'confirmed' \
                      AND e.provider = 'comicvine' AND e.entity_type = 'series' \
                      AND e.external_id = $2)) \
                 OR (lower(btrim(t.title)) = ANY($3::text[]) AND NOT EXISTS ( \
                    SELECT 1 FROM thread_external_series_mappings m \
                    JOIN external_identities e ON e.id = m.external_identity_id \
                    WHERE m.thread_id = t.id AND m.status = 'confirmed' \
                      AND e.provider = 'comicvine' AND e.entity_type = 'series')) \
               ) \
             ORDER BY t.id LIMIT 6",
            &[&user.id(), &volume_external_id, &title_variants],
        )
        .await
        .map_err(db::query_error)?
        .iter()
        .map(|row| (row.get::<_, i32>(0), row.get::<_, String>(1)))
        .collect();
    if existing_series.len() > 1 {
        let threads: Vec<Value> = existing_series
            .iter()
            .map(|(thread_id, thread_title)| {
                serde_json::json!({
                    "thread_id": thread_id,
                    "thread_title": thread_title,
                })
            })
            .collect();
        let names = existing_series
            .iter()
            .map(|(_, thread_title)| format!("\"{thread_title}\""))
            .collect::<Vec<_>>()
            .join(", ");
        let message = format!(
            "This series already exists as {names}. Open an existing series instead of adding a duplicate."
        );
        let (thread_id, thread_title) = &existing_series[0];
        return Err(ApiError::StructuredDetail {
            status: StatusCode::CONFLICT,
            message: message.clone(),
            detail: serde_json::json!({
                "code": "existing_series_conflict",
                "thread_id": thread_id,
                "thread_title": thread_title,
                "threads": threads,
                "message": message,
            }),
        });
    }
    let joined_thread_id = existing_series.first().map(|(thread_id, _)| *thread_id);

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
        // A title-matched thread is now confirmed to this volume too, so the
        // next issue joins it without relying on the title heuristics again.
        if let Some(volume_id) = request.comicvine_volume_id {
            record_series_mapping(&tx, thread_id, volume_id).await?;
        }
        // Hydration for the exact imported issue runs after the commit below.
        let (external_identity_id, expected) =
            link_with_source(&tx, issue_id, request.comicvine_issue_id, "user_confirmed").await?;
        settle_thread_after_issue_insert(&tx, user.id(), thread_id).await?;
        (thread_id, issue_id, external_identity_id, expected)
    } else {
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

/// Owned thread titles that can represent the dialog's `title`: the plain
/// series title and the `CBL: ` prefix used by CBL-adopted series threads.
fn series_title_variants(title: &str) -> Vec<String> {
    let trimmed = title.trim();
    if trimmed.is_empty() {
        // A whitespace-only title is stored as "" for Python parity; it names
        // no series and must not make unrelated empty-title threads collide.
        return Vec::new();
    }
    let mut variants = vec![trimmed.to_lowercase()];
    if trimmed
        .get(..4)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("cbl:"))
    {
        let bare = trimmed[4..].trim();
        if !bare.is_empty() {
            variants.push(bare.to_lowercase());
        }
    } else {
        variants.push(format!("cbl: {}", trimmed.to_lowercase()));
    }
    variants.sort();
    variants.dedup();
    variants
}

/// Record a confirmed ComicVine series mapping for a newly imported issue
/// thread, mirroring series import, so the next issue of the same volume joins
/// it instead of creating another near-duplicate series.
async fn record_series_mapping(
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
