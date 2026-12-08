//! `POST /api/v2/comicvine/issues:import` (Python `import_comicvine_issue`).
//!
//! The handler creates one thread and issue by default. When the request names
//! a ComicVine volume that exactly one owned thread is confirmed to, the issue
//! joins that thread instead: it is seated in natural issue order, later
//! positions shift inside the deferred unique constraint, and the thread's
//! tracking counters and next unread issue are re-derived. Zero or several
//! matching threads keep the new-thread import rather than guessing (#6417).

use crate::{
    auth::AuthenticatedUser,
    comicvine_v2::{
        hydrate_confirmed_identity_if_configured, insert_into_reading_order, link_with_source,
        not_found, owned_reading_order, resolve_anchored_position, unprocessable,
        validation_failed, ImportIssueRequest, ImportIssueResponse,
    },
    db,
    thread_issues::{apply_tracking_state, natural_issue_order},
    ApiError, AppState,
};
use axum::{
    extract::{rejection::JsonRejection, State},
    http::StatusCode,
    Json,
};
use std::{
    collections::{BTreeMap, HashMap},
    sync::Arc,
    time::Instant,
};
use tokio_postgres::Transaction;

/// `POST /api/v2/comicvine/issues:import`.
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
    if request.comicvine_volume_id.is_some_and(|id| id <= 0) {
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

    let mut connection = db::checkout(&state).await?;
    let tx = connection.transaction().await.map_err(db::query_error)?;
    // Lock order: queue advisory lock first, then thread/issue row locks; it
    // also serializes the duplicate check and queue-position assignment.
    crate::queue::lock_queue(&tx, user.id()).await?;
    let external_id = request.comicvine_issue_id.to_string();
    if let Some(order_id) = request.reading_order_id {
        owned_reading_order(&tx, user.id(), order_id).await?;
    }
    let duplicate: Option<i32> = tx
        .query_opt(
            "SELECT i.id FROM external_identities e \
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
        .map(|row| row.get(0));
    if let Some(existing_issue_id) = duplicate {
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
                "message": message,
            }),
        });
    }

    let user_id = user.id();
    let issue_number = request
        .issue_number
        .as_deref()
        .filter(|number| !number.is_empty())
        .unwrap_or("1")
        .to_owned();
    let joined_thread_id = match request.comicvine_volume_id {
        Some(volume_id) => confirmed_thread_for_volume(&tx, user_id, volume_id).await?,
        None => None,
    };

    let (thread_id, issue_id, external_identity_id, expected, joined_existing) =
        if let Some(thread_id) = joined_thread_id {
            let joined = join_existing_thread(
                &tx,
                user_id,
                thread_id,
                &issue_number,
                request.comicvine_issue_id,
            )
            .await?;
            (
                thread_id,
                joined.issue_id,
                joined.external_identity_id,
                joined.external_id,
                true,
            )
        } else {
            let thread_id = create_thread_and_issue(&tx, user_id, title, &issue_number).await?;
            let (external_identity_id, expected) = link_with_source(
                &tx,
                thread_id.1,
                request.comicvine_issue_id,
                "user_confirmed",
            )
            .await?;
            if let Some(volume_id) = request.comicvine_volume_id {
                record_confirmed_series_mapping(&tx, thread_id.0, volume_id).await?;
            }
            (
                thread_id.0,
                thread_id.1,
                external_identity_id,
                expected,
                false,
            )
        };

    // Record the created/joined issue and re-evaluate dependency blocking for
    // the reader exactly as the issue write paths do.
    tx.execute(
        "INSERT INTO events (type, timestamp, thread_id) VALUES ('issues_created', NOW(), $1)",
        &[&thread_id],
    )
    .await
    .map_err(db::query_error)?;
    crate::issue_service::refresh_blocked_threads(&tx, user_id).await?;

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
        let existing_position = items
            .iter()
            .find(|row| row.get::<_, i32>(0) == thread_id)
            .map(|row| row.get::<_, i32>(1));
        let (position, total_items) = match (joined_existing, existing_position) {
            // A joined thread that already belongs to the order keeps its one
            // membership and position instead of being moved or re-inserted.
            (true, Some(position)) => (position, items.len() as i32),
            _ => {
                let mut positions = HashMap::new();
                for row in &items {
                    positions.insert(row.get::<_, i32>(0), row.get::<_, i32>(1));
                }
                let target = resolve_anchored_position(
                    &positions,
                    request.anchor_before_thread_id,
                    request.anchor_after_thread_id,
                    items.len(),
                );
                insert_into_reading_order(&tx, order_id, thread_id, target).await?;
                (target, items.len() as i32 + 1)
            }
        };
        response.reading_order_id = Some(order_id);
        response.position = Some(position);
        response.total_items = Some(total_items);
    }

    tx.commit().await.map_err(db::query_error)?;
    // One bounded, awaited provider fetch for this exact issue only. It runs
    // after the commit, outside any transaction or lock, and a failure never
    // undoes the import.
    drop(connection);
    response.metadata_hydration = hydrate_confirmed_identity_if_configured(
        &state,
        user_id,
        issue_id,
        Some(&expected),
        started,
        false,
    )
    .await;
    Ok((StatusCode::CREATED, Json(response)))
}

