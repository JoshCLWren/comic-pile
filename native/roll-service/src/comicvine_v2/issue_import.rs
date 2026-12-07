//! Series-joining branch of the single-issue Comic Vine import (#6336).
//!
//! When the caller knows the Comic Vine volume identity, an import joins the
//! reader's existing confirmed thread for that volume instead of creating a
//! second thread with the same title. The queue advisory lock is held by the
//! caller, so the issue-number check below cannot race another import.

use axum::http::StatusCode;
use std::collections::HashMap;
use tokio_postgres::Transaction;

use super::{insert_into_reading_order, link_with_source, resolve_anchored_position};
use crate::{
    db,
    thread_issues::{apply_tracking_state, natural_issue_order},
    ApiError,
};

/// Rows written for one imported issue.
pub(super) struct ImportedIssue {
    pub thread_id: i32,
    pub issue_id: i32,
    pub external_identity_id: i32,
    /// External ComicVine issue id actually written, for the hydration guard.
    pub expected: String,
}

/// Placement of the imported thread inside a reading order.
pub(super) struct ReadingOrderPlacement {
    pub position: i32,
    pub total_items: i32,
}

/// Normalize a Comic Vine volume identity to the bare numeric id used by
/// series imports and thread series mappings (`4050-123` -> `123`).
pub(super) fn normalize_volume_identity(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let numeric = trimmed.rsplit('-').next().unwrap_or(trimmed);
    if !numeric.is_empty() && numeric.chars().all(|c| c.is_ascii_digit()) {
        Some(numeric.to_string())
    } else {
        None
    }
}

/// Insert one issue into an existing thread in natural issue order, shifting
/// later positions inside the deferred unique constraint.
async fn insert_issue_into_thread(
    tx: &Transaction<'_>,
    thread_id: i32,
    issue_number: &str,
) -> Result<i32, ApiError> {
    let rows = tx
        .query(
            "SELECT id, issue_number, position FROM issues \
             WHERE thread_id = $1 ORDER BY position, id FOR UPDATE",
            &[&thread_id],
        )
        .await
        .map_err(db::query_error)?;
    let existing_numbers: Vec<String> = rows.iter().map(|row| row.get(1)).collect();
    let max_position = rows
        .iter()
        .map(|row| row.get::<_, i32>(2))
        .max()
        .unwrap_or(0);
    let target = natural_issue_order(&existing_numbers, &[issue_number.to_owned()])
        .and_then(|order| order.iter().position(|number| number == issue_number))
        .map(|index| index as i32 + 1)
        .unwrap_or(max_position + 1);
    if target <= max_position {
        tx.execute("SET CONSTRAINTS uq_issue_thread_position DEFERRED", &[])
            .await
            .map_err(db::query_error)?;
        tx.execute(
            "UPDATE issues SET position = position + 1 \
             WHERE thread_id = $1 AND position >= $2",
            &[&thread_id, &target],
        )
        .await
        .map_err(db::query_error)?;
    }
    let row = tx
        .query_one(
            "INSERT INTO issues (thread_id, issue_number, position, status, created_at) \
             VALUES ($1, $2, $3, 'unread', now()) RETURNING id",
            &[&thread_id, &issue_number, &target],
        )
        .await
        .map_err(db::query_error)?;
    Ok(row.get(0))
}

