//! Helpers for the Comic Vine single-issue import flow (#6336).
//!
//! When the caller knows the volume identity, an import joins an owned,
//! confirmed series thread instead of creating a duplicate thread titled
//! after the issue. Kept in a dedicated module so `comicvine_v2.rs` stays
//! within its file-size budget.

use crate::db;
use crate::thread_issues;
use crate::thread_issues::natural_issue_order;
use crate::comicvine_v2::link_with_source;
use crate::ApiError;
use axum::http::StatusCode;
use tokio_postgres::Transaction;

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

/// Insert one issue into an existing thread in natural issue order, shifting
/// later positions inside the deferred unique constraint.
pub(crate) async fn insert_issue_into_thread(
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
pub(crate) async fn ensure_thread_series_mapping(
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
                &format!(
                    "https://comicvine.gamespot.com/volume/4050-{volume_identity}/"
                ),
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

/// The owned, confirmed series thread an import should join.
pub(crate) struct SeriesThreadRow {
    pub thread_id: i32,
    pub thread_title: String,
    pub status: String,
    pub queue_position: i32,
}

/// Find the caller's owned, confirmed series mapping for `volume_identity`,
/// locking the thread row for update. The caller holds the queue advisory
/// lock, so this lookup is serialized with every other queue writer.
pub(crate) async fn find_series_thread_for_update(
    tx: &Transaction<'_>,
    user_id: i32,
    volume_identity: &str,
) -> Result<Option<SeriesThreadRow>, ApiError> {
    let prefixed = format!("4050-{volume_identity}");
    let row = tx
        .query_opt(
            "SELECT t.id, t.title, t.status, t.queue_position \
             FROM thread_external_series_mappings m \
             JOIN threads t ON t.id = m.thread_id \
             JOIN external_identities e ON e.id = m.external_identity_id \
             WHERE t.user_id = $1 AND m.status = 'confirmed' \
               AND e.entity_type = 'series' AND e.provider = 'comicvine' \
               AND e.external_id IN ($2, $3) \
             ORDER BY m.id LIMIT 1 FOR UPDATE OF t",
            &[&user_id, &volume_identity, &prefixed],
        )
        .await
        .map_err(db::query_error)?;
    Ok(row.map(|row| SeriesThreadRow {
        thread_id: row.get(0),
        thread_title: row.get(1),
        status: row.get(2),
        queue_position: row.get(3),
    }))
}

/// Outcome of joining an owned series thread during a single-issue import.
pub(crate) struct SeriesJoinOutcome {
    pub thread_id: i32,
    pub issue_id: i32,
    pub external_identity_id: i32,
    pub expected: String,
}

/// Insert `issue_number` into the owned series thread `row`, refusing with a
/// structured `issue_number_conflict` 409 when the issue is already present.
pub(crate) async fn join_series_thread(
    tx: &Transaction<'_>,
    user_id: i32,
    row: SeriesThreadRow,
    issue_number: &str,
    comicvine_issue_id: i32,
) -> Result<SeriesJoinOutcome, ApiError> {
    let SeriesThreadRow {
        thread_id,
        thread_title,
        status,
        queue_position,
    } = row;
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
    // Hydration for the exact imported issue runs after the commit below.
    let (external_identity_id, expected) =
        link_with_source(tx, issue_id, comicvine_issue_id, "user_confirmed").await?;
    let tracking = thread_issues::apply_tracking_state(tx, thread_id).await?;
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
    Ok(SeriesJoinOutcome {
        thread_id,
        issue_id,
        external_identity_id,
        expected,
    })
}