/// The one owned thread confirmed to `volume_id`, or `None` for zero/many.
async fn confirmed_thread_for_volume(
    tx: &Transaction<'_>,
    user_id: i32,
    volume_id: i32,
) -> Result<Option<i32>, ApiError> {
    let external_volume_id = volume_id.to_string();
    let rows = tx
        .query(
            "SELECT DISTINCT t.id FROM thread_external_series_mappings m \
             JOIN threads t ON t.id = m.thread_id \
             JOIN external_identities e ON e.id = m.external_identity_id \
             WHERE t.user_id = $1 AND m.status = 'confirmed' \
               AND e.entity_type = 'series' AND e.provider = 'comicvine' \
               AND e.external_id = $2 ORDER BY t.id",
            &[&user_id, &external_volume_id],
        )
        .await
        .map_err(db::query_error)?;
    Ok(if rows.len() == 1 {
        Some(rows[0].get(0))
    } else {
        None
    })
}

struct JoinedIssue {
    issue_id: i32,
    external_identity_id: i32,
    external_id: String,
}

/// Insert the issue into the locked joined thread at its natural position.
///
/// Later positions are rewritten in the same transaction, and the thread's
/// counters and next unread issue are re-derived with the canonical helper.
async fn join_existing_thread(
    tx: &Transaction<'_>,
    user_id: i32,
    thread_id: i32,
    issue_number: &str,
    comicvine_issue_id: i32,
) -> Result<JoinedIssue, ApiError> {
    let thread_row = tx
        .query_opt(
            "SELECT title FROM threads WHERE id = $1 AND user_id = $2 FOR UPDATE",
            &[&thread_id, &user_id],
        )
        .await
        .map_err(db::query_error)?
        .ok_or_else(|| not_found(format!("Thread {thread_id} not found")))?;
    let thread_title: String = thread_row.get(0);

    let existing_issue_id: Option<i32> = tx
        .query_opt(
            "SELECT id FROM issues WHERE thread_id = $1 AND issue_number = $2 LIMIT 1",
            &[&thread_id, &issue_number],
        )
        .await
        .map_err(db::query_error)?
        .map(|row| row.get(0));
    if let Some(existing_issue_id) = existing_issue_id {
        return Err(ApiError::StructuredDetail {
            status: StatusCode::CONFLICT,
            message: format!(
                "Issue number '{}' already exists in thread {}",
                issue_number, thread_id
            ),
            detail: serde_json::json!({
                "code": "issue_number_conflict",
                "thread_id": thread_id,
                "thread_title": thread_title,
                "issue_number": issue_number,
                "existing_issue_id": existing_issue_id,
            }),
        });
    }

    let existing = tx
        .query(
            "SELECT id, issue_number, position FROM issues \
             WHERE thread_id = $1 ORDER BY position, id FOR UPDATE",
            &[&thread_id],
        )
        .await
        .map_err(db::query_error)?;
    let existing_numbers: Vec<String> = existing.iter().map(|row| row.get(1)).collect();
    let position = match natural_issue_order(&existing_numbers, &[issue_number.to_owned()]) {
        Some(order) => {
            let target: BTreeMap<&str, i32> = order
                .iter()
                .enumerate()
                .map(|(index, number)| (number.as_str(), index as i32 + 1))
                .collect();
            let target_pos = target[issue_number];
            let mut ids = Vec::new();
            let mut positions = Vec::new();
            for row in &existing {
                let id: i32 = row.get(0);
                let number: String = row.get(1);
                let current: i32 = row.get(2);
                if let Some(&wanted) = target.get(number.as_str()) {
                    if wanted != current {
                        ids.push(id);
                        positions.push(wanted);
                    }
                }
            }
            if !ids.is_empty() {
                tx.execute("SET CONSTRAINTS uq_issue_thread_position DEFERRED", &[])
                    .await
                    .map_err(db::query_error)?;
                tx.execute(
                    "UPDATE issues SET position = moved.position \
                     FROM unnest($2::int[], $3::int[]) AS moved(id, position) \
                     WHERE issues.id = moved.id AND issues.thread_id = $1",
                    &[&thread_id, &ids, &positions],
                )
                .await
                .map_err(db::query_error)?;
            }
            target_pos
        }
        // Reader-authored/nonmonotonic order: append without re-sorting it.
        None => {
            existing
                .iter()
                .map(|row| row.get::<_, i32>(2))
                .max()
                .unwrap_or(0)
                + 1
        }
    };

    let issue_id: i32 = tx
        .query_one(
            "INSERT INTO issues (thread_id, issue_number, position, status, created_at) \
             VALUES ($1, $2, $3, 'unread', now()) RETURNING id",
            &[&thread_id, &issue_number, &position],
        )
        .await
        .map_err(db::query_error)?
        .get(0);
    let (external_identity_id, expected) =
        link_with_source(tx, issue_id, comicvine_issue_id, "user_confirmed").await?;
    apply_tracking_state(tx, thread_id).await?;
    // The canonical helper leaves lifecycle status to its caller: an unread
    // issue just joined into a completed series reactivates it (never an
    // excluded thread) so it returns to the queue.
    tx.execute(
        "UPDATE threads SET status = CASE WHEN status = 'excluded' THEN status ELSE 'active' END \
         WHERE id = $1",
        &[&thread_id],
    )
    .await
    .map_err(db::query_error)?;
    Ok(JoinedIssue {
        issue_id,
        external_identity_id,
        external_id: expected,
    })
}

