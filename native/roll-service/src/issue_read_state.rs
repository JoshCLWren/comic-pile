//! Rust v2 resources for the browser-called issue read-state operations
//! (#4832, part C; moved from the retired `/api/v1/issues/{id}:action` URLs):
//!
//! * `POST   /api/v2/issues/{issue_id}/read-markers` (was `:markRead`)
//! * `DELETE /api/v2/issues/{issue_id}/read-markers` (was `:markUnread`)
//! * `PUT    /api/v2/issues/{issue_id}/position` (was `:move`)
//! * `POST   /api/v2/issue-read-markers` (was `:bulkMarkRead`)
//! * `POST   /api/v2/issue-read-marker-removals` (was `:bulkMarkUnread`)
//! * `GET    /api/v2/issues/{issue_id}/reader-context` (see [`crate::reader_context`])
//!
//! Every mutation runs in one transaction that takes the per-reader queue
//! advisory lock first (the global lock order every queue writer uses), then
//! row locks, and mirrors the Python side effects exactly: issue
//! `status`/`read_at`, the thread's `next_unread_issue_id`,
//! `issues_remaining`, `reading_progress`, derived lifecycle status (an
//! excluded series is never overwritten and completing a series ends its
//! manual queue claim), queue renumbering, the `issue_read`/`issue_unread`
//! history events and the denormalized `threads.is_blocked` refresh.
//!
//! Wire parity:
//!
//! * Success is `204 No Content`. Missing and foreign issues are the same
//!   `404 {"detail": "Issue {id} not found"}`. Re-marking an issue is
//!   `400 "Issue {id} is already marked as read|unread"`. A bulk request
//!   fails on the first invalid id in request order, with nothing changed.
//! * Validation failures use the production FastAPI 422 body
//!   (`{"detail": "Validation failed"}` from `app/exception_handlers.py`),
//!   matching every other native v1 cutover (`thread_ordering.rs`). FastAPI's
//!   list-shaped development body is not reproduced. Authentication runs before
//!   validation, as in FastAPI.
//! * A bulk list that repeats an id records one history event per list entry,
//!   exactly like the Python loop.

#![forbid(unsafe_code)]

use crate::{
    auth::AuthenticatedUser, db, issue_mutation, issue_service, reader_context, ApiError, AppState,
};
use axum::{
    body::Bytes,
    extract::{rejection::PathRejection, Path, State},
    http::StatusCode,
    Json,
};
use serde::Serialize;
use serde_json::Value;
use std::sync::Arc;
use tokio_postgres::Transaction;

const MAX_BULK_ISSUES: usize = 100;

/// Production `RequestValidationError` body: `{"detail": "Validation failed"}`.
fn validation_failed() -> ApiError {
    ApiError::Unprocessable("Validation failed".into())
}

fn issue_not_found(issue_id: impl std::fmt::Display) -> ApiError {
    ApiError::NotFound(format!("Issue {issue_id} not found"))
}

/// Pydantic lax integer text: optional sign then ASCII digits (surrounding
/// whitespace is ignored).
fn parse_int_text(raw: &str) -> Option<i64> {
    let trimmed = raw.trim();
    let digits = trimmed.strip_prefix(['+', '-']).unwrap_or(trimmed);
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    trimmed.parse().ok()
}

fn path_int_error(_raw: &str) -> ApiError {
    validation_failed()
}

/// Resolve an `issue_id` path value. Integers outside PostgreSQL's `integer`
/// range can never name a row, so they are an ordinary missing issue.
fn resolve_issue_id(raw: &str) -> Result<i32, ApiError> {
    let value = parse_int_text(raw).ok_or_else(|| path_int_error(raw))?;
    i32::try_from(value).map_err(|_| issue_not_found(value))
}

/// Parse the `{issue_id}` path segment of a single-segment route.
pub(crate) fn parse_path_issue_id(
    raw: Result<Path<String>, PathRejection>,
) -> Result<i32, ApiError> {
    let Path(raw) = raw.map_err(|_| path_int_error(""))?;
    resolve_issue_id(&raw)
}

/// One pydantic lax integer element.
fn lax_int(value: &Value) -> Option<i64> {
    match value {
        Value::Number(number) => number.as_i64().or_else(|| {
            number
                .as_f64()
                .filter(|float| float.is_finite() && float.fract() == 0.0 && float.abs() < 9.0e15)
                .map(|float| float as i64)
        }),
        Value::String(text) => parse_int_text(text),
        Value::Bool(flag) => Some(i64::from(*flag)),
        _ => None,
    }
}

/// Parse the JSON request body into a top-level object, FastAPI style.
fn body_object(body: &[u8]) -> Result<serde_json::Map<String, Value>, ApiError> {
    if body.iter().all(u8::is_ascii_whitespace) {
        return Err(validation_failed());
    }
    let value: Value = serde_json::from_slice(body).map_err(|_| validation_failed())?;
    match value {
        Value::Object(map) => Ok(map),
        _ => Err(validation_failed()),
    }
}

/// `IssueMoveRequest`: required nullable `after_issue_id >= 1`.
fn parse_move_body(body: &[u8]) -> Result<Option<i64>, ApiError> {
    let object = body_object(body)?;
    let Some(value) = object.get("after_issue_id") else {
        return Err(validation_failed());
    };
    if value.is_null() {
        return Ok(None);
    }
    match lax_int(value) {
        Some(int) if int >= 1 => Ok(Some(int)),
        _ => Err(validation_failed()),
    }
}

/// `IssueBulkMarkReadRequest` / `IssueBulkMarkUnreadRequest`: 1..=100 integers.
fn parse_bulk_body(body: &[u8]) -> Result<Vec<i64>, ApiError> {
    let object = body_object(body)?;
    let Some(value) = object.get("issue_ids") else {
        return Err(validation_failed());
    };
    let Value::Array(items) = value else {
        return Err(validation_failed());
    };
    if items.is_empty() || items.len() > MAX_BULK_ISSUES {
        return Err(validation_failed());
    }
    items
        .iter()
        .map(|item| lax_int(item).ok_or_else(validation_failed))
        .collect()
}

#[derive(Clone)]
struct OwnedIssue {
    id: i32,
    thread_id: i32,
    issue_number: String,
    status: String,
    position: i32,
    read_at: Option<chrono::DateTime<chrono::Utc>>,
}

async fn owned_issue(
    tx: &Transaction<'_>,
    user_id: i32,
    issue_id: i32,
) -> Result<OwnedIssue, ApiError> {
    let row = tx
        .query_opt(
            "SELECT i.id, i.thread_id, i.issue_number, i.status, i.position, i.read_at
             FROM issues i JOIN threads t ON t.id = i.thread_id
             WHERE i.id = $1 AND t.user_id = $2",
            &[&issue_id, &user_id],
        )
        .await
        .map_err(db::query_error)?
        .ok_or_else(|| issue_not_found(issue_id))?;
    Ok(OwnedIssue {
        id: row.get(0),
        thread_id: row.get(1),
        issue_number: row.get(2),
        status: row.get(3),
        position: row.get(4),
        read_at: row.get(5),
    })
}

struct ThreadState {
    status: String,
    total_issues: Option<i32>,
    issues_remaining: i32,
    next_unread_issue_id: Option<i32>,
    queue_position: i32,
}

async fn lock_owned_thread(
    tx: &Transaction<'_>,
    user_id: i32,
    thread_id: i32,
) -> Result<ThreadState, ApiError> {
    let row = tx
        .query_opt(
            "SELECT status, total_issues, issues_remaining, next_unread_issue_id, queue_position
             FROM threads WHERE id = $1 AND user_id = $2 FOR UPDATE",
            &[&thread_id, &user_id],
        )
        .await
        .map_err(db::query_error)?
        .ok_or_else(|| ApiError::NotFound(format!("Thread {thread_id} not found")))?;
    Ok(ThreadState {
        status: row.get(0),
        total_issues: row.get(1),
        issues_remaining: row.get(2),
        next_unread_issue_id: row.get(3),
        queue_position: row.get(4),
    })
}

