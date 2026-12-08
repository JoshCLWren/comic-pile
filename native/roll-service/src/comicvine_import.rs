//! Single-issue Comic Vine import: seat the imported issue in an owned series
//! thread (or create the thread) and place it in a reading order.
//!
//! Split out of [`crate::comicvine_v2`] to keep that route module within its
//! file-size ratchet (#6336). The caller owns the lock order: it takes the
//! per-reader queue advisory lock before any thread/issue row lock here.

use crate::{
    comicvine_v2::link_with_source,
    db,
    thread_issues::{apply_tracking_state, natural_issue_order},
    ApiError,
};
use axum::http::StatusCode;
use tokio_postgres::Transaction;

/// The thread and issue an import landed in.
pub(crate) struct SeatedImport {
    pub(crate) thread_id: i32,
    pub(crate) issue_id: i32,
    pub(crate) external_identity_id: i32,
    /// External id the mapping transaction resolved, for hydration.
    pub(crate) expected: String,
}

/// Normalize a Comic Vine volume identity to the bare numeric id used by
/// series imports and thread series mappings (`4050-123` -> `123`).
pub(crate) fn normalize_volume_identity(raw: &str) -> Option<String> {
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

/// Shift an existing reading order and insert the new thread at `target_pos`
/// (Python `apply_insert`: a thread already in the order is moved, not
/// duplicated).
pub(crate) async fn insert_into_reading_order(
    tx: &Transaction<'_>,
    order_id: i32,
    thread_id: i32,
    target_pos: i32,
) -> Result<(), ApiError> {
    let current: Option<i32> = tx
        .query_opt(
            "SELECT position FROM reading_order_items \
             WHERE reading_order_id = $1 AND thread_id = $2 ORDER BY id LIMIT 1",
            &[&order_id, &thread_id],
        )
        .await
        .map_err(db::query_error)?
        .map(|row| row.get(0));
    if let Some(old_pos) = current {
        if old_pos < target_pos {
            tx.execute(
                "UPDATE reading_order_items SET position = position - 1 \
                 WHERE reading_order_id = $1 AND thread_id <> $2 \
                   AND position > $3 AND position <= $4",
                &[&order_id, &thread_id, &old_pos, &target_pos],
            )
            .await
            .map_err(db::query_error)?;
        } else if target_pos < old_pos {
            tx.execute(
                "UPDATE reading_order_items SET position = position + 1 \
                 WHERE reading_order_id = $1 AND thread_id <> $2 \
                   AND position >= $3 AND position < $4",
                &[&order_id, &thread_id, &target_pos, &old_pos],
            )
            .await
            .map_err(db::query_error)?;
        }
        tx.execute(
            "UPDATE reading_order_items SET position = $3 \
             WHERE reading_order_id = $1 AND thread_id = $2",
            &[&order_id, &thread_id, &target_pos],
        )
        .await
        .map_err(db::query_error)?;
    } else {
        tx.execute(
            "UPDATE reading_order_items SET position = position + 1 \
             WHERE reading_order_id = $1 AND position >= $2",
            &[&order_id, &target_pos],
        )
        .await
        .map_err(db::query_error)?;
        tx.execute(
            "INSERT INTO reading_order_items (reading_order_id, thread_id, position) \
             VALUES ($1, $2, $3)",
            &[&order_id, &thread_id, &target_pos],
        )
        .await
        .map_err(db::query_error)?;
    }
    Ok(())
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

/// Join an owned series thread when the caller knows the volume identity,
/// otherwise create a thread titled after the series.
///
/// The caller holds the queue advisory lock, so the checked issue number
/// cannot be inserted twice by a sibling writer.
pub(crate) async fn seat_imported_issue(
    tx: &Transaction<'_>,
    user_id: i32,
    title: &str,
    issue_number: &str,
    comicvine_issue_id: i32,
    volume_identity: Option<&str>,
) -> Result<SeatedImport, ApiError> {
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

    if let Some(row) = reused_thread {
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
        // Hydration for the exact imported issue runs after the commit.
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
        return Ok(SeatedImport {
            thread_id,
            issue_id,
            external_identity_id,
            expected,
        });
    }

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
    // Hydration for the exact imported issue runs after the commit.
    let (external_identity_id, expected) =
        link_with_source(tx, issue_id, comicvine_issue_id, "user_confirmed").await?;
    Ok(SeatedImport {
        thread_id,
        issue_id,
        external_identity_id,
        expected,
    })
}