/// Record the imported issue's volume as a confirmed series identity on its
/// thread so later imports of the same series join it instead of creating a
/// second thread with the same title.
async fn ensure_thread_series_mapping(
    tx: &Transaction<'_>,
    thread_id: i32,
    volume_identity: &str,
) -> Result<(), ApiError> {
    let identity_id: i32 = tx
        .query_one(
            "INSERT INTO external_identities \
                (provider, entity_type, external_id, external_url, metadata_json, created_at, updated_at) \
             VALUES ('comicvine', 'series', $1, $2, '{}'::json, now(), now()) \
             ON CONFLICT ON CONSTRAINT uq_external_identity_provider_entity \
             DO UPDATE SET updated_at = now() \
             RETURNING id",
            &[
                &volume_identity,
                &format!("https://comicvine.gamespot.com/volume/4050-{volume_identity}/"),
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
        &[&thread_id, &identity_id],
    )
    .await
    .map_err(db::query_error)?;
    Ok(())
}

/// Join an owned series thread for `volume_identity`, or create a new thread.
///
/// The caller holds the queue advisory lock, which serializes this lookup with
/// every other queue writer, so the checked issue number cannot be inserted
/// twice.
pub(super) async fn import_into_thread_or_create(
    tx: &Transaction<'_>,
    user_id: i32,
    title: &str,
    issue_number: &str,
    comicvine_issue_id: i32,
    volume_identity: Option<&str>,
) -> Result<ImportedIssue, ApiError> {
    let reused_thread = if let Some(volume) = volume_identity {
        let prefixed = format!("4050-{volume}");
        tx.query_opt(
            "SELECT t.id, t.title, t.status, t.queue_position \
             FROM thread_external_series_mappings m \
             JOIN threads t ON t.id = m.thread_id \
             JOIN external_identities e ON e.id = m.external_identity_id \
             WHERE t.user_id = $1 AND m.status = 'confirmed' \
               AND e.entity_type = 'series' AND e.provider = 'comicvine' \
               AND e.external_id IN ($2, $3) \
             ORDER BY m.id LIMIT 1 FOR UPDATE OF t",
            &[&user_id, &volume, &prefixed],
        )
        .await
        .map_err(db::query_error)?
    } else {
        None
    };

    let (thread_id, issue_id, external_identity_id, expected) = if let Some(row) = reused_thread {
        let thread_id: i32 = row.get(0);
        let thread_title: String = row.get(1);
        let status: String = row.get(2);
        let queue_position: i32 = row.get(3);
        if let Some(existing) = tx
            .query_opt(
                "SELECT id FROM issues WHERE thread_id = $1 AND issue_number = $2 \
                 ORDER BY id LIMIT 1",
                &[&thread_id, &issue_number],
            )
            .await
            .map_err(db::query_error)?
        {
            let existing_issue_id: i32 = existing.get(0);
            let message = format!("Issue #{issue_number} already exists in \"{thread_title}\"");
            return Err(ApiError::StructuredDetail {
                status: StatusCode::CONFLICT,
                message: message.clone(),
                detail: serde_json::json!({
                    "code": "issue_number_conflict",
                    "thread_id": thread_id,
                    "thread_title": thread_title,
                    "issue_number": issue_number,
                    "existing_issue_id": existing_issue_id,
                    "message": message,
                }),
            });
        }
        let issue_id = insert_issue_into_thread(tx, thread_id, issue_number).await?;
        // Hydration for the exact imported issue runs after the caller commits.
        let (external_identity_id, expected) =
            link_with_source(tx, issue_id, comicvine_issue_id, "user_confirmed").await?;
        let tracking = apply_tracking_state(tx, thread_id).await?;
        if tracking.next_unread.is_some() {
            if status == "completed" {
                // Reopen at the queue front, like the shared issue-create path.
                tx.execute(
                    "UPDATE threads SET queue_position = queue_position + 1 \
                     WHERE user_id = $1 AND status = 'active'",
                    &[&user_id],
                )
                .await
                .map_err(db::query_error)?;
                tx.execute(
                    "UPDATE threads SET status = 'active', queue_position = 1 WHERE id = $1",
                    &[&thread_id],
                )
                .await
                .map_err(db::query_error)?;
            } else if status == "active" && queue_position < 1 {
                let max: Option<i32> = tx
                    .query_one(
                        "SELECT max(queue_position) FROM threads \
                         WHERE user_id = $1 AND status = 'active' AND queue_position >= 1",
                        &[&user_id],
                    )
                    .await
                    .map_err(db::query_error)?
                    .get(0);
                tx.execute(
                    "UPDATE threads SET queue_position = $2 WHERE id = $1",
                    &[&thread_id, &(max.unwrap_or(0) + 1)],
                )
                .await
                .map_err(db::query_error)?;
            }
        }
        (thread_id, issue_id, external_identity_id, expected)
    } else {
        let next_position: i32 = tx
            .query_one(
                "SELECT COALESCE(MAX(queue_position), 0) + 1 FROM threads WHERE user_id = $1",
                &[&user_id],
            )
            .await
            .map_err(db::query_error)?
            .get(0);
        let thread_row = tx
            .query_one(
                "INSERT INTO threads \
                    (title, issues_remaining, total_issues, queue_position, status, \
                     user_id, created_at, is_test, is_blocked) \
                 VALUES ($1, 1, 1, $2, 'active', $3, now(), false, false) \
                 RETURNING id",
                &[&title, &next_position, &user_id],
            )
            .await
            .map_err(db::query_error)?;
        let thread_id: i32 = thread_row.get(0);
        if let Some(volume) = volume_identity {
            ensure_thread_series_mapping(tx, thread_id, volume).await?;
        }
        let issue_row = tx
            .query_one(
                "INSERT INTO issues \
                    (thread_id, issue_number, position, status, created_at) \
                 VALUES ($1, $2, 1, 'unread', now()) RETURNING id",
                &[&thread_id, &issue_number],
            )
            .await
            .map_err(db::query_error)?;
        let issue_id: i32 = issue_row.get(0);
        // Hydration for the exact imported issue runs after the caller commits.
        let (external_identity_id, expected) =
            link_with_source(tx, issue_id, comicvine_issue_id, "user_confirmed").await?;
        (thread_id, issue_id, external_identity_id, expected)
    };
    Ok(ImportedIssue {
        thread_id,
        issue_id,
        external_identity_id,
        expected,
    })
}

/// Insert the imported thread into a reading order, honouring anchors even
/// when the thread is already a member (a move, not a duplicate).
pub(super) async fn attach_to_reading_order(
    tx: &Transaction<'_>,
    order_id: i32,
    thread_id: i32,
    anchor_before: Option<i32>,
    anchor_after: Option<i32>,
) -> Result<ReadingOrderPlacement, ApiError> {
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
    let already_linked = positions.contains_key(&thread_id);
    let target = if already_linked {
        // Resolve anchors as if this thread were not already in the order,
        // so the move cannot leave a gap or land after its own neighbour.
        match (anchor_before, anchor_after) {
            (None, None) => positions[&thread_id],
            (before, after) => {
                let without: HashMap<i32, i32> = positions
                    .iter()
                    .filter(|(id, _)| **id != thread_id)
                    .map(|(id, position)| (*id, *position))
                    .collect();
                resolve_anchored_position(&without, before, after, items.len().saturating_sub(1))
            }
        }
    } else {
        resolve_anchored_position(&positions, anchor_before, anchor_after, items.len())
    };
    insert_into_reading_order(tx, order_id, thread_id, target).await?;
    Ok(ReadingOrderPlacement {
        position: target,
        total_items: items.len() as i32 + i32::from(!already_linked),
    })
}