async fn begin(
    conn: &mut deadpool_postgres::Object,
) -> Result<deadpool_postgres::Transaction<'_>, ApiError> {
    conn.build_transaction()
        .isolation_level(tokio_postgres::IsolationLevel::ReadCommitted)
        .start()
        .await
        .map_err(db::query_error)
}

/// `Thread.apply_derived_status`: an excluded series keeps its status. Returns
/// whether the status was written. Completing ends any manual queue claim.
async fn apply_derived_status(
    tx: &Transaction<'_>,
    thread_id: i32,
    status: &str,
) -> Result<bool, ApiError> {
    let written = tx
        .execute(
            "UPDATE threads SET status = $2::text,
                    queue_position_is_manual = CASE WHEN $2::text = 'completed'
                        THEN FALSE ELSE queue_position_is_manual END
             WHERE id = $1 AND status <> 'excluded'",
            &[&thread_id, &status],
        )
        .await
        .map_err(db::query_error)?;
    Ok(written > 0)
}

/// Seat a reactivated series at the end of the active queue when it has none.
async fn seat_at_queue_end(
    tx: &Transaction<'_>,
    user_id: i32,
    thread_id: i32,
) -> Result<(), ApiError> {
    tx.execute(
        "UPDATE threads SET queue_position = (
             SELECT COALESCE(MAX(other.queue_position), 0) + 1
             FROM threads other
             WHERE other.user_id = $1 AND other.status = 'active'
               AND other.queue_position >= 1 AND other.id <> $2
         )
         WHERE id = $2 AND queue_position < 1",
        &[&user_id, &thread_id],
    )
    .await
    .map_err(db::query_error)?;
    Ok(())
}

/// `thread_repository.renormalize_queue_positions`: dense `1..N` active queue.
async fn renormalize_queue_positions(tx: &Transaction<'_>, user_id: i32) -> Result<(), ApiError> {
    tx.execute(
        "UPDATE threads t SET queue_position = ranked.seq
         FROM (
             SELECT id, row_number() OVER (ORDER BY queue_position, id)::int AS seq
             FROM threads
             WHERE user_id = $1 AND status = 'active' AND queue_position >= 1
         ) ranked
         WHERE t.id = ranked.id AND t.queue_position IS DISTINCT FROM ranked.seq",
        &[&user_id],
    )
    .await
    .map_err(db::query_error)?;
    Ok(())
}

/// `apply_thread_issue_tracking_state`: re-derive the thread counters from its
/// issue rows. Returns the new `next_unread_issue_id`. Lifecycle `status` is
/// left to the caller; a thread with nothing unread cannot be blocked.
async fn apply_tracking_state(
    tx: &Transaction<'_>,
    thread_id: i32,
) -> Result<Option<i32>, ApiError> {
    let row = tx
        .query_one(
            "UPDATE threads t SET
                 total_issues = s.total,
                 issues_remaining = s.unread,
                 next_unread_issue_id = s.next_id,
                 reading_progress = CASE WHEN s.unread = 0 THEN 'completed'
                                         WHEN s.unread = s.total THEN 'not_started'
                                         ELSE 'in_progress' END,
                 is_blocked = CASE WHEN s.unread = 0 THEN FALSE ELSE t.is_blocked END
             FROM (
                 SELECT count(*)::int AS total,
                        (count(*) FILTER (WHERE status = 'unread'))::int AS unread,
                        (SELECT id FROM issues WHERE thread_id = $1 AND status = 'unread' AND merged_into_issue_id IS NULL
                         ORDER BY position, id LIMIT 1) AS next_id
                 FROM issues WHERE thread_id = $1 AND merged_into_issue_id IS NULL
             ) s
             WHERE t.id = $1
             RETURNING t.next_unread_issue_id",
            &[&thread_id],
        )
        .await
        .map_err(db::query_error)?;
    Ok(row.get(0))
}

async fn insert_history_event(
    tx: &Transaction<'_>,
    event_type: &str,
    user_id: i32,
    thread_id: i32,
    issue_id: i32,
    issue_number: &str,
) -> Result<(), ApiError> {
    tx.execute(
        "INSERT INTO events (type, timestamp, user_id, thread_id, issue_id, issue_number)
         VALUES ($1, NOW(), $2, $3, $4, $5)",
        &[&event_type, &user_id, &thread_id, &issue_id, &issue_number],
    )
    .await
    .map_err(db::query_error)?;
    Ok(())
}

async fn count_unread(tx: &Transaction<'_>, thread_id: i32) -> Result<i32, ApiError> {
    Ok(tx
        .query_one(
            "SELECT count(*)::int FROM issues WHERE thread_id = $1 AND status = 'unread' AND merged_into_issue_id IS NULL",
            &[&thread_id],
        )
        .await
        .map_err(db::query_error)?
        .get(0))
}

