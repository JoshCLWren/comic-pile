//! Per-action undo evidence application (#3230).
//!
//! Only event/operation-keyed corrections remain: a live per-action delta is
//! keyed by its owner (`user_id`) and the rating/edit event it corrects
//! (`event_id`), expires 90 days after creation, and may be restored only as
//! the owner's latest live delta. The session-keyed restore route
//! (`POST /api/v2/undo/{session_id}/snapshots/{snapshot_id}/restore`) is
//! deleted: it read and rewrote a reading-session row and is tombstoned at
//! the ingress. Session-start/full snapshots are retired restore-to-start
//! points and can never be applied.
//!
//! The surviving correction path is
//! `POST /api/v2/undo/snapshots/{snapshot_id}/restore`
//! (`sessionless::undo_snapshot`), which never touches session storage and
//! records an owner/action-scoped undo event.

#![forbid(unsafe_code)]

use crate::{auth::AuthenticatedUser, db, ApiError, AppState};
use axum::{
    extract::{Path, State},
    http::StatusCode,
};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Arc;

pub(crate) mod sessionless;

const SNAPSHOT_SQL: &str = "SELECT id, event_id, public.snapshot_thread_states_json(id) AS thread_state_doc, public.snapshot_session_state_json(id) AS session_state_doc, snapshot_kind FROM snapshots WHERE id = $1 AND user_id = $2 AND snapshot_kind = 'delta' AND schema_version = 2 AND event_id IS NOT NULL AND expires_at > NOW()";
const LATEST_DELTA_SQL: &str = "SELECT id FROM snapshots WHERE user_id = $1 AND snapshot_kind = 'delta' AND schema_version = 2 AND event_id IS NOT NULL AND expires_at > NOW() ORDER BY created_at DESC, id DESC LIMIT 1";

const SNAPSHOT_VERSION: i32 = 2;
// Wire-contract key from `app/services/snapshot_contract.py` (`_version`):
// both the native rating writer and the retired Python writer stamp v2
// deltas with this key, so it is the only key that may classify a delta.
const SNAPSHOT_VERSION_KEY: &str = "_version";
const USES_ISSUE_TRACKING_KEY: &str = "uses_issue_tracking";
const ISSUE_STATES_KEY: &str = "issue_states";
const ISSUE_CHANGES_KEY: &str = "issue_changes";
const CREATED_ISSUES_KEY: &str = "created_issues";
const DELETED_ISSUES_KEY: &str = "deleted_issues";
// The writer (`issue_service::insert_rating_snapshot`) and the original delta
// format (#712) use underscore-prefixed meta keys, like `_version`. The port
// read unprefixed names, so undo never restored queue order.
const QUEUE_CHANGES_KEY: &str = "_queue_changes";

/// Delete one owner's expired undo evidence.
///
/// #7588: undo reads only unexpired deltas (`SNAPSHOT_SQL`,
/// `LATEST_DELTA_SQL`), so every expired row is dead weight. Both snapshot
/// writers call this in the same transaction as their insert, which keeps each
/// owner's share of the table bounded without a cron job. The owner-scoped
/// range scan is served by `ix_snapshots_user_expiry` (U1797230178); rows for
/// other readers are never touched, and same-user writes are already
/// serialized by the reader advisory lock.
pub(crate) async fn purge_expired_snapshots(
    tx: &tokio_postgres::Transaction<'_>,
    user_id: i32,
) -> Result<(), ApiError> {
    tx.execute(
        "DELETE FROM snapshots WHERE user_id = $1 AND expires_at < NOW()",
        &[&user_id],
    )
    .await
    .map_err(db::query_error)?;
    Ok(())
}

fn snapshot_not_found() -> ApiError {
    ApiError::with_status(StatusCode::NOT_FOUND, "Snapshot not found".to_string())
}

fn conflict_only_latest() -> ApiError {
    ApiError::with_status(
        StatusCode::CONFLICT,
        "Only the latest rating can be undone".to_string(),
    )
}

fn internal() -> ApiError {
    ApiError::with_status(
        StatusCode::INTERNAL_SERVER_ERROR,
        "Internal Server Error".to_string(),
    )
}