/// Create a new thread and its first issue at queue position `MAX + 1`.
async fn create_thread_and_issue(
    tx: &Transaction<'_>,
    user_id: i32,
    title: &str,
    issue_number: &str,
) -> Result<(i32, i32), ApiError> {
    let next_position: i32 = tx
        .query_one(
            "SELECT COALESCE(MAX(queue_position), 0) + 1 FROM threads WHERE user_id = $1",
            &[&user_id],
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
            &[&title, &next_position, &user_id],
        )
        .await
        .map_err(db::query_error)?
        .get(0);
    let issue_id: i32 = tx
        .query_one(
            "INSERT INTO issues (thread_id, issue_number, position, status, created_at) \
             VALUES ($1, $2, 1, 'unread', now()) RETURNING id",
            &[&thread_id, &issue_number],
        )
        .await
        .map_err(db::query_error)?
        .get(0);
    Ok((thread_id, issue_id))
}

/// Record the confirmed series mapping, mirroring series import so the next
/// issue of this volume joins the same thread.
async fn record_confirmed_series_mapping(
    tx: &Transaction<'_>,
    thread_id: i32,
    volume_id: i32,
) -> Result<(), ApiError> {
    let external_volume_id = volume_id.to_string();
    let series_identity_id: i32 = tx
        .query_one(
            "INSERT INTO external_identities \
                (provider, entity_type, external_id, external_url, metadata_json, created_at, updated_at) \
             VALUES ('comicvine', 'series', $1, $2, '{}'::json, now(), now()) \
             ON CONFLICT ON CONSTRAINT uq_external_identity_provider_entity \
             DO UPDATE SET external_url = EXCLUDED.external_url \
             RETURNING id",
            &[
                &external_volume_id,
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