async fn mark_issue_read(
    state: &AppState,
    user: AuthenticatedUser,
    issue_id: i32,
) -> Result<StatusCode, ApiError> {
    let mut conn = db::checkout(state).await?;
    let tx = begin(&mut conn).await?;
    issue_mutation::lock_reader(&tx, user.id()).await?;
    let issue = owned_issue(&tx, user.id(), issue_id).await?;
    let thread = lock_owned_thread(&tx, user.id(), issue.thread_id).await?;
    if issue.status == "read" {
        return Err(ApiError::BadRequest(format!(
            "Issue {issue_id} is already marked as read"
        )));
    }
    tx.execute(
        "UPDATE issues SET status = 'read', read_at = NOW() WHERE id = $1",
        &[&issue_id],
    )
    .await
    .map_err(db::query_error)?;

    let next_unread: Option<i32> = tx
        .query_opt(
            "SELECT id FROM issues WHERE thread_id = $1 AND status = 'unread' AND merged_into_issue_id IS NULL
             ORDER BY position, id LIMIT 1",
            &[&issue.thread_id],
        )
        .await
        .map_err(db::query_error)?
        .map(|row| row.get(0));
    if let Some(next_id) = next_unread {
        // `Thread.get_issues_remaining`: counted only once issue tracking is on.
        let remaining = if thread.total_issues.is_some() {
            count_unread(&tx, issue.thread_id).await?
        } else {
            thread.issues_remaining
        };
        tx.execute(
            "UPDATE threads SET next_unread_issue_id = $2, reading_progress = 'in_progress',
                    issues_remaining = $3
             WHERE id = $1",
            &[&issue.thread_id, &next_id, &remaining],
        )
        .await
        .map_err(db::query_error)?;
    } else {
        tx.execute(
            "UPDATE threads SET next_unread_issue_id = NULL, reading_progress = 'completed',
                    issues_remaining = 0
             WHERE id = $1",
            &[&issue.thread_id],
        )
        .await
        .map_err(db::query_error)?;
        if apply_derived_status(&tx, issue.thread_id, "completed").await? {
            renormalize_queue_positions(&tx, user.id()).await?;
        }
    }
    insert_history_event(
        &tx,
        "issue_read",
        user.id(),
        issue.thread_id,
        issue_id,
        &issue.issue_number,
    )
    .await?;
    issue_service::refresh_blocked_threads(&tx, user.id()).await?;
    tx.commit().await.map_err(db::query_error)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn mark_issue_unread(
    state: &AppState,
    user: AuthenticatedUser,
    issue_id: i32,
) -> Result<StatusCode, ApiError> {
    let mut conn = db::checkout(state).await?;
    let tx = begin(&mut conn).await?;
    // The queue lock precedes every row lock so reactivation's renumbering
    // cannot deadlock against a concurrent move or shuffle.
    issue_mutation::lock_reader(&tx, user.id()).await?;
    let issue = owned_issue(&tx, user.id(), issue_id).await?;
    let thread = lock_owned_thread(&tx, user.id(), issue.thread_id).await?;
    if issue.status == "unread" {
        return Err(ApiError::BadRequest(format!(
            "Issue {issue_id} is already marked as unread"
        )));
    }
    let thread_was_completed = thread.status == "completed";
    tx.execute(
        "UPDATE issues SET status = 'unread', read_at = NULL WHERE id = $1",
        &[&issue_id],
    )
    .await
    .map_err(db::query_error)?;

    let current_next_position: Option<i32> = match thread.next_unread_issue_id {
        Some(next_id) => tx
            .query_opt("SELECT position FROM issues WHERE id = $1", &[&next_id])
            .await
            .map_err(db::query_error)?
            .map(|row| row.get(0)),
        None => None,
    };
    let next_unread_issue_id = match current_next_position {
        Some(position) if issue.position >= position => thread.next_unread_issue_id,
        _ => Some(issue_id),
    };
    let remaining = if thread.total_issues.is_some() {
        count_unread(&tx, issue.thread_id).await?
    } else {
        thread.issues_remaining
    };
    tx.execute(
        "UPDATE threads SET next_unread_issue_id = $2, reading_progress = 'in_progress',
                issues_remaining = $3
         WHERE id = $1",
        &[&issue.thread_id, &next_unread_issue_id, &remaining],
    )
    .await
    .map_err(db::query_error)?;

    if thread_was_completed && apply_derived_status(&tx, issue.thread_id, "active").await? {
        if thread.queue_position < 1 {
            seat_at_queue_end(&tx, user.id(), issue.thread_id).await?;
        }
        renormalize_queue_positions(&tx, user.id()).await?;
    }
    insert_history_event(
        &tx,
        "issue_unread",
        user.id(),
        issue.thread_id,
        issue_id,
        &issue.issue_number,
    )
    .await?;
    issue_service::refresh_blocked_threads(&tx, user.id()).await?;
    tx.commit().await.map_err(db::query_error)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn bulk_mark(
    state: &AppState,
    user: AuthenticatedUser,
    requested: &[i64],
    mark_read: bool,
) -> Result<IssueReadOperationResponse, ApiError> {
    let (target_status, refused_status, event_type, operation_type) = if mark_read {
        ("read", "read", "issue_read", "bulk_mark_read")
    } else {
        ("unread", "unread", "issue_unread", "bulk_mark_unread")
    };
    let mut conn = db::checkout(state).await?;
    let tx = begin(&mut conn).await?;
    // Queue lock first, then row locks — one global order with every queue writer.
    issue_mutation::lock_reader(&tx, user.id()).await?;

    // Ids outside the int4 range cannot exist; they are checked in request order below.
    let convertible: Vec<Option<i32>> = requested
        .iter()
        .map(|raw_id| i32::try_from(*raw_id).ok())
        .collect();

    let distinct_ids: Vec<i32> = convertible
        .iter()
        .flatten()
        .copied()
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
    let rows = tx
        .query(
            "SELECT i.id, i.thread_id, i.issue_number, i.status, i.position, i.read_at
             FROM issues i JOIN threads t ON t.id = i.thread_id
             WHERE t.user_id = $1 AND i.id = ANY($2::int[])",
            &[&user.id(), &distinct_ids],
        )
        .await
        .map_err(db::query_error)?;
    let mut by_id = std::collections::HashMap::<i32, OwnedIssue>::with_capacity(rows.len());
    for row in rows {
        let issue = OwnedIssue {
            id: row.get(0),
            thread_id: row.get(1),
            issue_number: row.get(2),
            status: row.get(3),
            position: row.get(4),
            read_at: row.get(5),
        };
        by_id.insert(issue.id, issue);
    }

    // Validate in request order (including duplicates) against the pre-update
    // state, so the first failing entry decides the error exactly like Python.
    let mut issues: Vec<OwnedIssue> = Vec::with_capacity(requested.len());
    for (raw_id, converted) in requested.iter().zip(&convertible) {
        let issue = converted
            .and_then(|issue_id| by_id.get(&issue_id).cloned())
            .ok_or_else(|| issue_not_found(raw_id))?;
        if issue.status == refused_status {
            return Err(ApiError::BadRequest(format!(
                "Issue {} is already marked as {refused_status}",
                issue.id
            )));
        }
        issues.push(issue);
    }

    // Record the exact bulk operation before mutating state so undo can write compensating events without reverting unrelated later changes (#4655).
    // The writer stamps the 90-day expiry itself (#3230), never a default.
    let op_row = tx
        .query_one(
            "INSERT INTO issue_read_operations (user_id, operation_type, expires_at)
             VALUES ($1, $2, NOW() + interval '90 days')
             RETURNING id, to_char(created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"')",
            &[&user.id(), &operation_type],
        )
        .await
        .map_err(db::query_error)?;
    let operation_id: i64 = op_row.get(0);
    let operation_created_at: String = op_row.get(1);

    let op_item_issue_ids: Vec<i32> = issues.iter().map(|issue| issue.id).collect();
    let op_item_thread_ids: Vec<i32> = issues.iter().map(|issue| issue.thread_id).collect();
    let op_item_numbers: Vec<String> = issues
        .iter()
        .map(|issue| issue.issue_number.clone())
        .collect();
    let op_item_statuses: Vec<String> = issues.iter().map(|issue| issue.status.clone()).collect();
    let op_item_read_ats: Vec<Option<chrono::DateTime<chrono::Utc>>> =
        issues.iter().map(|issue| issue.read_at).collect();
    let op_ids: Vec<i64> = vec![operation_id; issues.len()];
    tx.execute(
        "INSERT INTO issue_read_operation_items
            (operation_id, issue_id, thread_id, issue_number, previous_status, previous_read_at)
         SELECT t.operation_id, t.issue_id, t.thread_id, t.issue_number, t.previous_status, t.previous_read_at
         FROM unnest($1::int8[], $2::int[], $3::int[], $4::text[], $5::text[], $6::timestamptz[])
              AS t(operation_id, issue_id, thread_id, issue_number, previous_status, previous_read_at)",
        &[
            &op_ids,
            &op_item_issue_ids,
            &op_item_thread_ids,
            &op_item_numbers,
            &op_item_statuses,
            &op_item_read_ats,
        ],
    )
    .await
    .map_err(db::query_error)?;

    tx.execute(
        "UPDATE issues SET status = $2::text,
                read_at = CASE WHEN $2::text = 'read' THEN NOW() ELSE NULL END
         WHERE id = ANY($1::int[])",
        &[&distinct_ids, &target_status],
    )
    .await
    .map_err(db::query_error)?;

    let thread_ids: Vec<i32> = issues
        .iter()
        .map(|issue| issue.thread_id)
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
    let mut queue_changed = false;
    if !thread_ids.is_empty() {
        // Lock every affected thread row before mutating counters/queue state.
        tx.query(
            "SELECT id FROM threads WHERE id = ANY($1::int[]) AND user_id = $2 ORDER BY id FOR UPDATE",
            &[&thread_ids, &user.id()],
        )
        .await
        .map_err(db::query_error)?;

        // Re-derive tracking counters for every affected thread in one statement.
        let tracked = tx
            .query(
                "UPDATE threads t SET
                     total_issues = s.total,
                     issues_remaining = s.unread,
                     next_unread_issue_id = s.next_id,
                     reading_progress = CASE WHEN s.unread = 0 THEN 'completed'
                                             WHEN s.unread = s.total THEN 'not_started'
                                             ELSE 'in_progress' END,
                     is_blocked = CASE WHEN s.unread = 0 THEN FALSE ELSE t.is_blocked END
                 FROM (
                     SELECT i.thread_id,
                            count(*)::int AS total,
                            (count(*) FILTER (WHERE i.status = 'unread'))::int AS unread,
                            (
                                SELECT i2.id FROM issues i2
                                WHERE i2.thread_id = i.thread_id AND i2.status = 'unread' AND i2.merged_into_issue_id IS NULL
                                ORDER BY i2.position, i2.id LIMIT 1
                            ) AS next_id
                     FROM issues i
                     WHERE i.thread_id = ANY($1::int[]) AND i.merged_into_issue_id IS NULL
                     GROUP BY i.thread_id
                 ) s
                 WHERE t.id = s.thread_id
                 RETURNING t.id,
                           t.status,
                           t.next_unread_issue_id IS NULL AS no_unread,
                           t.status = 'completed' AS was_completed",
                &[&thread_ids],
            )
            .await
            .map_err(db::query_error)?;

        let mut complete_ids: Vec<i32> = Vec::new();
        let mut reactivate_ids: Vec<i32> = Vec::new();
        for row in &tracked {
            let id: i32 = row.get(0);
            let status: String = row.get(1);
            let no_unread: bool = row.get(2);
            let was_completed: bool = row.get(3);
            if no_unread {
                complete_ids.push(id);
            } else if was_completed || status == "completed" {
                reactivate_ids.push(id);
            }
        }

        if !complete_ids.is_empty() {
            let written = tx
                .execute(
                    "UPDATE threads SET status = 'completed', queue_position_is_manual = FALSE
                     WHERE id = ANY($1::int[]) AND status <> 'excluded'",
                    &[&complete_ids],
                )
                .await
                .map_err(db::query_error)?;
            if written > 0 {
                queue_changed = true;
            }
        }
        if !reactivate_ids.is_empty() {
            let written = tx
                .execute(
                    "UPDATE threads SET status = 'active'
                     WHERE id = ANY($1::int[]) AND status <> 'excluded'",
                    &[&reactivate_ids],
                )
                .await
                .map_err(db::query_error)?;
            if written > 0 {
                // Reactivated series with no queue seat move after every seated active series,
                // including reactivated ones that kept a positive position.
                tx.execute(
                    "UPDATE threads t SET queue_position = base.max_pos + ranked.seq
                     FROM (
                         SELECT id, row_number() OVER (ORDER BY id)::int AS seq
                         FROM threads
                         WHERE id = ANY($1::int[]) AND status = 'active' AND queue_position < 1
                     ) ranked,
                     (
                         SELECT COALESCE(MAX(queue_position), 0) AS max_pos
                         FROM threads
                         WHERE user_id = $2 AND status = 'active' AND queue_position >= 1
                     ) base
                     WHERE t.id = ranked.id",
                    &[&reactivate_ids, &user.id()],
                )
                .await
                .map_err(db::query_error)?;
                queue_changed = true;
            }
        }
        if queue_changed {
            renormalize_queue_positions(&tx, user.id()).await?;
        }
    }

    // Preserve duplicate history entries in request order.
    if !issues.is_empty() {
        let event_types: Vec<&str> = vec![event_type; issues.len()];
        let user_ids: Vec<i32> = vec![user.id(); issues.len()];
        let thread_ids: Vec<i32> = issues.iter().map(|issue| issue.thread_id).collect();
        let issue_ids: Vec<i32> = issues.iter().map(|issue| issue.id).collect();
        let issue_numbers: Vec<String> = issues
            .iter()
            .map(|issue| issue.issue_number.clone())
            .collect();
        tx.execute(
            "INSERT INTO events (type, timestamp, user_id, thread_id, issue_id, issue_number)
             SELECT t.event_type, NOW(), t.user_id, t.thread_id, t.issue_id, t.issue_number
             FROM unnest($1::text[], $2::int[], $3::int[], $4::int[], $5::text[])
                  AS t(event_type, user_id, thread_id, issue_id, issue_number)",
            &[
                &event_types,
                &user_ids,
                &thread_ids,
                &issue_ids,
                &issue_numbers,
            ],
        )
        .await
        .map_err(db::query_error)?;
    }
    // Record the events high-water mark so undo can detect any later read/unread mutation (including ABA sequences).
    let cursor_row = tx
        .query_one("SELECT COALESCE(MAX(id), 0)::int FROM events", &[])
        .await
        .map_err(db::query_error)?;
    let applied_event_cursor: i32 = cursor_row.get(0);
    tx.execute(
        "UPDATE issue_read_operations SET applied_event_cursor = $1 WHERE id = $2",
        &[&applied_event_cursor, &operation_id],
    )
    .await
    .map_err(db::query_error)?;
    issue_service::refresh_blocked_threads(&tx, user.id()).await?;

    let items = issues
        .iter()
        .map(|issue| IssueReadOperationItem {
            issue_id: issue.id,
            thread_id: issue.thread_id,
            issue_number: issue.issue_number.clone(),
            previous_status: issue.status.clone(),
        })
        .collect();

    tx.commit().await.map_err(db::query_error)?;
    Ok(IssueReadOperationResponse {
        id: operation_id,
        operation_type: operation_type.to_string(),
        created_at: operation_created_at,
        undone_at: None,
        items,
    })
}

async fn move_issue(
    state: &AppState,
    user: AuthenticatedUser,
    issue_id: i32,
    after_issue_id: Option<i64>,
) -> Result<StatusCode, ApiError> {
    let mut conn = db::checkout(state).await?;
    let tx = begin(&mut conn).await?;
    issue_mutation::lock_reader(&tx, user.id()).await?;
    let thread_id: i32 = tx
        .query_opt(
            "SELECT i.thread_id FROM issues i JOIN threads t ON t.id = i.thread_id
             WHERE i.id = $1 AND t.user_id = $2",
            &[&issue_id, &user.id()],
        )
        .await
        .map_err(db::query_error)?
        .ok_or_else(|| issue_not_found(issue_id))?
        .get(0);
    lock_owned_thread(&tx, user.id(), thread_id).await?;
    let ids: Vec<i32> = tx
        .query(
            "SELECT id FROM issues WHERE thread_id = $1 ORDER BY position, id FOR UPDATE",
            &[&thread_id],
        )
        .await
        .map_err(db::query_error)?
        .iter()
        .map(|row| row.get(0))
        .collect();
    if !ids.contains(&issue_id) {
        return Err(issue_not_found(issue_id));
    }

    if after_issue_id == Some(i64::from(issue_id)) {
        // Anchoring on itself keeps the order and only refreshes tracking state.
        apply_tracking_state(&tx, thread_id).await?;
        issue_service::refresh_blocked_threads(&tx, user.id()).await?;
        tx.commit().await.map_err(db::query_error)?;
        return Ok(StatusCode::NO_CONTENT);
    }

    let mut reordered: Vec<i32> = ids.iter().copied().filter(|id| *id != issue_id).collect();
    let insert_index = match after_issue_id {
        None => 0,
        Some(after) => reordered
            .iter()
            .position(|id| i64::from(*id) == after)
            .map(|index| index + 1)
            .ok_or_else(|| issue_not_found(after))?,
    };
    reordered.insert(insert_index, issue_id);

    tx.execute("SET CONSTRAINTS uq_issue_thread_position DEFERRED", &[])
        .await
        .map_err(db::query_error)?;
    let positions: Vec<(i32, i32)> = (1..)
        .zip(reordered.iter())
        .map(|(p, id)| (*id, p))
        .collect();
    issue_mutation::reseat_positions(&tx, thread_id, &positions).await?;
    apply_tracking_state(&tx, thread_id).await?;
    issue_service::refresh_blocked_threads(&tx, user.id()).await?;
    tx.commit().await.map_err(db::query_error)?;
    Ok(StatusCode::NO_CONTENT)
}

/// `POST /api/v2/issues/{issue_id}/read-markers` — mark one issue read.
#[utoipa::path(
    post,
    path = "/api/v2/issues/{issue_id}/read-markers",
    tag = "issues",
    operation_id = "issue_read_state_mark_read",
    params(("issue_id" = i32, Path, description = "Owned Issue identifier")),
    responses(
        (status = 204, description = "Issue marked read and the thread counters refreshed"),
        (status = 400, description = "Issue is already marked as read"),
        (status = 401, description = "Not authenticated"),
        (status = 404, description = "Issue not found"),
        (status = 422, description = "Request validation failed"),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
pub async fn create_read_marker(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    raw_id: Result<Path<String>, PathRejection>,
) -> Result<StatusCode, ApiError> {
    let issue_id = parse_path_issue_id(raw_id)?;
    mark_issue_read(&state, user, issue_id).await
}

/// `DELETE /api/v2/issues/{issue_id}/read-markers` — mark one issue unread.
#[utoipa::path(
    delete,
    path = "/api/v2/issues/{issue_id}/read-markers",
    tag = "issues",
    operation_id = "issue_read_state_mark_unread",
    params(("issue_id" = i32, Path, description = "Owned Issue identifier")),
    responses(
        (status = 204, description = "Issue marked unread; a completed thread is reactivated"),
        (status = 400, description = "Issue is already marked as unread"),
        (status = 401, description = "Not authenticated"),
        (status = 404, description = "Issue not found"),
        (status = 422, description = "Request validation failed"),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
pub async fn delete_read_marker(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    raw_id: Result<Path<String>, PathRejection>,
) -> Result<StatusCode, ApiError> {
    let issue_id = parse_path_issue_id(raw_id)?;
    mark_issue_unread(&state, user, issue_id).await
}

/// `PUT /api/v2/issues/{issue_id}/position` — move an issue within its thread.
#[utoipa::path(
    put,
    path = "/api/v2/issues/{issue_id}/position",
    tag = "issues",
    operation_id = "issue_read_state_move",
    params(("issue_id" = i32, Path, description = "Owned Issue identifier")),
    request_body = IssueMoveRequest,
    responses(
        (status = 204, description = "Issue moved within its thread"),
        (status = 401, description = "Not authenticated"),
        (status = 404, description = "Issue or anchor issue not found"),
        (status = 422, description = "Request validation failed"),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
pub async fn put_issue_position(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    raw_id: Result<Path<String>, PathRejection>,
    body: Bytes,
) -> Result<StatusCode, ApiError> {
    // FastAPI reports path errors before body errors.
    let Path(raw_id) = raw_id.map_err(|_| path_int_error(""))?;
    let path_id = parse_int_text(&raw_id).ok_or_else(|| path_int_error(&raw_id))?;
    let after = parse_move_body(&body)?;
    let issue_id = i32::try_from(path_id).map_err(|_| issue_not_found(path_id))?;
    move_issue(&state, user, issue_id, after).await
}

/// `POST /api/v2/issue-read-markers` — mark many issues read atomically.
#[utoipa::path(
    post,
    path = "/api/v2/issue-read-markers",
    tag = "issues",
    operation_id = "issue_read_state_bulk_mark_read",
    request_body = IssueBulkRequest,
    responses(
        (status = 200, description = "Every issue marked read atomically; returns a reviewable undo operation", body = IssueReadOperationResponse),
        (status = 400, description = "An issue is already marked as read"),
        (status = 401, description = "Not authenticated"),
        (status = 404, description = "Issue not found"),
        (status = 422, description = "Request validation failed"),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
pub async fn create_read_markers(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    body: Bytes,
) -> Result<Json<IssueReadOperationResponse>, ApiError> {
    let ids = parse_bulk_body(&body)?;
    bulk_mark(&state, user, &ids, true).await.map(Json)
}

/// `POST /api/v2/issue-read-marker-removals` — mark many issues unread atomically.
#[utoipa::path(
    post,
    path = "/api/v2/issue-read-marker-removals",
    tag = "issues",
    operation_id = "issue_read_state_bulk_mark_unread",
    request_body = IssueBulkRequest,
    responses(
        (status = 200, description = "Every issue marked unread atomically; returns a reviewable undo operation", body = IssueReadOperationResponse),
        (status = 400, description = "An issue is already marked as unread"),
        (status = 401, description = "Not authenticated"),
        (status = 404, description = "Issue not found"),
        (status = 422, description = "Request validation failed"),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
pub async fn remove_read_markers(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    body: Bytes,
) -> Result<Json<IssueReadOperationResponse>, ApiError> {
    let ids = parse_bulk_body(&body)?;
    bulk_mark(&state, user, &ids, false).await.map(Json)
}

/// Request body for `PUT /api/v2/issues/{issue_id}/position`.
#[derive(Debug, serde::Deserialize, utoipa::ToSchema)]
pub struct IssueMoveRequest {
    /// Move after this issue. `null` moves the issue to position 1.
    #[schema(required = true, minimum = 1, value_type = Option<i32>, nullable)]
    pub after_issue_id: Option<i32>,
}

/// Request body for the bulk read-state operations.
#[derive(Debug, serde::Deserialize, utoipa::ToSchema)]
pub struct IssueBulkRequest {
    #[schema(min_items = 1, max_items = 100)]
    pub issue_ids: Vec<i32>,
}

/// One issue affected by a bulk read/unread operation.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct IssueReadOperationItem {
    pub issue_id: i32,
    pub thread_id: i32,
    pub issue_number: String,
    pub previous_status: String,
}

/// Reviewable, reversible record of a bulk read/unread operation (#4655).
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct IssueReadOperationResponse {
    pub id: i64,
    pub operation_type: String,
    pub created_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub undone_at: Option<String>,
    pub items: Vec<IssueReadOperationItem>,
}

/// Result of undoing a bulk read/unread operation (#4655).
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct IssueReadOperationUndoResponse {
    pub operation: IssueReadOperationResponse,
    pub undone_issue_ids: Vec<i32>,
    pub skipped_issue_ids: Vec<i32>,
}

fn operation_not_found(operation_id: i64) -> ApiError {
    ApiError::NotFound(format!("Issue read operation {operation_id} not found"))
}

fn parse_operation_id(raw: Result<Path<String>, PathRejection>) -> Result<i64, ApiError> {
    let Path(raw) = raw.map_err(|_| validation_failed())?;
    let value = parse_int_text(&raw).ok_or_else(validation_failed)?;
    Ok(value)
}

async fn load_operation(
    tx: &Transaction<'_>,
    user_id: i32,
    operation_id: i64,
) -> Result<IssueReadOperationResponse, ApiError> {
    let op = tx
        .query_opt(
            "SELECT id, operation_type,
                    to_char(created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"'),
                    to_char(undone_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"')
             FROM issue_read_operations
             WHERE id = $1 AND user_id = $2",
            &[&operation_id, &user_id],
        )
        .await
        .map_err(db::query_error)?
        .ok_or_else(|| operation_not_found(operation_id))?;
    let items_rows = tx
        .query(
            "SELECT issue_id, thread_id, issue_number, previous_status
             FROM issue_read_operation_items
             WHERE operation_id = $1
             ORDER BY id ASC",
            &[&operation_id],
        )
        .await
        .map_err(db::query_error)?;
    let items = items_rows
        .iter()
        .map(|row| IssueReadOperationItem {
            issue_id: row.get(0),
            thread_id: row.get(1),
            issue_number: row.get(2),
            previous_status: row.get(3),
        })
        .collect();
    Ok(IssueReadOperationResponse {
        id: op.get(0),
        operation_type: op.get(1),
        created_at: op.get(2),
        undone_at: op.get(3),
        items,
    })
}

/// `GET /api/v2/issue-read-operations/{operation_id}` — fetch one bulk operation.
#[utoipa::path(
    get,
    path = "/api/v2/issue-read-operations/{operation_id}",
    tag = "issues",
    operation_id = "issue_read_operation_get",
    params(("operation_id" = i64, Path, description = "Owned bulk issue-read operation")),
    responses(
        (status = 200, description = "Bulk issue-read operation", body = IssueReadOperationResponse),
        (status = 401, description = "Not authenticated"),
        (status = 404, description = "Operation not found"),
        (status = 422, description = "Request validation failed"),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
pub async fn get_issue_read_operation(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    raw_id: Result<Path<String>, PathRejection>,
) -> Result<Json<IssueReadOperationResponse>, ApiError> {
    let operation_id = parse_operation_id(raw_id)?;
    let mut conn = db::checkout(&state).await?;
    let tx = begin(&mut conn).await?;
    let op = load_operation(&tx, user.id(), operation_id).await?;
    tx.commit().await.map_err(db::query_error)?;
    Ok(Json(op))
}

/// `POST /api/v2/issue-read-operations/{operation_id}/undo` — undo a bulk operation.
///
/// Writes compensating issue_read/issue_unread events and never deletes evidence; issues changed concurrently after the operation are skipped so unrelated later actions are preserved (#4655; #3230: undo evidence expires 90 days after creation, records stay).
#[utoipa::path(
    post,
    path = "/api/v2/issue-read-operations/{operation_id}/undo",
    tag = "issues",
    operation_id = "issue_read_operation_undo",
    params(("operation_id" = i64, Path, description = "Owned bulk issue-read operation")),
    responses(
        (status = 200, description = "Operation undone with compensating events; concurrently changed issues are skipped", body = IssueReadOperationUndoResponse),
        (status = 400, description = "Operation already undone"),
        (status = 401, description = "Not authenticated"),
        (status = 404, description = "Operation not found"),
        (status = 422, description = "Request validation failed"),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
pub async fn undo_issue_read_operation(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    raw_id: Result<Path<String>, PathRejection>,
) -> Result<Json<IssueReadOperationUndoResponse>, ApiError> {
    let operation_id = parse_operation_id(raw_id)?;
    let mut conn = db::checkout(&state).await?;
    let tx = begin(&mut conn).await?;
    issue_mutation::lock_reader(&tx, user.id()).await?;

    let op = tx
        .query_opt(
            "SELECT id, operation_type,
                    to_char(created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"'),
                    to_char(undone_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"'),
                    applied_event_cursor, COALESCE(expires_at > NOW(), false) AS undo_live
             FROM issue_read_operations
             WHERE id = $1 AND user_id = $2
             FOR UPDATE",
            &[&operation_id, &user.id()],
        )
        .await
        .map_err(db::query_error)?
        .ok_or_else(|| operation_not_found(operation_id))?;

    let op_type: String = op.get(1);
    let undone_at: Option<String> = op.get(3);
    let applied_event_cursor: Option<i32> = op.get(4);
    // Expired evidence answers exactly like a missing operation (#3230).
    if !op.get::<_, bool>(5) {
        return Err(operation_not_found(operation_id));
    }
    if undone_at.is_some() {
        return Err(ApiError::BadRequest(format!(
            "Issue read operation {operation_id} has already been undone"
        )));
    }

    let item_rows = tx
        .query(
            "SELECT item.issue_id, item.thread_id, item.issue_number, item.previous_status,
                    item.previous_read_at, i.status, i.position
             FROM issue_read_operation_items item
             JOIN issues i ON i.id = item.issue_id
             JOIN threads t ON t.id = item.thread_id
             WHERE item.operation_id = $1 AND t.user_id = $2
             ORDER BY item.id ASC
             FOR UPDATE OF i",
            &[&operation_id, &user.id()],
        )
        .await
        .map_err(db::query_error)?;

    let applied_status = match op_type.as_str() {
        "bulk_mark_read" => "read",
        "bulk_mark_unread" => "unread",
        _ => {
            return Err(ApiError::with_status(
                StatusCode::CONFLICT,
                "Unknown issue read operation type".to_string(),
            ))
        }
    };

    // Preserve later genuine reads, rating corrections and explicit issue saves, not just read/unread markers. The direct read/rate endpoint records "rate"
    // for a rating change (even on an already-read issue) and "issue_command"
    // for a successful explicit save with unchanged values. Both express a later
    // reader action and must not be overwritten by this older bulk undo.
    let item_issue_ids: Vec<i32> = item_rows.iter().map(|row| row.get(0)).collect();
    let later_changed: std::collections::HashSet<i32> = if let Some(cursor) = applied_event_cursor {
        let rows = tx
            .query(
                "SELECT DISTINCT issue_id FROM events
                 WHERE issue_id = ANY($1::int[])
                   AND type IN ('issue_read', 'issue_unread', 'rate', 'issue_command')
                   AND id > $2
                   AND user_id = $3",
                &[&item_issue_ids, &cursor, &user.id()],
            )
            .await
            .map_err(db::query_error)?;
        rows.iter().map(|row| row.get(0)).collect()
    } else {
        std::collections::HashSet::new()
    };

    let mut undo_issue_ids: Vec<i32> = Vec::new();
    let mut skipped_issue_ids: Vec<i32> = Vec::new();
    let mut undo_thread_ids: Vec<i32> = Vec::new();
    let mut undo_issue_numbers: Vec<String> = Vec::new();
    let mut undo_previous_statuses: Vec<String> = Vec::new();
    let mut undo_previous_read_ats: Vec<Option<chrono::DateTime<chrono::Utc>>> = Vec::new();

    for row in &item_rows {
        let issue_id: i32 = row.get(0);
        let thread_id: i32 = row.get(1);
        let issue_number: String = row.get(2);
        let previous_status: String = row.get(3);
        let previous_read_at: Option<chrono::DateTime<chrono::Utc>> = row.get(4);
        let current_status: String = row.get(5);
        // An issue is only reverted when its current state is still exactly what
        // this bulk operation produced. A later mutation (including an ABA
        // sequence that lands back on the applied status) leaves a newer event
        // and must be preserved.
        if current_status == applied_status && !later_changed.contains(&issue_id) {
            undo_issue_ids.push(issue_id);
            undo_thread_ids.push(thread_id);
            undo_issue_numbers.push(issue_number);
            undo_previous_statuses.push(previous_status.clone());
            undo_previous_read_ats.push(previous_read_at);
        } else {
            skipped_issue_ids.push(issue_id);
        }
    }

    if !undo_issue_ids.is_empty() {
        // Restore each issue to its previous status and its recorded read_at. A
        // previously read issue keeps its original timestamp; a previously unread
        // issue has read_at cleared. Never substitute NOW() for a recorded value.
        let statuses: Vec<String> = undo_previous_statuses.clone();
        let restore_read_ats: Vec<Option<chrono::DateTime<chrono::Utc>>> =
            undo_previous_read_ats.clone();
        tx.execute(
            "UPDATE issues AS i SET
                 status = u.status,
                 read_at = u.read_at
             FROM unnest($1::int[], $2::text[], $3::timestamptz[]) AS u(issue_id, status, read_at)
             WHERE i.id = u.issue_id",
            &[&undo_issue_ids, &statuses, &restore_read_ats],
        )
        .await
        .map_err(db::query_error)?;

        let affected_thread_ids: Vec<i32> = undo_thread_ids
            .iter()
            .copied()
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect();
        tx.query(
            "SELECT id FROM threads WHERE id = ANY($1::int[]) AND user_id = $2 ORDER BY id FOR UPDATE",
            &[&affected_thread_ids, &user.id()],
        )
        .await
        .map_err(db::query_error)?;

        let tracked = tx
            .query(
                "UPDATE threads t SET
                     total_issues = s.total,
                     issues_remaining = s.unread,
                     next_unread_issue_id = s.next_id,
                     reading_progress = CASE WHEN s.unread = 0 THEN 'completed'
                                             WHEN s.unread = s.total THEN 'not_started'
                                             ELSE 'in_progress' END,
                     is_blocked = CASE WHEN s.unread = 0 THEN FALSE ELSE t.is_blocked END
                 FROM (
                     SELECT i.thread_id,
                            count(*)::int AS total,
                            (count(*) FILTER (WHERE i.status = 'unread'))::int AS unread,
                            (
                                SELECT i2.id FROM issues i2
                                WHERE i2.thread_id = i.thread_id AND i2.status = 'unread' AND i2.merged_into_issue_id IS NULL
                                ORDER BY i2.position, i2.id LIMIT 1
                            ) AS next_id
                     FROM issues i
                     WHERE i.thread_id = ANY($1::int[]) AND i.merged_into_issue_id IS NULL
                     GROUP BY i.thread_id
                 ) s
                 WHERE t.id = s.thread_id
                 RETURNING t.id, t.status, t.next_unread_issue_id IS NULL AS no_unread, t.status = 'completed' AS was_completed",
                &[&affected_thread_ids],
            )
            .await
            .map_err(db::query_error)?;

        let mut complete_ids: Vec<i32> = Vec::new();
        let mut reactivate_ids: Vec<i32> = Vec::new();
        for row in &tracked {
            let id: i32 = row.get(0);
            let status: String = row.get(1);
            let no_unread: bool = row.get(2);
            let was_completed: bool = row.get(3);
            if no_unread {
                complete_ids.push(id);
            } else if was_completed || status == "completed" {
                reactivate_ids.push(id);
            }
        }
        let mut queue_changed = false;
        if !complete_ids.is_empty() {
            let written = tx
                .execute(
                    "UPDATE threads SET status = 'completed', queue_position_is_manual = FALSE
                     WHERE id = ANY($1::int[]) AND status <> 'excluded'",
                    &[&complete_ids],
                )
                .await
                .map_err(db::query_error)?;
            if written > 0 {
                queue_changed = true;
            }
        }
        if !reactivate_ids.is_empty() {
            let written = tx
                .execute(
                    "UPDATE threads SET status = 'active'
                     WHERE id = ANY($1::int[]) AND status <> 'excluded'",
                    &[&reactivate_ids],
                )
                .await
                .map_err(db::query_error)?;
            if written > 0 {
                tx.execute(
                    "UPDATE threads t SET queue_position = base.max_pos + ranked.seq
                     FROM (
                         SELECT id, row_number() OVER (ORDER BY id)::int AS seq
                         FROM threads
                         WHERE id = ANY($1::int[]) AND status = 'active' AND queue_position < 1
                     ) ranked,
                     (
                         SELECT COALESCE(MAX(queue_position), 0) AS max_pos
                         FROM threads
                         WHERE user_id = $2 AND status = 'active' AND queue_position >= 1
                     ) base
                     WHERE t.id = ranked.id",
                    &[&reactivate_ids, &user.id()],
                )
                .await
                .map_err(db::query_error)?;
                queue_changed = true;
            }
        }
        if queue_changed {
            renormalize_queue_positions(&tx, user.id()).await?;
        }

        // Compensating events: reversing a read is issue_unread, reversing an unread is issue_read.
        // Both carry an undo marker so reader stats (#5694) can restore read state without
        // treating the compensation as a new completed read.
        let compensating_types: Vec<&str> = undo_previous_statuses
            .iter()
            .map(|status| {
                if status == "read" {
                    "issue_read"
                } else {
                    "issue_unread"
                }
            })
            .collect();
        let user_ids: Vec<i32> = vec![user.id(); undo_issue_ids.len()];
        tx.execute(
            "INSERT INTO events (type, timestamp, user_id, thread_id, issue_id, issue_number, context)
             SELECT t.event_type, NOW(), t.user_id, t.thread_id, t.issue_id, t.issue_number,
                    jsonb_build_object('undo_of_issue_read_operation', $6::bigint)
             FROM unnest($1::text[], $2::int[], $3::int[], $4::int[], $5::text[])
                  AS t(event_type, user_id, thread_id, issue_id, issue_number)",
            &[
                &compensating_types,
                &user_ids,
                &undo_thread_ids,
                &undo_issue_ids,
                &undo_issue_numbers,
                &operation_id,
            ],
        )
        .await
        .map_err(db::query_error)?;
    }

    let undone_at_row = tx
        .query_one(
            "UPDATE issue_read_operations
             SET undone_at = NOW()
             WHERE id = $1
             RETURNING to_char(undone_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"')",
            &[&operation_id],
        )
        .await
        .map_err(db::query_error)?;
    let undone_at_value: String = undone_at_row.get(0);

    issue_service::refresh_blocked_threads(&tx, user.id()).await?;

    let mut operation = load_operation(&tx, user.id(), operation_id).await?;
    operation.undone_at = Some(undone_at_value);

    tx.commit().await.map_err(db::query_error)?;
    Ok(Json(IssueReadOperationUndoResponse {
        operation,
        undone_issue_ids: undo_issue_ids,
        skipped_issue_ids,
    }))
}

/// Documentation-only operation for creating an issue read marker.
#[utoipa::path(
    post,
    path = "/api/v2/issues/{issue_id}/read-markers",
    tag = "issues",
    operation_id = "issue_read_state_mark_read",
    params(("issue_id" = i32, Path, description = "Owned Issue identifier")),
    responses(
        (status = 204, description = "Issue marked read and the thread counters refreshed"),
        (status = 400, description = "Issue is already marked as read"),
        (status = 401, description = "Not authenticated"),
        (status = 404, description = "Issue not found"),
        (status = 422, description = "Request validation failed"),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
pub fn mark_read_documentation() {}

/// Documentation-only operation for deleting an issue read marker.
#[utoipa::path(
    delete,
    path = "/api/v2/issues/{issue_id}/read-markers",
    tag = "issues",
    operation_id = "issue_read_state_mark_unread",
    params(("issue_id" = i32, Path, description = "Owned Issue identifier")),
    responses(
        (status = 204, description = "Issue marked unread; a completed thread is reactivated"),
        (status = 400, description = "Issue is already marked as unread"),
        (status = 401, description = "Not authenticated"),
        (status = 404, description = "Issue not found"),
        (status = 422, description = "Request validation failed"),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
pub fn mark_unread_documentation() {}

/// Documentation-only operation for setting an issue position.
#[utoipa::path(
    put,
    path = "/api/v2/issues/{issue_id}/position",
    tag = "issues",
    operation_id = "issue_read_state_move",
    params(("issue_id" = i32, Path, description = "Owned Issue identifier")),
    request_body = IssueMoveRequest,
    responses(
        (status = 204, description = "Issue moved within its thread"),
        (status = 401, description = "Not authenticated"),
        (status = 404, description = "Issue or anchor issue not found"),
        (status = 422, description = "Request validation failed"),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
pub fn move_documentation() {}

/// Documentation-only operation for creating read markers in bulk.
#[utoipa::path(
    post,
    path = "/api/v2/issue-read-markers",
    tag = "issues",
    operation_id = "issue_read_state_bulk_mark_read",
    request_body = IssueBulkRequest,
    responses(
        (status = 200, description = "Every issue marked read atomically; returns a reviewable undo operation", body = IssueReadOperationResponse),
        (status = 400, description = "An issue is already marked as read"),
        (status = 401, description = "Not authenticated"),
        (status = 404, description = "Issue not found"),
        (status = 422, description = "Request validation failed"),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
pub fn bulk_mark_read_documentation() {}

/// Documentation-only operation for removing read markers in bulk.
#[utoipa::path(
    post,
    path = "/api/v2/issue-read-marker-removals",
    tag = "issues",
    operation_id = "issue_read_state_bulk_mark_unread",
    request_body = IssueBulkRequest,
    responses(
        (status = 200, description = "Every issue marked unread atomically; returns a reviewable undo operation", body = IssueReadOperationResponse),
        (status = 400, description = "An issue is already marked as unread"),
        (status = 401, description = "Not authenticated"),
        (status = 404, description = "Issue not found"),
        (status = 422, description = "Request validation failed"),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
pub fn bulk_mark_unread_documentation() {}

/// Documentation-only operation for fetching a bulk issue-read operation.
#[utoipa::path(
    get,
    path = "/api/v2/issue-read-operations/{operation_id}",
    tag = "issues",
    operation_id = "issue_read_operation_get",
    params(("operation_id" = i64, Path, description = "Owned bulk issue-read operation")),
    responses(
        (status = 200, description = "Bulk issue-read operation", body = IssueReadOperationResponse),
        (status = 401, description = "Not authenticated"),
        (status = 404, description = "Operation not found"),
        (status = 422, description = "Request validation failed"),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
pub fn get_issue_read_operation_documentation() {}

/// Documentation-only operation for undoing a bulk issue-read operation.
#[utoipa::path(
    post,
    path = "/api/v2/issue-read-operations/{operation_id}/undo",
    tag = "issues",
    operation_id = "issue_read_operation_undo",
    params(("operation_id" = i64, Path, description = "Owned bulk issue-read operation")),
    responses(
        (status = 200, description = "Operation undone with compensating events; concurrently changed issues are skipped", body = IssueReadOperationUndoResponse),
        (status = 400, description = "Operation already undone"),
        (status = 401, description = "Not authenticated"),
        (status = 404, description = "Operation not found"),
        (status = 422, description = "Request validation failed"),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
pub fn undo_issue_read_operation_documentation() {}

/// Documentation-only operation for reader context.
#[utoipa::path(
    get,
    path = "/api/v2/issues/{issue_id}/reader-context",
    tag = "issues",
    operation_id = "issue_read_state_reader_context",
    params(("issue_id" = i32, Path, description = "Owned Issue identifier")),
    responses(
        (status = 200, description = "Bounded reader context", body = reader_context::ReaderContextResponse),
        (status = 401, description = "Not authenticated"),
        (status = 404, description = "Issue not found"),
        (status = 422, description = "Request validation failed"),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
pub fn reader_context_documentation() {}

/// OpenAPI document for the native same-path issue read-state surface.
#[derive(utoipa::OpenApi)]
#[openapi(
    info(
        title = "ComicPile native issue read-state v2 API",
        version = "2.0.0",
        description = "Generated contract for the native issue read-state, position and reader-context resources."
    ),
    paths(
        mark_read_documentation,
        mark_unread_documentation,
        move_documentation,
        bulk_mark_read_documentation,
        bulk_mark_unread_documentation,
        get_issue_read_operation_documentation,
        undo_issue_read_operation_documentation,
        reader_context_documentation
    ),
    components(schemas(
        IssueMoveRequest,
        IssueBulkRequest,
        IssueReadOperationItem,
        IssueReadOperationResponse,
        IssueReadOperationUndoResponse,
        reader_context::ReaderContextPreviousIssue,
        reader_context::ReaderContextRecentRating,
        reader_context::ReaderContextSeries,
        reader_context::ReaderContextCrossoverNextMember,
        reader_context::ReaderContextCrossover,
        reader_context::ReaderContextCrossoverMembership,
        reader_context::ReaderContextLocalIssue,
        reader_context::ReaderContextEdge,
        reader_context::ReaderContextLocalChain,
        reader_context::ReaderContextResponse
    )),
    modifiers(&IssueReadStateSecurityAddon)
)]
pub struct IssueReadStateApi;

struct IssueReadStateSecurityAddon;
impl utoipa::Modify for IssueReadStateSecurityAddon {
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

/// Emit the same-path native issue read-state contract.
pub fn issue_read_state_openapi() -> utoipa::openapi::OpenApi {
    use utoipa::OpenApi;
    IssueReadStateApi::openapi()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_validation_failed(error: ApiError) {
        assert!(
            matches!(error, ApiError::Unprocessable(ref detail) if detail == "Validation failed"),
            "expected production 422 detail, got {error:?}"
        );
    }

    #[test]
    fn path_ids_follow_integer_path_semantics() {
        assert_eq!(parse_int_text("12"), Some(12));
        assert_eq!(parse_int_text(" +4 "), Some(4));
        assert_eq!(parse_int_text("-3"), Some(-3));
        assert_eq!(parse_int_text("1.5"), None);
        assert_eq!(parse_int_text("abc"), None);
        assert_eq!(parse_int_text(""), None);
        assert!(matches!(
            resolve_issue_id("99999999999"),
            Err(ApiError::NotFound(_))
        ));
        assert_validation_failed(resolve_issue_id("abc").unwrap_err());
    }

    #[test]
    fn move_body_uses_the_production_validation_detail() {
        assert_eq!(
            parse_move_body(br#"{"after_issue_id": null}"#).unwrap(),
            None
        );
        assert_eq!(
            parse_move_body(br#"{"after_issue_id": 7}"#).unwrap(),
            Some(7)
        );
        assert_eq!(
            parse_move_body(br#"{"after_issue_id": "7"}"#).unwrap(),
            Some(7)
        );
        assert_eq!(
            parse_move_body(br#"{"after_issue_id": 7.0}"#).unwrap(),
            Some(7)
        );
        for body in [
            b"{}".as_slice(),
            br#"{"after_issue_id": 0}"#,
            br#"{"after_issue_id": 1.5}"#,
            br#"{"after_issue_id": "x"}"#,
            br#"[1]"#,
            b"",
            b"{not json",
        ] {
            assert_validation_failed(parse_move_body(body).unwrap_err());
        }
    }

    #[test]
    fn bulk_body_uses_the_production_validation_detail() {
        assert_eq!(
            parse_bulk_body(br#"{"issue_ids": [3, "4", 3]}"#).unwrap(),
            vec![3, 4, 3]
        );
        let too_many = format!(
            "{{\"issue_ids\":[{}]}}",
            (1..=101)
                .map(|n| n.to_string())
                .collect::<Vec<_>>()
                .join(",")
        );
        for body in [
            b"{}".as_slice(),
            br#"{"issue_ids": []}"#,
            too_many.as_bytes(),
            br#"{"issue_ids": [1, "x", null]}"#,
            br#"{"issue_ids": 5}"#,
        ] {
            assert_validation_failed(parse_bulk_body(body).unwrap_err());
        }
    }

    #[test]
    fn contract_documents_every_operation_and_stays_current() {
        let document = serde_json::to_value(issue_read_state_openapi()).unwrap();
        for path in [
            "/api/v2/issues/{issue_id}/read-markers",
            "/api/v2/issues/{issue_id}/position",
            "/api/v2/issue-read-markers",
            "/api/v2/issue-read-marker-removals",
            "/api/v2/issue-read-operations/{operation_id}",
            "/api/v2/issue-read-operations/{operation_id}/undo",
            "/api/v2/issues/{issue_id}/reader-context",
        ] {
            assert!(document["paths"].get(path).is_some(), "{path}");
        }
        let expected = include_str!("../../contracts/issue-read-state-v2.openapi.json");
        let generated = issue_read_state_openapi().to_pretty_json().unwrap();
        assert_eq!(expected.trim_end(), generated.trim_end());
    }
}