/// Payload-shape half of live-delta identity (#3230). The SQL gate already
/// requires explicit delta classification (`snapshot_kind = 'delta'`,
/// `schema_version = 2`, unexpired); this validates the payload itself:
///
/// * it is an object stamped `_version = 2`;
/// * no thread entry carries a full-snapshot `issue_states` replay — such a
///   field resurrects restore-to-start semantics and is rejected fail-closed,
///   even inside an otherwise v2-shaped payload;
/// * every issue-tracking thread entry carries the bounded `issue_changes`
///   preimage array a per-action writer stamps (a tracking entry without it
///   could only be a full/legacy shape).
fn live_delta_payload(thread_states: &Value) -> bool {
    let Some(obj) = thread_states.as_object() else {
        return false;
    };
    if obj
        .get(SNAPSHOT_VERSION_KEY)
        .and_then(Value::as_i64)
        .map(|v| v == SNAPSHOT_VERSION as i64)
        != Some(true)
    {
        return false;
    }
    obj.iter().all(|(key, state)| {
        if key.starts_with('_') {
            return true;
        }
        let Some(state) = state.as_object() else {
            return false;
        };
        if state.contains_key(ISSUE_STATES_KEY) {
            return false;
        }
        if state.get(USES_ISSUE_TRACKING_KEY).and_then(Value::as_bool) == Some(true) {
            return state.get(ISSUE_CHANGES_KEY).is_some_and(Value::is_array);
        }
        true
    })
}

/// Decode an issue preimage id as the int4 the `issues.id` column binds.
///
/// Snapshot payloads carry JSON numbers, so a naive `i64` bind is rejected
/// client-side against the int4 parameter and fails the whole undo.
fn issue_state_id(issue_state: &Value) -> Result<i32, ApiError> {
    let raw = issue_state
        .get("id")
        .and_then(|v| v.as_i64())
        .ok_or_else(internal)?;
    i32::try_from(raw).map_err(|_| internal())
}

/// Decode an issue preimage number. The wire contract (`_issue_preimage` in
/// both the retired Python writer and the native writer) keys it `number`;
/// `issue_number` is accepted as a legacy fallback.
fn issue_state_number(issue_state: &Value) -> String {
    issue_state
        .get("number")
        .or_else(|| issue_state.get("issue_number"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string()
}

/// Restore a single thread from delta snapshot state. There is deliberately
/// no full-snapshot branch (#3230): `live_delta_payload` rejects any payload
/// carrying `issue_states`, and issue-tracking entries without `issue_changes`
/// never reach this function.
async fn restore_thread_from_state(
    tx: &tokio_postgres::Transaction<'_>,
    thread_id: i32,
    state: &Value,
    user_id: i32,
    pre_loaded_thread: Option<tokio_postgres::Row>,
) -> Result<(), ApiError> {
    let has_issue_changes = state.get(ISSUE_CHANGES_KEY).is_some();

    // Compact delta path: apply only changed-issue preimages
    if has_issue_changes {
        // Drop the thread's issue pointer before surgery
        tx.execute(
            "UPDATE threads SET next_unread_issue_id = NULL WHERE id = $1 AND user_id = $2",
            &[&thread_id, &user_id],
        )
        .await
        .map_err(db::query_error)?;

        let existing_issues = if let Some(pre_loaded) = pre_loaded_thread {
            vec![pre_loaded]
        } else {
            tx
                .query(
                    "SELECT id, thread_id, issue_number, status, read_at, position FROM issues WHERE thread_id = $1",
                    &[&thread_id],
                )
                .await
                .map_err(db::query_error)?
        };
        let existing_by_id: HashMap<i32, tokio_postgres::Row> = existing_issues
            .into_iter()
            .filter_map(|row| row.try_get(0).ok().map(|id: i32| (id, row)))
            .collect();

        // Recreate deleted issues
        if let Some(deleted) = state.get(DELETED_ISSUES_KEY).and_then(|v| v.as_array()) {
            for deleted_issue in deleted {
                let deleted_id = issue_state_id(deleted_issue)?;
                if !existing_by_id.contains_key(&deleted_id) {
                    let issue_number = issue_state_number(deleted_issue);
                    let position = deleted_issue
                        .get("position")
                        .and_then(|v| v.as_i64())
                        .unwrap_or(1);
                    tx
                        .execute(
                            "INSERT INTO issues (id, thread_id, issue_number, status, created_at, position) VALUES ($1, $2, $3, 'unread', NOW(), $4)",
                            &[&deleted_id, &thread_id, &issue_number, &(position as i32)],
                        )
                        .await
                        .map_err(db::query_error)?;
                }
            }
        }

        // Restore changed issues
        if let Some(changes) = state.get(ISSUE_CHANGES_KEY).and_then(|v| v.as_array()) {
            for ch in changes {
                let issue_id = issue_state_id(ch)?;
                let issue_number = issue_state_number(ch);
                let status = ch
                    .get("status")
                    .and_then(|v| v.as_str())
                    .unwrap_or("unread");
                let read_at = ch.get("read_at").and_then(|v| v.as_str());
                let position = ch.get("position").and_then(|v| v.as_i64()).unwrap_or(1);
                let catalog_issue_id = ch.get("catalog_issue_id").and_then(|v| v.as_i64());
                // Python only rewrites the catalog link when the snapshot
                // recorded the key (issue #3226). A missing key must preserve
                // the existing link; an explicit JSON null must clear it.
                let has_catalog_issue_id = ch.get("catalog_issue_id").is_some();

                tx
                    .execute(
                        "INSERT INTO issues (id, thread_id, issue_number, status, read_at, created_at, position, catalog_issue_id)
                         VALUES ($1, $2, $3, $4, $5::text::timestamptz, NOW(), $6, $7)
                         ON CONFLICT (id) DO UPDATE SET issue_number = $3, status = $4,
                             read_at = $5::text::timestamptz, position = $6,
                             catalog_issue_id = CASE WHEN $8::boolean THEN $7 ELSE issues.catalog_issue_id END",
                        &[
                            &issue_id,
                            &thread_id,
                            &issue_number,
                            &status,
                            &read_at,
                            &(position as i32),
                            &catalog_issue_id,
                            &has_catalog_issue_id,
                        ],
                    )
                    .await
                    .map_err(db::query_error)?;
            }
        }

        // Delete created issues
        if let Some(created) = state.get(CREATED_ISSUES_KEY).and_then(|v| v.as_array()) {
            let created_ids: Vec<i32> = created
                .iter()
                .filter_map(|c| c.get("id").and_then(|v| v.as_i64()))
                .filter_map(|v| i32::try_from(v).ok())
                .collect();
            if !created_ids.is_empty() {
                tx.execute("DELETE FROM issues WHERE id = ANY($1)", &[&created_ids])
                    .await
                    .map_err(db::query_error)?;
            }
        }

        // Restore the captured effective thread rating, including an explicit null.
        // Older snapshots without this key must leave the existing value alone.
        if let Some(value) = state.get("last_rating") {
            let last_rating = value.as_f64();
            tx.execute(
                "UPDATE threads SET last_rating = $1 WHERE id = $2 AND user_id = $3",
                &[&last_rating, &thread_id, &user_id],
            )
            .await
            .map_err(db::query_error)?;
        }

        // Restore thread counters from state
        if let Some(total_issues) = state.get("total_issues").and_then(|v| v.as_i64()) {
            tx.execute(
                "UPDATE threads SET total_issues = $1 WHERE id = $2 AND user_id = $3",
                &[&(total_issues as i32), &thread_id, &user_id],
            )
            .await
            .map_err(db::query_error)?;
        }
        if let Some(next_unread_issue_id) =
            state.get("next_unread_issue_id").and_then(|v| v.as_i64())
        {
            tx.execute(
                "UPDATE threads SET next_unread_issue_id = $1 WHERE id = $2 AND user_id = $3",
                &[&(next_unread_issue_id as i32), &thread_id, &user_id],
            )
            .await
            .map_err(db::query_error)?;
        }
        if let Some(reading_progress) = state.get("reading_progress").and_then(|v| v.as_str()) {
            tx.execute(
                "UPDATE threads SET reading_progress = $1 WHERE id = $2 AND user_id = $3",
                &[&reading_progress, &thread_id, &user_id],
            )
            .await
            .map_err(db::query_error)?;
        }
        if let Some(issues_remaining) = state.get("issues_remaining").and_then(|v| v.as_i64()) {
            tx.execute(
                "UPDATE threads SET issues_remaining = $1 WHERE id = $2 AND user_id = $3",
                &[&(issues_remaining as i32), &thread_id, &user_id],
            )
            .await
            .map_err(db::query_error)?;
        }
        // A rating that read the last issue completes the series. Undo must
        // reactivate it, or it stays out of the queue and the Roll pool (#6026).
        if let Some(status) = state.get("status").and_then(|v| v.as_str()) {
            tx.execute(
                "UPDATE threads SET status = $1 WHERE id = $2 AND user_id = $3",
                &[&status, &thread_id, &user_id],
            )
            .await
            .map_err(db::query_error)?;
        }
        if let Some(manual) = state
            .get("queue_position_is_manual")
            .and_then(|v| v.as_bool())
        {
            tx.execute(
                "UPDATE threads SET queue_position_is_manual = $1 WHERE id = $2 AND user_id = $3",
                &[&manual, &thread_id, &user_id],
            )
            .await
            .map_err(db::query_error)?;
        }
        // The writer records the preimage including an explicit null.
        if let Some(value) = state.get("last_activity_at") {
            tx.execute(
                "UPDATE threads SET last_activity_at = $1::text::timestamptz WHERE id = $2 AND user_id = $3",
                &[&value.as_str(), &thread_id, &user_id],
            )
            .await
            .map_err(db::query_error)?;
        }

        return Ok(());
    }

    // Counter-only thread (no issue tracking): just update thread fields
    if pre_loaded_thread.is_some() {
        // Update thread from state
        if let Some(title) = state.get("title").and_then(|v| v.as_str()) {
            tx.execute(
                "UPDATE threads SET title = $1 WHERE id = $2 AND user_id = $3",
                &[&title, &thread_id, &user_id],
            )
            .await
            .map_err(db::query_error)?;
        }
        if let Some(issues_remaining) = state.get("issues_remaining").and_then(|v| v.as_i64()) {
            tx.execute(
                "UPDATE threads SET issues_remaining = $1 WHERE id = $2 AND user_id = $3",
                &[&(issues_remaining as i32), &thread_id, &user_id],
            )
            .await
            .map_err(db::query_error)?;
        }
    }

    Ok(())
}

/// The undone rating event a snapshot links back to.
const TARGET_EVENT_SQL: &str =
    "SELECT thread_id, selected_thread_id, die, die_after, rating, issue_id, issue_number
    FROM events WHERE id = $1 AND user_id = $2";

/// Record an owner-scoped undo event with the restored die step (#5380).
///
/// Corrections are keyed by the event/operation they reverse, not by any
/// reading-session linkage.
///
/// Mirrors Python `UndoSnapshotRepository.create_undo_event`: the undone
/// event's references are preserved, `die` records the post-action step being
/// undone, and `die_after` records the restored pre-action die. Every die
/// projection (session ladder, owner-scoped next roll, Roll bootstrap) resolves
/// the current die from the newest `rate`/`snooze`/`undo` event that carries a
/// `die_after`, so an undo event without one leaves the die stuck at the
/// post-rating step.
async fn record_undo_event(
    tx: &tokio_postgres::Transaction<'_>,
    user_id: i32,
    snapshot_id: i32,
    snapshot_event_id: Option<i32>,
    snapshot_session_state: &Option<Value>,
) -> Result<(), ApiError> {
    let target = match snapshot_event_id {
        Some(event_id) => tx
            .query_opt(TARGET_EVENT_SQL, &[&event_id, &user_id])
            .await
            .map_err(db::tx_error)?,
        None => None,
    };
    let target_ref = target.as_ref();
    let read_target = |index: usize| -> Option<i32> {
        target_ref.and_then(|row| row.try_get::<_, Option<i32>>(index).ok().flatten())
    };
    // Python: `restored_die = session_state["current_die"]`, falling back to
    // the undone event's pre-step `die`.
    let restored_die: Option<i32> = snapshot_session_state
        .as_ref()
        .and_then(|state| state.get("current_die").and_then(Value::as_i64))
        .and_then(|value| i32::try_from(value).ok())
        .or_else(|| read_target(2));
    // Python: `die = target_event.die_after` (the step being undone).
    let undone_die_after: Option<i32> = read_target(3);
    let rating: Option<f64> =
        target_ref.and_then(|row| row.try_get::<_, Option<f64>>(4).ok().flatten());
    let issue_id: Option<i32> = read_target(5);
    let issue_number: Option<String> =
        target_ref.and_then(|row| row.try_get::<_, Option<String>>(6).ok().flatten());

    let mut context = json!({"snapshot_id": snapshot_id});
    let automatic_die_after: Option<i32> = snapshot_session_state
        .as_ref()
        .and_then(|state| state.get("automatic_die").and_then(Value::as_i64))
        .and_then(|value| i32::try_from(value).ok());
    if let Some(automatic_die) = automatic_die_after {
        // Python preserves the suspended automatic die on the undo event.
        context["automatic_die_after"] = json!(automatic_die);
    }

    // `clock_timestamp()` is evaluated at insert time, after the undo has
    // waited on the per-reader lock. `NOW()` would freeze at transaction start
    // (before that wait) and a dice command that ran while we waited stamps its
    // event with `clock_timestamp()`; because dice projections order by
    // timestamp before id, such an event would wrongly win over the restored
    // die recorded by this undo.
    tx.execute(
        "INSERT INTO events
            (user_id, type, timestamp, thread_id, selected_thread_id,
             die, die_after, rating, issue_id, issue_number, context, undo_snapshot_id, automatic_die_after)
         VALUES ($1, 'undo', clock_timestamp(), $2, $3, $4, $5, $6, $7, $8, $9::text::json, $10, $11)",
        &[
            &user_id,
            &read_target(0),
            &read_target(1),
            &undone_die_after,
            &restored_die,
            &rating,
            &issue_id,
            &issue_number,
            &context.to_string(),
            &snapshot_id,
            &automatic_die_after,
        ],
    )
    .await
    .map_err(db::tx_error)?;
    Ok(())
}

/// Mark the exact rating and its companion Roll dice event as ineffective.
/// Keep both original events (and their original ratings) for History and
/// idempotency; only effective-rating projections ignore the marked events.
async fn invalidate_rating_events(
    tx: &tokio_postgres::Transaction<'_>,
    user_id: i32,
    event_id: i32,
    snapshot_id: i32,
) -> Result<(), ApiError> {
    tx.execute(
        "WITH target AS (
             SELECT id, thread_id, issue_id, issue_command_key
             FROM events WHERE id = $1 AND user_id = $2
         )
         UPDATE events e SET undone_by_snapshot_id = $3::int,
             context = (COALESCE(e.context::jsonb, '{}'::jsonb)
                        || jsonb_build_object('undone_by_snapshot_id', $3::int))::json
         FROM target
         WHERE e.user_id = $2 AND e.type = 'rate'
           AND (e.id = target.id OR (
                e.thread_id = target.thread_id AND e.issue_id = target.issue_id
                AND e.dice_command_key =
                    'roll-rating-' || target.thread_id || '-' ||
                    target.issue_command_key
           ))",
        &[&event_id, &user_id, &snapshot_id],
    )
    .await
    .map_err(db::tx_error)?;
    Ok(())
}

/// Delete a delta snapshot after applying.
async fn delete_delta_snapshot(
    tx: &tokio_postgres::Transaction<'_>,
    snapshot_id: i32,
) -> Result<(), ApiError> {
    tx.execute("DELETE FROM snapshots WHERE id = $1", &[&snapshot_id])
        .await
        .map_err(db::query_error)?;
    Ok(())
}

/// OpenAPI document for the undo apply surface.
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(sessionless::undo_snapshot_documentation),
    modifiers(&UndoApplySecurityAddon)
)]
pub struct UndoApplyApi;

struct UndoApplySecurityAddon;

impl utoipa::Modify for UndoApplySecurityAddon {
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

#[cfg(test)]
mod tests {
    use super::*;
    use utoipa::OpenApi;

    /// #3230: the session-keyed restore route stays out of the canonical
    /// contract; only the event-keyed correction is published.
    #[test]
    fn session_keyed_undo_route_is_not_in_the_canonical_openapi() {
        let document = serde_json::to_value(UndoApplyApi::openapi()).expect("openapi");
        let paths = document["paths"].as_object().expect("paths");
        assert!(
            !paths.contains_key("/api/v2/undo/{session_id}/snapshots/{snapshot_id}/restore"),
            "session-keyed undo restore must not be published"
        );
        assert!(
            paths.contains_key("/api/v2/undo/snapshots/{snapshot_id}/restore"),
            "event-keyed undo restore must stay published"
        );
    }
}
