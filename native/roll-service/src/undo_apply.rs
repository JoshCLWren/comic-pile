//! Native same-path undo apply snapshot (#4839, parent #4335).
//!
//! Migrates `POST /api/undo/{session_id}/undo/{snapshot_id}` and
//! `POST /api/v1/undo/{session_id}/undo/{snapshot_id}` to the native
//! Rust router with identical method/path and wire contract.
//!
//! Wire parity with Python `undo_to_snapshot` (`app/api/undo.py`):
//!
//! * Ownership: session and snapshot must belong to the authenticated user (404 if not found or foreign).
//! * #3230: only per-action delta evidence may be applied. Session-start/full
//!   snapshots are retired restore-to-start points and answer as missing
//!   snapshots without mutating anything; delta evidence is keyed by its
//!   owner and rating event and expires 90 days after creation. The session
//!   path segment remains only for wire compatibility until #5886 deletes
//!   this route and its clients.
//! * Returns full SessionResponse with restored state.
//! * Deadlock retry handling (3 attempts with exponential backoff).
//! * Delta snapshots are deleted after successful application.
//!
//! This is the most complex operation as it involves:
//! - Session ownership verification
//! - Snapshot ownership and explicit delta-identity detection
//! - Delta snapshot: restores only changed state from a rating event; the
//!   full-snapshot replay branch is deleted (#3230) — see `live_delta_payload`
//! - Event issue reference cleanup for counter-only threads
//! - Undo event recording
//! - Delta snapshot deletion after apply
//! - Pre-computed response values to avoid post-commit MissingGreenlet

#![forbid(unsafe_code)]

use crate::{
    auth::AuthenticatedUser, db, reading_session::automatic_die_after, ApiError, AppState,
};
use axum::{
    extract::{Path, State},
    http::StatusCode,
    Json,
};
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Arc;
use utoipa::ToSchema;

/// Full session response matching Python SessionResponse.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct UndoApplyResponse {
    pub id: i32,
    pub started_at: String,
    pub ended_at: Option<String>,
    pub start_die: i32,
    pub manual_die: Option<i32>,
    pub user_id: i32,
    pub ladder_path: String,
    pub active_thread: Option<SessionActiveThread>,
    pub current_die: i32,
    pub last_rolled_result: Option<i32>,
    pub has_restore_point: bool,
    pub snapshot_count: i32,
    pub snoozed_thread_ids: Vec<i32>,
    pub snoozed_threads: Vec<SessionThreadSummary>,
    pub skipped_thread_ids: Vec<i32>,
    pub skipped_threads: Vec<SessionThreadSummary>,
    pub pending_thread_id: Option<i32>,
    pub timezone: Option<String>,
    pub reading_bandwidth: Option<String>,
    pub reading_intent: Option<String>,
    pub reading_mode_source: Option<String>,
    pub reading_mode_suggested: bool,
    pub bandwidth: Option<SessionBandwidthState>,
    pub intent: Option<SessionIntentState>,
}

/// Active thread projection.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct SessionActiveThread {
    pub id: i32,
    pub title: String,
    pub issues_remaining: i32,
    pub queue_position: i32,
    pub last_rolled_result: Option<i32>,
    pub total_issues: Option<i32>,
    pub reading_progress: Option<String>,
    pub issues_read: Option<i32>,
    pub last_rating: Option<f64>,
    pub tags: Vec<SessionTag>,
    pub issue_id: Option<i32>,
    pub issue_number: Option<String>,
    pub next_issue_id: Option<i32>,
    pub next_issue_number: Option<String>,
}

/// Compact thread summary.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct SessionThreadSummary {
    pub id: i32,
    pub title: String,
}

/// Direct visible tag.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct SessionTag {
    pub id: i32,
    pub name: String,
    pub normalized_name: String,
    pub scope: String,
    pub owner_user_id: Option<i32>,
    pub color: String,
    pub created_at: String,
    pub updated_at: String,
}

/// Canonical bandwidth state.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct SessionBandwidthState {
    pub predicted_bandwidth: Option<String>,
    pub active_bandwidth: Option<String>,
    pub confidence: Option<f64>,
    pub source: Option<String>,
    pub mode_version: Option<String>,
}

/// Canonical intent state.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct SessionIntentState {
    pub predicted_intent: Option<String>,
    pub active_intent: Option<String>,
    pub confidence: Option<f64>,
    pub source: Option<String>,
    pub mode_version: Option<String>,
}

const SESSION_OWNERSHIP_SQL: &str = "SELECT id, to_char(started_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"'), to_char(ended_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"'), start_die, manual_die, user_id, pending_thread_id, timezone, reading_bandwidth, reading_intent, reading_mode_source, reading_mode_suggested, predicted_bandwidth, active_bandwidth, bandwidth_confidence, bandwidth_source, bandwidth_version, predicted_intent, active_intent, intent_confidence, intent_source, intent_version, snoozed_thread_ids, pending_issue_id, to_char(pending_thread_updated_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"'), skipped_thread_ids FROM sessions WHERE id = $1 AND user_id = $2";
// Live delta identity (#3230): writer-stamped classification
// (`snapshot_kind = 'delta'`, `schema_version = 2`), the corrected event
// (`event_id` NOT NULL; dangling references fail the binding join below),
// and an unexpired `expires_at` (NULL never matches `> NOW()`). A payload
// claiming `_version = 2` alone is not identity (see `live_delta_payload`).
const SNAPSHOT_SQL: &str = "SELECT id, event_id, thread_states, session_state, snapshot_kind FROM snapshots WHERE id = $1 AND user_id = $2 AND snapshot_kind = 'delta' AND schema_version = 2 AND event_id IS NOT NULL AND expires_at > NOW()";
const LATEST_DELTA_SQL: &str = "SELECT id FROM snapshots WHERE user_id = $1 AND snapshot_kind = 'delta' AND schema_version = 2 AND event_id IS NOT NULL AND expires_at > NOW() ORDER BY created_at DESC, id DESC LIMIT 1";
const SNAPSHOT_COUNT_SQL: &str = "SELECT count(*)::int FROM snapshots WHERE user_id = $1 AND snapshot_kind = 'delta' AND schema_version = 2 AND event_id IS NOT NULL AND expires_at > NOW()";
// Referenced-event binding: the event must exist, belong to the owner, and
// carry no contradictory session link. New writers are sessionless (NULL
// linkage binds via the owner); any stamped session must be the requested one.
const EVENT_BINDING_SQL: &str = "SELECT 1 FROM snapshots s JOIN events e ON e.id = s.event_id WHERE s.id = $1 AND s.user_id = $2 AND e.user_id = $2 AND (s.session_id IS NULL OR s.session_id = $3) AND (e.session_id IS NULL OR e.session_id = $3)";
const LADDER_SQL: &str = "SELECT die_after FROM events WHERE session_id = $1 AND type IN ('rate','snooze','undo') AND die_after IS NOT NULL ORDER BY timestamp ASC, id ASC";
const CURRENT_DIE_SQL: &str = "SELECT die_after, context::text FROM events WHERE session_id = $1 AND type IN ('rate','snooze','undo') AND die_after IS NOT NULL ORDER BY timestamp DESC, id DESC LIMIT 1";
const LATEST_ACTION_SQL: &str = "SELECT type, selected_thread_id, result FROM events WHERE session_id = $1 AND type IN ('roll','rate','snooze','rolled_but_skipped') ORDER BY timestamp DESC, id DESC LIMIT 1";
const PENDING_THREAD_SQL: &str = "SELECT id, title, issues_remaining, total_issues, reading_progress, next_unread_issue_id, user_id FROM threads WHERE id = $1 AND user_id = $2";
const ROLLED_THREAD_SQL: &str = "SELECT id, title, issues_remaining, total_issues, reading_progress, next_unread_issue_id, user_id FROM threads WHERE id = $1";
const UNREAD_COUNT_SQL: &str =
    "SELECT count(*)::int FROM issues WHERE thread_id = $1 AND status = 'unread' AND merged_into_issue_id IS NULL";
const NEXT_ISSUE_SQL: &str = "SELECT id, issue_number FROM issues WHERE id = $1";
const TAGS_SQL: &str = "SELECT tag.id, tag.name, tag.normalized_name, tag.scope, tag.owner_user_id, tag.color, to_char(tag.created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"'), to_char(tag.updated_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"') FROM tag_assignments assignment JOIN tags tag ON tag.id = assignment.tag_id WHERE assignment.target_type = 'Thread' AND assignment.target_id = $1 AND (tag.scope = 'global' OR tag.owner_user_id = $2) ORDER BY tag.scope DESC, tag.normalized_name ASC";
const QUEUE_POSITION_SQL: &str = "SELECT seq::int FROM (SELECT id, row_number() OVER (ORDER BY is_blocked ASC, queue_position ASC, id ASC) AS seq FROM threads WHERE user_id = $1 AND status = 'active' AND queue_position >= 1) ranked WHERE id = $2";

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
// read unprefixed names, so undo never restored queue order or blocked flags.
const QUEUE_CHANGES_KEY: &str = "_queue_changes";
const BLOCKED_CHANGES_KEY: &str = "_blocked_changes";

fn not_found() -> ApiError {
    ApiError::with_status(StatusCode::NOT_FOUND, "Session not found".to_string())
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

fn normalize_bandwidth_level(value: Option<&str>) -> Option<String> {
    match value {
        Some("light" | "balanced" | "deep") => value.map(str::to_owned),
        _ => None,
    }
}

fn normalize_intent_level(value: Option<&str>) -> Option<String> {
    match value {
        Some("balanced" | "momentum" | "familiar" | "explore" | "random") => {
            value.map(str::to_owned)
        }
        _ => None,
    }
}

fn normalize_source(value: Option<&str>) -> Option<String> {
    match value {
        Some("inferred" | "manual" | "snooze" | "quiz") => value.map(str::to_owned),
        _ => None,
    }
}

fn normalize_confidence(value: Option<f64>) -> Option<f64> {
    value.filter(|confidence| (0.0..=1.0).contains(confidence))
}

fn bandwidth_state(
    predicted: Option<&str>,
    active: Option<&str>,
    confidence: Option<f64>,
    source: Option<&str>,
    version: Option<&str>,
) -> SessionBandwidthState {
    SessionBandwidthState {
        predicted_bandwidth: normalize_bandwidth_level(predicted),
        active_bandwidth: normalize_bandwidth_level(active),
        confidence: normalize_confidence(confidence),
        source: normalize_source(source),
        mode_version: version.map(str::to_owned),
    }
}

fn intent_state(
    predicted: Option<&str>,
    active: Option<&str>,
    confidence: Option<f64>,
    source: Option<&str>,
    version: Option<&str>,
) -> SessionIntentState {
    SessionIntentState {
        predicted_intent: normalize_intent_level(predicted),
        active_intent: normalize_intent_level(active),
        confidence: normalize_confidence(confidence),
        source: normalize_source(source),
        mode_version: version.map(str::to_owned),
    }
}

/// Python `build_ladder_path`: start die plus chronological die-after values.
pub(crate) fn ladder_path(start_die: i32, die_after: &[i32]) -> String {
    let mut parts = vec![start_die.to_string()];
    parts.extend(die_after.iter().map(i32::to_string));
    parts.join(" → ")
}

/// Python `get_current_die` resolution.
pub(crate) fn current_die(
    manual_die: Option<i32>,
    latest: Option<(i32, &Value)>,
    start_die: i32,
) -> i32 {
    if let Some((die_after, context)) = latest {
        return automatic_die_after(die_after, context);
    }
    manual_die.filter(|value| *value != 0).unwrap_or(start_die)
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

/// Apply a snapshot's `session_state` to the in-memory session projection.
///
/// Only the session-mode fields (bandwidth and intent) are restored. The die,
/// pending offer and temporary snoozes are not session state any more (#6026):
/// the die is event-derived and the undo event records the restored step,
/// snoozes are browser-owned, and resurrecting an undone rating's pending offer
/// made the next Roll snooze that series and step the die up.
fn apply_session_state(session: &mut SessionState, sess_state: &Value) {
    // Restore ephemeral bandwidth/intent from session state
    if let Some(predicted_bandwidth) = sess_state
        .get("predicted_bandwidth")
        .and_then(|v| v.as_str())
    {
        session.predicted_bandwidth = Some(predicted_bandwidth.to_string());
    }
    if let Some(active_bandwidth) = sess_state.get("active_bandwidth").and_then(|v| v.as_str()) {
        session.active_bandwidth = Some(active_bandwidth.to_string());
    }
    if let Some(bandwidth_confidence) = sess_state
        .get("bandwidth_confidence")
        .and_then(|v| v.as_f64())
    {
        session.bandwidth_confidence = Some(bandwidth_confidence);
    }
    if let Some(bandwidth_source) = sess_state.get("bandwidth_source").and_then(|v| v.as_str()) {
        session.bandwidth_source = Some(bandwidth_source.to_string());
    }
    if let Some(bandwidth_version) = sess_state.get("bandwidth_version").and_then(|v| v.as_str()) {
        session.bandwidth_version = Some(bandwidth_version.to_string());
    }
    if let Some(predicted_intent) = sess_state.get("predicted_intent").and_then(|v| v.as_str()) {
        session.predicted_intent = Some(predicted_intent.to_string());
    }
    if let Some(active_intent) = sess_state.get("active_intent").and_then(|v| v.as_str()) {
        session.active_intent = Some(active_intent.to_string());
    }
    if let Some(intent_confidence) = sess_state.get("intent_confidence").and_then(|v| v.as_f64()) {
        session.intent_confidence = Some(intent_confidence);
    }
    if let Some(intent_source) = sess_state.get("intent_source").and_then(|v| v.as_str()) {
        session.intent_source = Some(intent_source.to_string());
    }
    if let Some(intent_version) = sess_state.get("intent_version").and_then(|v| v.as_str()) {
        session.intent_version = Some(intent_version.to_string());
    }
}

/// Persist the restored session row so the restored state survives reload.
///
/// Python applies the snapshot to the ORM session and commits it; the native
/// port must write the same columns back inside the same transaction.
async fn persist_restored_session(
    tx: &tokio_postgres::Transaction<'_>,
    session: &SessionState,
) -> Result<(), ApiError> {
    tx.execute(
        "UPDATE sessions SET
             start_die = $3,
             manual_die = $4,
             pending_thread_id = $5,
             pending_issue_id = $6,
             pending_thread_updated_at = $7::text::timestamptz,
             ended_at = $8::text::timestamptz,
             snoozed_thread_ids = $9::text::json,
             skipped_thread_ids = $10::text::json,
             predicted_bandwidth = $11,
             active_bandwidth = $12,
             bandwidth_confidence = $13,
             bandwidth_source = $14,
             bandwidth_version = $15,
             predicted_intent = $16,
             active_intent = $17,
             intent_confidence = $18,
             intent_source = $19,
             intent_version = $20
         WHERE id = $1 AND user_id = $2",
        &[
            &session.id,
            &session.user_id,
            &session.start_die,
            &session.manual_die,
            &session.pending_thread_id,
            &session.pending_issue_id,
            &session.pending_thread_updated_at,
            &session.ended_at,
            &Value::Array(
                session
                    .snoozed_thread_ids
                    .iter()
                    .map(|id| json!(id))
                    .collect(),
            )
            .to_string(),
            &Value::Array(
                session
                    .skipped_thread_ids
                    .iter()
                    .map(|id| json!(id))
                    .collect(),
            )
            .to_string(),
            &session.predicted_bandwidth,
            &session.active_bandwidth,
            &session.bandwidth_confidence,
            &session.bandwidth_source,
            &session.bandwidth_version,
            &session.predicted_intent,
            &session.active_intent,
            &session.intent_confidence,
            &session.intent_source,
            &session.intent_version,
        ],
    )
    .await
    .map_err(db::tx_error)?;
    Ok(())
}

/// Apply a delta (rating) snapshot.
async fn apply_delta_snapshot(
    tx: &tokio_postgres::Transaction<'_>,
    session: &mut SessionState,
    snapshot_thread_states: &Value,
    snapshot_session_state: &Option<Value>,
    user_id: i32,
) -> Result<(), ApiError> {
    let empty_map = serde_json::Map::new();
    let thread_states = snapshot_thread_states.as_object().unwrap_or(&empty_map);

    // Handle queue position changes
    if let Some(queue_changes) = thread_states
        .get(QUEUE_CHANGES_KEY)
        .and_then(|v| v.as_object())
    {
        let mut changes: HashMap<i32, i32> = HashMap::new();
        for (thread_id_str, old_position) in queue_changes {
            if let (Ok(tid), Some(pos)) = (thread_id_str.parse::<i32>(), old_position.as_i64()) {
                changes.insert(tid, pos as i32);
            }
        }
        if !changes.is_empty() {
            for (tid, pos) in changes {
                tx.execute(
                    "UPDATE threads SET queue_position = $1 WHERE id = $2 AND user_id = $3",
                    &[&pos, &tid, &user_id],
                )
                .await
                .map_err(db::query_error)?;
            }
        }
    }

    // Handle blocked state changes
    if let Some(blocked_changes) = thread_states
        .get(BLOCKED_CHANGES_KEY)
        .and_then(|v| v.as_object())
    {
        for (thread_id_str, old_value) in blocked_changes {
            if let (Ok(tid), Some(blocked)) = (thread_id_str.parse::<i32>(), old_value.as_bool()) {
                tx.execute(
                    "UPDATE threads SET is_blocked = $1 WHERE id = $2 AND user_id = $3",
                    &[&blocked, &tid, &user_id],
                )
                .await
                .map_err(db::query_error)?;
            }
        }
    }

    // Restore threads from delta state
    let restore_thread_ids: Vec<i32> = thread_states
        .keys()
        .filter_map(|k| {
            let tid = k.parse::<i32>().ok()?;
            if !k.starts_with('_') {
                Some(tid)
            } else {
                None
            }
        })
        .collect();

    if !restore_thread_ids.is_empty() {
        let threads_rows = tx
            .query(
                "SELECT id, title, issues_remaining, total_issues, reading_progress, next_unread_issue_id, user_id FROM threads WHERE id = ANY($1)",
                &[&restore_thread_ids],
            )
            .await
            .map_err(db::query_error)?;
        let mut threads_by_id: HashMap<i32, tokio_postgres::Row> = HashMap::new();
        for row in threads_rows {
            let tid: i32 = row.try_get(0).map_err(|e| {
                tracing::debug!(
                    error_kind = crate::error_kind(&e),
                    "preserved underlying error before mapping"
                );
                internal()
            })?;
            threads_by_id.insert(tid, row);
        }

        for (thread_id_str, state_val) in thread_states {
            if thread_id_str.starts_with('_') {
                continue;
            }
            let tid: i32 = thread_id_str.parse().map_err(|_| internal())?;
            let thread = threads_by_id.get(&tid).cloned();

            restore_thread_from_state(tx, tid, state_val, user_id, thread).await?;
        }
    }

    // Restore session state from delta
    if let Some(sess_state) = snapshot_session_state {
        apply_session_state(session, sess_state);
    }

    Ok(())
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

/// Clear event issue references for counter-only threads.
async fn clear_event_issue_references(
    tx: &tokio_postgres::Transaction<'_>,
    session_id: i32,
    counter_thread_ids: &[i32],
) -> Result<(), ApiError> {
    if counter_thread_ids.is_empty() {
        return Ok(());
    }
    tx.execute(
        "UPDATE events SET issue_number = NULL WHERE session_id = $1 AND thread_id = ANY($2)",
        &[&session_id, &counter_thread_ids],
    )
    .await
    .map_err(db::query_error)?;
    Ok(())
}

/// The undone rating event a snapshot links back to.
const TARGET_EVENT_SQL: &str =
    "SELECT thread_id, selected_thread_id, die, die_after, rating, issue_id, issue_number
    FROM events WHERE id = $1 AND user_id = $2";

/// Record an undo event with the restored die step (#5380).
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
    session_id: i32,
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
    if let Some(automatic_die) = snapshot_session_state
        .as_ref()
        .and_then(|state| state.get("automatic_die").and_then(Value::as_i64))
    {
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
            (user_id, session_id, type, timestamp, thread_id, selected_thread_id,
             die, die_after, rating, issue_id, issue_number, context)
         VALUES ($1, $2, 'undo', clock_timestamp(), $3, $4, $5, $6, $7, $8, $9, $10::text::json)",
        &[
            &user_id,
            &session_id,
            &read_target(0),
            &read_target(1),
            &undone_die_after,
            &restored_die,
            &rating,
            &issue_id,
            &issue_number,
            &context.to_string(),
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
             SELECT id, thread_id, issue_id, context
             FROM events WHERE id = $1 AND user_id = $2
         )
         UPDATE events e
         SET context = (COALESCE(e.context::jsonb, '{}'::jsonb)
                        || jsonb_build_object('undone_by_snapshot_id', $3::int))::json
         FROM target
         WHERE e.user_id = $2 AND e.type = 'rate'
           AND (e.id = target.id OR (
                e.thread_id = target.thread_id AND e.issue_id = target.issue_id
                AND e.context->>'dice_command_key' =
                    'roll-rating-' || target.thread_id || '-' ||
                    (target.context->>'issue_command_key')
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

/// Minimal session state for undo apply.
#[derive(Debug)]
struct SessionState {
    id: i32,
    started_at: String,
    ended_at: Option<String>,
    start_die: i32,
    manual_die: Option<i32>,
    user_id: i32,
    pending_thread_id: Option<i32>,
    pending_issue_id: Option<i32>,
    pending_thread_updated_at: Option<String>,
    skipped_thread_ids: Vec<i32>,
    timezone: Option<String>,
    reading_bandwidth: Option<String>,
    reading_intent: Option<String>,
    reading_mode_source: Option<String>,
    reading_mode_suggested: bool,
    predicted_bandwidth: Option<String>,
    active_bandwidth: Option<String>,
    bandwidth_confidence: Option<f64>,
    bandwidth_source: Option<String>,
    bandwidth_version: Option<String>,
    predicted_intent: Option<String>,
    active_intent: Option<String>,
    intent_confidence: Option<f64>,
    intent_source: Option<String>,
    intent_version: Option<String>,
    snoozed_thread_ids: Vec<i32>,
}

/// `POST /api/undo/{session_id}/undo/{snapshot_id}` and
/// `POST /api/v1/undo/{session_id}/undo/{snapshot_id}`.
pub async fn undo_to_snapshot(
    Path((session_id, snapshot_id)): Path<(i32, i32)>,
    user: AuthenticatedUser,
    State(state): State<Arc<AppState>>,
) -> Result<Json<UndoApplyResponse>, ApiError> {
    // Deadlock retry handling (matching Python)
    const MAX_RETRIES: u32 = 3;
    const INITIAL_DELAY_MS: u64 = 100;

    for attempt in 0..MAX_RETRIES {
        let mut pending = db::checkout(&state).await?;
        let tx = pending
            .build_transaction()
            .start()
            .await
            .map_err(db::tx_error)?;

        // Undo persists the whole restored session row (pending offer, snoozes,
        // die fallbacks). Serialize against offer/reset/rating writes with the
        // same per-reader advisory lock they take -- before reading the session
        // or snapshot and held through commit -- so a concurrent tab cannot save
        // a newer offer that this whole-session write then overwrites. It is the
        // first statement in the transaction, so no row lock precedes it.
        tx.query_one(
            "SELECT pg_advisory_xact_lock($1::bigint)",
            &[&(user.id() as i64)],
        )
        .await
        .map_err(db::query_error)?;

        let result = async {
            // Get session with ownership check
            let session_row = tx
                .query_opt(SESSION_OWNERSHIP_SQL, &[&session_id, &user.id()])
                .await
                .map_err(db::tx_error)?
                .ok_or_else(not_found)?;

            let mut session = SessionState {
                id: session_id,
                started_at: session_row.try_get(1).map_err(|e| {
                    tracing::debug!(
                        error_kind = crate::error_kind(&e),
                        "preserved underlying error before mapping"
                    );
                    internal()
                })?,
                ended_at: session_row.try_get(2).ok().flatten(),
                start_die: session_row.try_get(3).map_err(|e| {
                    tracing::debug!(
                        error_kind = crate::error_kind(&e),
                        "preserved underlying error before mapping"
                    );
                    internal()
                })?,
                manual_die: session_row.try_get(4).ok().flatten(),
                user_id: session_row.try_get(5).map_err(|e| {
                    tracing::debug!(
                        error_kind = crate::error_kind(&e),
                        "preserved underlying error before mapping"
                    );
                    internal()
                })?,
                pending_thread_id: session_row.try_get(6).ok().flatten(),
                pending_issue_id: session_row.try_get(23).ok().flatten(),
                pending_thread_updated_at: session_row.try_get(24).ok().flatten(),
                skipped_thread_ids: {
                    let raw: Option<Value> = session_row.try_get(25).map_err(|e| {
                        tracing::debug!(
                            error_kind = crate::error_kind(&e),
                            "preserved underlying error before mapping"
                        );
                        internal()
                    })?;
                    json_id_list(raw)
                },
                timezone: session_row.try_get(7).ok().flatten(),
                reading_bandwidth: session_row.try_get(8).ok().flatten(),
                reading_intent: session_row.try_get(9).ok().flatten(),
                reading_mode_source: session_row.try_get(10).ok().flatten(),
                reading_mode_suggested: session_row.try_get(11).ok().flatten().unwrap_or(false),
                predicted_bandwidth: session_row.try_get(12).ok().flatten(),
                active_bandwidth: session_row.try_get(13).ok().flatten(),
                bandwidth_confidence: session_row.try_get(14).ok().flatten(),
                bandwidth_source: session_row.try_get(15).ok().flatten(),
                bandwidth_version: session_row.try_get(16).ok().flatten(),
                predicted_intent: session_row.try_get(17).ok().flatten(),
                active_intent: session_row.try_get(18).ok().flatten(),
                intent_confidence: session_row.try_get(19).ok().flatten(),
                intent_source: session_row.try_get(20).ok().flatten(),
                intent_version: session_row.try_get(21).ok().flatten(),
                // Canonical `snoozed_thread_ids` is a JSON column, not int4[].
                // Decode it as JSON and normalize; a driver decode failure is a
                // real error (never silently dropped into an empty snooze list).
                snoozed_thread_ids: {
                    let raw: Option<Value> = session_row.try_get(22).map_err(|e| {
                        tracing::debug!(
                            error_kind = crate::error_kind(&e),
                            "preserved underlying error before mapping"
                        );
                        internal()
                    })?;
                    json_id_list(raw)
                },
            };

            // Get snapshot
            let snapshot_row = tx
                .query_opt(SNAPSHOT_SQL, &[&snapshot_id, &user.id()])
                .await
                .map_err(db::tx_error)?
                .ok_or_else(snapshot_not_found)?;

            let snapshot_event_id: Option<i32> = snapshot_row.try_get(1).ok().flatten();
            let snapshot_thread_states: Value = snapshot_row.try_get(2).map_err(|e| {
                tracing::debug!(
                    error_kind = crate::error_kind(&e),
                    "preserved underlying error before mapping"
                );
                internal()
            })?;
            let snapshot_session_state: Option<Value> = snapshot_row.try_get(3).ok();

            // #3230: session-start/full snapshots are retired. Only a live
            // per-action delta may be applied: explicit delta identity in SQL
            // (kind + schema version + unexpired) AND a valid delta payload
            // shape here. Anything else — including a `_version = 2` payload
            // carrying full `issue_states` replay fields — is
            // indistinguishable from a missing snapshot and mutates nothing.
            if !live_delta_payload(&snapshot_thread_states) {
                return Err(snapshot_not_found());
            }
            // Event-identity half of the gate, before any projection or
            // invalidation: missing/foreign/cross-session events answer as a
            // missing snapshot and mutate nothing.
            let Some(snapshot_event_id) = snapshot_event_id else {
                return Err(snapshot_not_found());
            };
            let bound_event = tx
                .query_opt(EVENT_BINDING_SQL, &[&snapshot_id, &user.id(), &session_id])
                .await
                .map_err(db::tx_error)?;
            if bound_event.is_none() {
                return Err(snapshot_not_found());
            }
            let latest_delta_row = tx
                .query_opt(LATEST_DELTA_SQL, &[&user.id()])
                .await
                .map_err(db::tx_error)?;
            let latest_delta_id: Option<i32> =
                latest_delta_row.and_then(|row| row.try_get(0).ok().flatten());
            if latest_delta_id != Some(snapshot_id) {
                return Err(conflict_only_latest());
            }

            apply_delta_snapshot(
                &tx,
                &mut session,
                &snapshot_thread_states,
                &snapshot_session_state,
                user.id(),
            )
            .await?;

            // Handle counter-only snapshots - clear event issue references
            let counter_thread_ids: Vec<i32> = snapshot_thread_states
                .as_object()
                .map(|obj| {
                    obj.iter()
                        .filter_map(|(k, v)| {
                            let tid = k.parse::<i32>().ok()?;
                            if v.get(USES_ISSUE_TRACKING_KEY).and_then(|v| v.as_bool())
                                == Some(false)
                            {
                                Some(tid)
                            } else {
                                None
                            }
                        })
                        .collect()
                })
                .unwrap_or_default();
            if !counter_thread_ids.is_empty() {
                clear_event_issue_references(&tx, session_id, &counter_thread_ids).await?;
            }

            // Persist the restored session row so the restored pending offer,
            // snoozes and die fallbacks survive reload (Python commits the ORM
            // session the snapshot mutated).
            persist_restored_session(&tx, &session).await?;

            // Record undo event (carries the restored die step, #5380)
            record_undo_event(
                &tx,
                session_id,
                user.id(),
                snapshot_id,
                Some(snapshot_event_id),
                &snapshot_session_state,
            )
            .await?;

            // Retire the effective rating atomically with restoring progress,
            // recording History and consuming the snapshot. Only live deltas
            // with a bound event reach this point (gate above), so the
            // invalidation and consumption are unconditional.
            invalidate_rating_events(&tx, user.id(), snapshot_event_id, snapshot_id).await?;
            delete_delta_snapshot(&tx, snapshot_id).await?;

            Ok(session)
        }
        .await;

        match result {
            Ok(session) => {
                // Commit the snapshot replay atomically before projecting.
                if let Err(error) = tx.commit().await.map_err(db::tx_error) {
                    let is_deadlock = matches!(&error, ApiError::DeadlockDetected);
                    if is_deadlock && attempt < MAX_RETRIES - 1 {
                        tokio::time::sleep(std::time::Duration::from_millis(
                            INITIAL_DELAY_MS * (2_u64.pow(attempt)),
                        ))
                        .await;
                        continue;
                    }
                    return Err(error);
                }

                // Build response after successful commit
                let connection = db::checkout(&state).await?;

                // Snapshot count
                let snapshot_count: i32 = connection
                    .query_one(SNAPSHOT_COUNT_SQL, &[&user.id()])
                    .await
                    .map_err(db::query_error)?
                    .try_get(0)
                    .map_err(|e| {
                        tracing::debug!(
                            error_kind = crate::error_kind(&e),
                            "preserved underlying error before mapping"
                        );
                        internal()
                    })?;

                // Ladder path
                let ladder_rows = connection
                    .query(LADDER_SQL, &[&session_id])
                    .await
                    .map_err(db::query_error)?;
                let ladder_values: Vec<i32> = ladder_rows
                    .iter()
                    .map(|row| {
                        row.try_get(0).map_err(|e| {
                            tracing::debug!(
                                error_kind = crate::error_kind(&e),
                                "preserved underlying error before mapping"
                            );
                            internal()
                        })
                    })
                    .collect::<Result<_, ApiError>>()?;
                let ladder = ladder_path(session.start_die, &ladder_values);

                // Current die
                let die_row = connection
                    .query_opt(CURRENT_DIE_SQL, &[&session_id])
                    .await
                    .map_err(db::query_error)?;
                let resolved_die = match die_row {
                    Some(row) => {
                        let die_after: i32 = row.try_get(0).map_err(|e| {
                            tracing::debug!(
                                error_kind = crate::error_kind(&e),
                                "preserved underlying error before mapping"
                            );
                            internal()
                        })?;
                        let context_text: Option<String> = row.try_get(1).map_err(|e| {
                            tracing::debug!(
                                error_kind = crate::error_kind(&e),
                                "preserved underlying error before mapping"
                            );
                            internal()
                        })?;
                        let context: Value = context_text
                            .as_deref()
                            .and_then(|text| serde_json::from_str(text).ok())
                            .unwrap_or(Value::Null);
                        current_die(
                            session.manual_die,
                            Some((die_after, &context)),
                            session.start_die,
                        )
                    }
                    None => current_die(session.manual_die, None, session.start_die),
                };

                // Latest action event
                let action_row = connection
                    .query_opt(LATEST_ACTION_SQL, &[&session_id])
                    .await
                    .map_err(db::query_error)?;
                let (action_type, selected_thread_id, roll_result) = match action_row {
                    Some(row) => (
                        row.try_get(0).map_err(|e| {
                            tracing::debug!(
                                error_kind = crate::error_kind(&e),
                                "preserved underlying error before mapping"
                            );
                            internal()
                        })?,
                        row.try_get(1).map_err(|e| {
                            tracing::debug!(
                                error_kind = crate::error_kind(&e),
                                "preserved underlying error before mapping"
                            );
                            internal()
                        })?,
                        row.try_get(2).map_err(|e| {
                            tracing::debug!(
                                error_kind = crate::error_kind(&e),
                                "preserved underlying error before mapping"
                            );
                            internal()
                        })?,
                    ),
                    None => (String::new(), None, None),
                };
                let is_roll = action_type == "roll";

                // Active thread
                let active_candidate: Option<i32> = if session.pending_thread_id.is_some() {
                    session.pending_thread_id
                } else if is_roll {
                    selected_thread_id
                } else {
                    None
                };
                let active_thread = match active_candidate {
                    None => None,
                    Some(thread_id) => {
                        let thread_row = if session.pending_thread_id.is_some() {
                            connection
                                .query_opt(PENDING_THREAD_SQL, &[&thread_id, &user.id()])
                                .await
                                .map_err(db::query_error)?
                        } else {
                            connection
                                .query_opt(ROLLED_THREAD_SQL, &[&thread_id])
                                .await
                                .map_err(db::query_error)?
                        };
                        match thread_row {
                            None => None,
                            Some(thread_row) => {
                                let thread_owner: i32 = thread_row.try_get(6).map_err(|e| {
                                    tracing::debug!(
                                        error_kind = crate::error_kind(&e),
                                        "preserved underlying error before mapping"
                                    );
                                    internal()
                                })?;
                                if session.pending_thread_id.is_none()
                                    && thread_owner != session.user_id
                                {
                                    None
                                } else {
                                    let thread_id_value: i32 =
                                        thread_row.try_get(0).map_err(|e| {
                                            tracing::debug!(
                                                error_kind = crate::error_kind(&e),
                                                "preserved underlying error before mapping"
                                            );
                                            internal()
                                        })?;
                                    let title: String = thread_row.try_get(1).map_err(|e| {
                                        tracing::debug!(
                                            error_kind = crate::error_kind(&e),
                                            "preserved underlying error before mapping"
                                        );
                                        internal()
                                    })?;
                                    let stored_remaining: i32 =
                                        thread_row.try_get(2).map_err(|e| {
                                            tracing::debug!(
                                                error_kind = crate::error_kind(&e),
                                                "preserved underlying error before mapping"
                                            );
                                            internal()
                                        })?;
                                    let total_issues: Option<i32> =
                                        thread_row.try_get(3).map_err(|e| {
                                            tracing::debug!(
                                                error_kind = crate::error_kind(&e),
                                                "preserved underlying error before mapping"
                                            );
                                            internal()
                                        })?;
                                    let reading_progress: Option<String> =
                                        thread_row.try_get(4).map_err(|e| {
                                            tracing::debug!(
                                                error_kind = crate::error_kind(&e),
                                                "preserved underlying error before mapping"
                                            );
                                            internal()
                                        })?;
                                    let next_unread_issue_id: Option<i32> =
                                        thread_row.try_get(5).map_err(|e| {
                                            tracing::debug!(
                                                error_kind = crate::error_kind(&e),
                                                "preserved underlying error before mapping"
                                            );
                                            internal()
                                        })?;

                                    let issues_remaining = if total_issues.is_some() {
                                        connection
                                            .query_one(UNREAD_COUNT_SQL, &[&thread_id_value])
                                            .await
                                            .map_err(db::query_error)?
                                            .try_get(0)
                                            .map_err(|e| {
                                                tracing::debug!(
                                                    error_kind = crate::error_kind(&e),
                                                    "preserved underlying error before mapping"
                                                );
                                                internal()
                                            })?
                                    } else {
                                        stored_remaining
                                    };

                                    let (next_issue_id, next_issue_number) =
                                        match next_unread_issue_id {
                                            Some(issue_id) if total_issues.is_some() => {
                                                let issue_row = connection
                                                    .query_opt(NEXT_ISSUE_SQL, &[&issue_id])
                                                    .await
                                                    .map_err(db::query_error)?;
                                                match issue_row {
                                                Some(issue_row) => (
                                                    Some(issue_row.try_get(0).map_err(|e| {
                                                        tracing::debug!(
                                                            error_kind = crate::error_kind(&e),
                                                            "preserved underlying error before mapping"
                                                        );
                                                        internal()
                                                    })?),
                                                    issue_row.try_get(1).map_err(|e| {
                                                        tracing::debug!(
                                                            error_kind = crate::error_kind(&e),
                                                            "preserved underlying error before mapping"
                                                        );
                                                        internal()
                                                    })?,
                                                ),
                                                None => (None, None),
                                            }
                                            }
                                            _ => (None, None),
                                        };

                                    let tag_rows = connection
                                        .query(TAGS_SQL, &[&thread_id_value, &user.id()])
                                        .await
                                        .map_err(db::query_error)?;
                                    let mut tags = Vec::with_capacity(tag_rows.len());
                                    for tag_row in &tag_rows {
                                        tags.push(SessionTag {
                                            id: tag_row.try_get(0).map_err(|e| {
                                                tracing::debug!(
                                                    error_kind = crate::error_kind(&e),
                                                    "preserved underlying error before mapping"
                                                );
                                                internal()
                                            })?,
                                            name: tag_row.try_get(1).map_err(|e| {
                                                tracing::debug!(
                                                    error_kind = crate::error_kind(&e),
                                                    "preserved underlying error before mapping"
                                                );
                                                internal()
                                            })?,
                                            normalized_name: tag_row.try_get(2).map_err(|e| {
                                                tracing::debug!(
                                                    error_kind = crate::error_kind(&e),
                                                    "preserved underlying error before mapping"
                                                );
                                                internal()
                                            })?,
                                            scope: tag_row.try_get(3).map_err(|e| {
                                                tracing::debug!(
                                                    error_kind = crate::error_kind(&e),
                                                    "preserved underlying error before mapping"
                                                );
                                                internal()
                                            })?,
                                            owner_user_id: tag_row.try_get(4).map_err(|e| {
                                                tracing::debug!(
                                                    error_kind = crate::error_kind(&e),
                                                    "preserved underlying error before mapping"
                                                );
                                                internal()
                                            })?,
                                            color: tag_row.try_get(5).map_err(|e| {
                                                tracing::debug!(
                                                    error_kind = crate::error_kind(&e),
                                                    "preserved underlying error before mapping"
                                                );
                                                internal()
                                            })?,
                                            created_at: tag_row.try_get(6).map_err(|e| {
                                                tracing::debug!(
                                                    error_kind = crate::error_kind(&e),
                                                    "preserved underlying error before mapping"
                                                );
                                                internal()
                                            })?,
                                            updated_at: tag_row.try_get(7).map_err(|e| {
                                                tracing::debug!(
                                                    error_kind = crate::error_kind(&e),
                                                    "preserved underlying error before mapping"
                                                );
                                                internal()
                                            })?,
                                        });
                                    }

                                    let queue_row = connection
                                        .query_opt(
                                            QUEUE_POSITION_SQL,
                                            &[&user.id(), &thread_id_value],
                                        )
                                        .await
                                        .map_err(db::query_error)?;
                                    let queue_position: i32 = match queue_row {
                                        Some(row) => row.try_get(0).map_err(|e| {
                                            tracing::debug!(
                                                error_kind = crate::error_kind(&e),
                                                "preserved underlying error before mapping"
                                            );
                                            internal()
                                        })?,
                                        None => 0,
                                    };
                                    let safe_result = roll_result.filter(|r| *r > 0);

                                    Some(SessionActiveThread {
                                        id: thread_id_value,
                                        title,
                                        issues_remaining,
                                        queue_position,
                                        last_rolled_result: safe_result,
                                        total_issues,
                                        reading_progress,
                                        issues_read: None,
                                        last_rating: None,
                                        tags,
                                        issue_id: next_issue_id,
                                        issue_number: next_issue_number.clone(),
                                        next_issue_id,
                                        next_issue_number,
                                    })
                                }
                            }
                        }
                    }
                };

                // Snoozed threads
                let mut snoozed_threads = Vec::new();
                if !session.snoozed_thread_ids.is_empty() {
                    let snoozed_rows = connection
                        .query(
                            "SELECT id, title FROM threads WHERE id = ANY($1)",
                            &[&session.snoozed_thread_ids],
                        )
                        .await
                        .map_err(db::query_error)?;
                    for row in snoozed_rows {
                        snoozed_threads.push(SessionThreadSummary {
                            id: row.try_get(0).map_err(|e| {
                                tracing::debug!(
                                    error_kind = crate::error_kind(&e),
                                    "preserved underlying error before mapping"
                                );
                                internal()
                            })?,
                            title: row.try_get(1).map_err(|e| {
                                tracing::debug!(
                                    error_kind = crate::error_kind(&e),
                                    "preserved underlying error before mapping"
                                );
                                internal()
                            })?,
                        });
                    }
                }

                return Ok(Json(UndoApplyResponse {
                    id: session_id,
                    started_at: session.started_at,
                    ended_at: session.ended_at,
                    start_die: session.start_die,
                    manual_die: session.manual_die,
                    user_id: session.user_id,
                    ladder_path: ladder,
                    active_thread: active_thread.clone(),
                    current_die: resolved_die,
                    last_rolled_result: active_thread
                        .as_ref()
                        .and_then(|thread| thread.last_rolled_result),
                    has_restore_point: snapshot_count > 0,
                    snapshot_count,
                    snoozed_thread_ids: session.snoozed_thread_ids.clone(),
                    snoozed_threads,
                    skipped_thread_ids: Vec::new(),
                    skipped_threads: Vec::new(),
                    pending_thread_id: session.pending_thread_id,
                    timezone: session.timezone,
                    reading_bandwidth: session.reading_bandwidth,
                    reading_intent: session.reading_intent,
                    reading_mode_source: session.reading_mode_source,
                    reading_mode_suggested: session.reading_mode_suggested,
                    bandwidth: Some(bandwidth_state(
                        session.predicted_bandwidth.as_deref(),
                        session.active_bandwidth.as_deref(),
                        session.bandwidth_confidence,
                        session.bandwidth_source.as_deref(),
                        session.bandwidth_version.as_deref(),
                    )),
                    intent: Some(intent_state(
                        session.predicted_intent.as_deref(),
                        session.active_intent.as_deref(),
                        session.intent_confidence,
                        session.intent_source.as_deref(),
                        session.intent_version.as_deref(),
                    )),
                }));
            }
            Err(e) => {
                // Check for deadlock
                let is_deadlock = matches!(&e, ApiError::DeadlockDetected);
                if is_deadlock && attempt < MAX_RETRIES - 1 {
                    tokio::time::sleep(std::time::Duration::from_millis(
                        INITIAL_DELAY_MS * (2_u64.pow(attempt)),
                    ))
                    .await;
                    continue;
                }
                return Err(e);
            }
        }
    }

    Err(ApiError::with_status(
        StatusCode::INTERNAL_SERVER_ERROR,
        format!("Failed to undo to snapshot after {MAX_RETRIES} retries"),
    ))
}

/// Documentation-only operation for the undo restore.
#[utoipa::path(
    post,
    path = "/api/v2/undo/{session_id}/snapshots/{snapshot_id}/restore",
    tag = "undo",
    params(
        ("session_id" = i32, Path, description = "Owned reading session"),
        ("snapshot_id" = i32, Path, description = "Snapshot to restore")
    ),
    responses(
        (status = 200, description = "Restored session", body = UndoApplyResponse),
        (status = 401, description = "Not authenticated"),
        (status = 404, description = "Session or snapshot not found"),
        (status = 409, description = "Only the latest rating can be undone"),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
pub fn undo_to_snapshot_documentation() {}

/// OpenAPI document for the undo apply same-path surface.
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(undo_to_snapshot_documentation),
    components(schemas(
        UndoApplyResponse,
        SessionActiveThread,
        SessionThreadSummary,
        SessionTag,
        SessionBandwidthState,
        SessionIntentState
    )),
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

/// Parse a nullable json thread-id array (`snoozed_thread_ids` /
/// `skipped_thread_ids` columns) into a bounded vector of valid ids.
fn json_id_list(value: Option<Value>) -> Vec<i32> {
    value
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default()
        .into_iter()
        .filter_map(|item| item.as_i64())
        .filter_map(|id| i32::try_from(id).ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support;
    use utoipa::OpenApi;

    #[test]
    fn undo_apply_openapi_covers_v2_path() {
        let document = serde_json::to_value(UndoApplyApi::openapi()).expect("openapi");
        let paths = document["paths"].as_object().expect("paths");
        let path = "/api/v2/undo/{session_id}/snapshots/{snapshot_id}/restore";
        assert!(paths.contains_key(path));
        let operation = &document["paths"][path]["post"];
        assert!(operation["operationId"].is_string());
        assert!(operation["responses"]["200"].as_object().is_some());
        assert!(operation["responses"]["404"].as_object().is_some());
        assert!(operation["responses"]["409"].as_object().is_some());
        assert!(operation["security"].is_array());
        assert!(document["components"]["schemas"]["UndoApplyResponse"].is_object());
    }

    async fn database_fixture() -> (
        Arc<AppState>,
        AuthenticatedUser,
        tokio::sync::MutexGuard<'static, ()>,
    ) {
        let state = test_support::test_state(2)
            .await
            .expect("RUST_ROLL_TEST_DATABASE_URL is required");
        let guard = test_support::reset_for_test(&state).await;
        let connection = db::checkout(&state).await.expect("fixture connection");
        connection
            .batch_execute(
                "INSERT INTO users (id, username) VALUES (9101, 'undo-json-test');
                 INSERT INTO threads (id, user_id, title, issues_remaining, total_issues, reading_progress, queue_position, status, is_blocked) VALUES (9201, 9101, 'Snoozed Comic', 3, NULL, NULL, 1, 'active', false);
                 INSERT INTO sessions (id, user_id, started_at, ended_at, start_die, manual_die, pending_thread_id, reading_mode_suggested, snoozed_thread_ids) VALUES (9301, 9101, NOW(), NULL, 6, NULL, NULL, false, '[9201]'::json);
                 INSERT INTO events (id, user_id, session_id, type, timestamp, thread_id, die, die_after) VALUES (9601, 9101, 9301, 'rate', NOW(), 9201, 6, 8);
                 INSERT INTO snapshots (id, session_id, user_id, event_id, thread_states, session_state, created_at, expires_at, description, snapshot_kind, schema_version) VALUES (9401, 9301, 9101, 9601, '{\"_version\": 2}'::json, '{}'::json, NOW(), NOW() + interval '90 days', 'Pre-undo', 'delta', 2);",
            )
            .await
            .expect("seed canonical JSON-snooze undo fixture");
        drop(connection);
        (state, AuthenticatedUser::for_test(9101), guard)
    }

    #[tokio::test]
    async fn undo_decodes_populated_json_snoozed_thread_ids() {
        let (state, user, _guard) = database_fixture().await;
        let Json(response) = undo_to_snapshot(Path((9301, 9401)), user, State(state.clone()))
            .await
            .expect("undo with canonical JSON column");
        // Before the fix this column was decoded as int4[], silently dropping
        // persisted snoozes on the authenticated undo path.
        assert_eq!(response.snoozed_thread_ids, vec![9201]);
    }

    /// #5380 fixture: one native Roll rating that stepped the die d12 -> d20,
    /// recorded as a version-two delta snapshot exactly like the native rating
    /// writer (`issue_service::insert_rating_snapshot`) persists it.
    async fn rating_undo_fixture() -> (
        Arc<AppState>,
        AuthenticatedUser,
        tokio::sync::MutexGuard<'static, ()>,
    ) {
        let state = test_support::test_state(2)
            .await
            .expect("RUST_ROLL_TEST_DATABASE_URL is required");
        let guard = test_support::reset_for_test(&state).await;
        let connection = db::checkout(&state).await.expect("fixture connection");
        connection
            .batch_execute(
                "INSERT INTO users (id, username) VALUES (9101, 'undo-die-test');
                 INSERT INTO threads (id, user_id, title, issues_remaining, total_issues, reading_progress, queue_position, status, is_blocked)
                 VALUES (9201, 9101, 'Tesla Strong', 1, 2, 'in_progress', 1, 'active', false),
                        (9202, 9101, 'Other Comic', 1, 1, NULL, 2, 'active', false);
                 INSERT INTO issues (id, thread_id, issue_number, status, read_at, created_at, position)
                 VALUES (9501, 9201, '1', 'read', NOW(), NOW(), 1),
                        (9502, 9201, '2', 'unread', NULL, NOW(), 2);
                 UPDATE threads SET next_unread_issue_id = 9502 WHERE id = 9201;
                 INSERT INTO sessions (id, user_id, started_at, ended_at, start_die, manual_die, pending_thread_id, reading_mode_suggested, snoozed_thread_ids)
                 VALUES (9301, 9101, NOW(), NULL, 12, NULL, NULL, false, '[]'::json);
                 INSERT INTO events (id, user_id, session_id, type, timestamp, thread_id, issue_id, issue_number, rating, die, die_after)
                 VALUES (9601, 9101, 9301, 'rate', NOW(), 9201, 9501, '1', 3.0, 12, 20);
                 INSERT INTO snapshots (id, session_id, user_id, event_id, thread_states, session_state, created_at, expires_at, description, snapshot_kind, schema_version)
                 VALUES (9401, 9301, 9101, 9601,
                   '{\"_version\": 2, \"9201\": {\"uses_issue_tracking\": true, \"issue_changes\": [{\"id\": 9501, \"number\": \"1\", \"status\": \"unread\", \"read_at\": null, \"position\": 1, \"catalog_issue_id\": null}], \"issues_remaining\": 2, \"total_issues\": 2, \"next_unread_issue_id\": 9501, \"reading_progress\": \"in_progress\"}}'::json,
                   '{\"start_die\": 12, \"manual_die\": null, \"current_die\": 12, \"pending_thread_id\": 9201, \"pending_issue_id\": 9501, \"pending_thread_updated_at\": null, \"ended_at\": null, \"snoozed_thread_ids\": [], \"skipped_thread_ids\": []}'::json,
                   NOW(), NOW() + interval '90 days', 'After rating', 'delta', 2);
                 UPDATE sessions SET pending_thread_id = 9201, pending_issue_id = 9501, pending_thread_updated_at = NOW() WHERE id = 9301;"
            )
            .await
            .expect("seed native rating undo fixture");
        drop(connection);
        (state, AuthenticatedUser::for_test(9101), guard)
    }

    #[tokio::test]
    async fn undo_rating_restores_the_pre_rating_die_step() {
        let (state, user, _guard) = rating_undo_fixture().await;
        let Json(response) = undo_to_snapshot(Path((9301, 9401)), user, State(state.clone()))
            .await
            .expect("undo applies the rating delta");

        // The undo event must carry the restored die so every die projection
        // resolves the pre-rating step again (#5380).
        assert_eq!(response.current_die, 12, "undo restores the pre-rating die");
        assert_eq!(response.ladder_path, "12 → 20 → 12");

        let connection = db::checkout(&state).await.expect("post-undo connection");
        let undo_event = connection
            .query_one(
                "SELECT user_id, type, die, die_after, rating, thread_id, issue_id, issue_number
                 FROM events WHERE session_id = 9301 AND type = 'undo'",
                &[],
            )
            .await
            .expect("one undo event");
        assert_eq!(undo_event.get::<_, i32>(0), 9101);
        assert_eq!(undo_event.get::<_, String>(1), "undo");
        // `die` mirrors the undone event's post-rating step, `die_after` the
        // restored pre-rating die (Python `create_undo_event`).
        assert_eq!(undo_event.get::<_, Option<i32>>(2), Some(20));
        assert_eq!(undo_event.get::<_, Option<i32>>(3), Some(12));
        assert_eq!(undo_event.get::<_, Option<f64>>(4), Some(3.0));
        assert_eq!(undo_event.get::<_, Option<i32>>(5), Some(9201));
        assert_eq!(undo_event.get::<_, Option<i32>>(6), Some(9501));

        // The owner-scoped projection the next Roll and the Roll bootstrap
        // read must also resolve the restored die.
        let latest = connection
            .query_opt(
                "SELECT die_after FROM events
                 WHERE user_id = 9101
                   AND type IN ('rate','snooze','undo','manual_die','reset_dice')
                   AND die_after IN (2,4,6,8,10,12,20,30,50,100)
                 ORDER BY timestamp DESC, id DESC LIMIT 1",
                &[],
            )
            .await
            .expect("latest owner-scoped die")
            .map(|row| row.get::<_, i32>(0));
        assert_eq!(latest, Some(12), "the next roll uses the restored die");

        // The v2 delta applies as a delta: unrelated threads survive and the
        // consumed snapshot is deleted.
        let threads: i64 = connection
            .query_one("SELECT count(*) FROM threads WHERE user_id = 9101", &[])
            .await
            .expect("thread count")
            .get(0);
        assert_eq!(threads, 2, "a delta undo must not delete other threads");
        let snapshots: i64 = connection
            .query_one(
                "SELECT count(*) FROM snapshots WHERE session_id = 9301",
                &[],
            )
            .await
            .expect("snapshot count")
            .get(0);
        assert_eq!(snapshots, 0, "the applied delta snapshot is deleted");
        let issue_status: String = connection
            .query_one("SELECT status FROM issues WHERE id = 9501", &[])
            .await
            .expect("issue row")
            .get(0);
        assert_eq!(issue_status, "unread", "the rating's read state reverts");
        let cards =
            crate::issue_service::cards(&connection, AuthenticatedUser::for_test(9101), &[9501])
                .await
                .expect("effective issue card after undo");
        assert_eq!(
            cards.items[0].rating, None,
            "the undone rating is not effective"
        );
    }

    #[tokio::test]
    async fn undo_rating_preserves_previous_rating_and_invalidates_companion() {
        let (state, user, _guard) = rating_undo_fixture().await;
        let connection = db::checkout(&state).await.expect("fixture connection");
        connection
            .batch_execute(
                "UPDATE threads SET last_rating = 3.0 WHERE id = 9201;
                 UPDATE snapshots SET thread_states = jsonb_set(thread_states::jsonb,
                    '{9201,last_rating}', '4.5'::jsonb)::json WHERE id = 9401;
                 UPDATE events SET context = '{\"issue_command_key\":\"undo-rating-fixture\"}'::json
                    WHERE id = 9601;
                 INSERT INTO events (id,user_id,type,timestamp,thread_id,issue_id,rating,context)
                 VALUES (9602,9101,'rate',NOW() - interval '1 day',9201,9501,4.5,NULL),
                        (9603,9101,'rate',NOW(),9201,9501,3.0,
                         '{\"dice_command_key\":\"roll-rating-9201-undo-rating-fixture\"}'::json);",
            )
            .await
            .expect("seed prior rating and companion dice event");
        drop(connection);

        let Json(_) = undo_to_snapshot(Path((9301, 9401)), user, State(state.clone()))
            .await
            .expect("undo applies rating delta");
        let connection = db::checkout(&state).await.expect("post-undo connection");
        let cards =
            crate::issue_service::cards(&connection, AuthenticatedUser::for_test(9101), &[9501])
                .await
                .expect("effective issue card after undo");
        assert_eq!(cards.items[0].rating, Some(4.5));
        let row = connection
            .query_one("SELECT last_rating FROM threads WHERE id = 9201", &[])
            .await
            .expect("restored thread rating");
        assert_eq!(row.get::<_, Option<f64>>(0), Some(4.5));
        let marked = connection
            .query_one(
                "SELECT count(*) FROM events WHERE id IN (9601,9603)
                 AND type = 'rate' AND rating = 3.0
                 AND context->>'undone_by_snapshot_id' = '9401'",
                &[],
            )
            .await
            .expect("rating audit records retained");
        assert_eq!(marked.get::<_, i64>(0), 2);

        // Re-rate after undo: the new rating is effective and counted once.
        connection
            .batch_execute(
                "INSERT INTO events (id,user_id,type,timestamp,thread_id,issue_id,rating,context)
                 VALUES (9604,9101,'rate',NOW(),9201,9501,2.0,NULL);
                 UPDATE threads SET last_rating = 2.0 WHERE id = 9201;",
            )
            .await
            .expect("seed re-rate after undo");
        let cards =
            crate::issue_service::cards(&connection, AuthenticatedUser::for_test(9101), &[9501])
                .await
                .expect("effective issue card after re-rate");
        assert_eq!(
            cards.items[0].rating,
            Some(2.0),
            "re-rate after undo is effective and counted once"
        );
    }

    /// #3230: per-action delta evidence expires 90 days after creation,
    /// retroactive. An expired delta answers as a missing snapshot, mutates
    /// nothing, and its row stays stored (non-destructive expiration).
    #[tokio::test]
    async fn expired_delta_restore_is_rejected_without_mutating_state() {
        let (state, user, _guard) = rating_undo_fixture().await;
        let connection = db::checkout(&state).await.expect("fixture connection");
        connection
            .execute(
                "UPDATE snapshots SET expires_at = NOW() - interval '1 day' WHERE id = 9401",
                &[],
            )
            .await
            .expect("expire the delta evidence");
        drop(connection);

        let error = undo_to_snapshot(Path((9301, 9401)), user, State(state.clone()))
            .await
            .expect_err("expired undo evidence must not apply");
        assert_eq!(error.status(), StatusCode::NOT_FOUND);
        assert_eq!(error.detail(), "Snapshot not found");

        let connection = db::checkout(&state).await.expect("post-undo connection");
        let status: String = connection
            .query_one("SELECT status FROM issues WHERE id = 9501", &[])
            .await
            .expect("issue row")
            .get(0);
        assert_eq!(status, "read", "an expired delta reverts nothing");
        let stored: i64 = connection
            .query_one("SELECT count(*) FROM snapshots WHERE id = 9401", &[])
            .await
            .expect("snapshot count")
            .get(0);
        assert_eq!(stored, 1, "expiration is non-destructive: the row remains");
    }

    /// #3230 review P1 (payload-level): a v2-shaped payload carrying a full
    /// `issue_states` replay must be rejected even when the row otherwise
    /// looks like live delta evidence (kind/schema/expiry all valid). The
    /// full replay would delete issue 9502 (absent from the payload's list)
    /// and rewrite 9501; neither may happen, and no undo event is recorded.
    #[tokio::test]
    async fn v2_payload_with_full_issue_states_replay_is_rejected() {
        let (state, user, _guard) = rating_undo_fixture().await;
        let connection = db::checkout(&state).await.expect("fixture connection");
        connection
            .execute(
                "UPDATE snapshots SET thread_states =
                     '{\"_version\": 2, \"9201\": {\"uses_issue_tracking\": true, \"issue_states\": [{\"id\": 9501, \"number\": \"1\", \"status\": \"unread\", \"position\": 1}]}}'::json
                 WHERE id = 9401",
                &[],
            )
            .await
            .expect("swap in the full-replay payload");
        drop(connection);

        let error = undo_to_snapshot(Path((9301, 9401)), user, State(state.clone()))
            .await
            .expect_err("a full-shape payload must never replay");
        assert_eq!(error.status(), StatusCode::NOT_FOUND);
        assert_eq!(error.detail(), "Snapshot not found");

        let connection = db::checkout(&state).await.expect("post-undo connection");
        let surviving: i64 = connection
            .query_one("SELECT count(*) FROM issues WHERE id = 9502", &[])
            .await
            .expect("issue 9502 row")
            .get(0);
        assert_eq!(surviving, 1, "full replay must not delete the extra issue");
        let status: String = connection
            .query_one("SELECT status FROM issues WHERE id = 9501", &[])
            .await
            .expect("issue 9501 row")
            .get(0);
        assert_eq!(status, "read", "full replay must not rewrite issues");
        let undo_events: i64 = connection
            .query_one(
                "SELECT count(*) FROM events WHERE type = 'undo' AND user_id = 9101",
                &[],
            )
            .await
            .expect("undo events")
            .get(0);
        assert_eq!(undo_events, 0, "rejected payload records no undo event");
        let stored: i64 = connection
            .query_one("SELECT count(*) FROM snapshots WHERE id = 9401", &[])
            .await
            .expect("snapshot count")
            .get(0);
        assert_eq!(stored, 1, "rejection is non-destructive: the row remains");
    }

    /// #3230 review P1 (identity-level): `_version = 2` in the payload alone
    /// is not live delta identity. Rows classified `legacy_full`, or stamped
    /// with an unsupported schema version, answer as missing snapshots even
    /// with a well-formed delta payload and a future expiry.
    #[tokio::test]
    async fn v2_payload_without_explicit_delta_identity_is_rejected() {
        let (state, user, _guard) = rating_undo_fixture().await;
        let connection = db::checkout(&state).await.expect("fixture connection");
        for classification in [
            "UPDATE snapshots SET snapshot_kind = 'legacy_full' WHERE id = 9401",
            "UPDATE snapshots SET snapshot_kind = 'delta', schema_version = 3 WHERE id = 9401",
            "UPDATE snapshots SET snapshot_kind = 'delta', schema_version = NULL WHERE id = 9401",
        ] {
            connection
                .execute(classification, &[])
                .await
                .expect("restamp classification");
            let error = undo_to_snapshot(Path((9301, 9401)), user, State(state.clone()))
                .await
                .expect_err("payload-only v2 claims must not apply");
            assert_eq!(error.status(), StatusCode::NOT_FOUND, "{classification}");
            assert_eq!(error.detail(), "Snapshot not found", "{classification}");
            let connection = db::checkout(&state).await.expect("post-undo connection");
            let status: String = connection
                .query_one("SELECT status FROM issues WHERE id = 9501", &[])
                .await
                .expect("issue row")
                .get(0);
            assert_eq!(
                status, "read",
                "rejected identity reverts nothing: {classification}"
            );
        }
    }

    /// #3230 review P1 (event-identity): classification alone is not live
    /// identity — the event must exist, belong to the owner, and carry no
    /// contradictory session link. Each bypass: 404, no mutation, row retained.
    #[tokio::test]
    async fn delta_without_bound_event_identity_is_rejected() {
        let (state, _user, _guard) = rating_undo_fixture().await;
        let connection = db::checkout(&state).await.expect("fixture connection");
        connection
            .batch_execute(
                "INSERT INTO users (id, username) VALUES (9102, 'undo-foreign-event');
                 INSERT INTO sessions (id, user_id, started_at, ended_at, start_die, manual_die, pending_thread_id, reading_mode_suggested, snoozed_thread_ids) VALUES (9302, 9101, NOW(), NULL, 12, NULL, NULL, false, '[]'::json);
                 INSERT INTO events (id, user_id, session_id, type, timestamp, thread_id, issue_id, issue_number, rating, die, die_after) VALUES (9602, 9102, NULL, 'rate', NOW(), NULL, NULL, NULL, 3.0, 12, 20);",
            )
            .await
            .expect("seed foreign event and second session");
        drop(connection);

        for (label, mutate, restore) in [
            (
                "missing event_id",
                "UPDATE snapshots SET event_id = NULL WHERE id = 9401",
                "UPDATE snapshots SET event_id = 9601 WHERE id = 9401",
            ),
            (
                "event owned by another user",
                "UPDATE snapshots SET event_id = 9602 WHERE id = 9401",
                "UPDATE snapshots SET event_id = 9601 WHERE id = 9401",
            ),
            (
                "event from another session",
                "UPDATE events SET session_id = 9302 WHERE id = 9601",
                "UPDATE events SET session_id = 9301 WHERE id = 9601",
            ),
            (
                "snapshot stamped with another session",
                "UPDATE snapshots SET session_id = 9302 WHERE id = 9401",
                "UPDATE snapshots SET session_id = 9301 WHERE id = 9401",
            ),
        ] {
            let connection = db::checkout(&state).await.expect("fixture connection");
            connection.execute(mutate, &[]).await.expect(label);
            drop(connection);

            let error = undo_to_snapshot(
                Path((9301, 9401)),
                AuthenticatedUser::for_test(9101),
                State(state.clone()),
            )
            .await
            .expect_err("unbound delta identity must not apply");
            assert_eq!(error.status(), StatusCode::NOT_FOUND, "{label}");
            assert_eq!(error.detail(), "Snapshot not found", "{label}");

            let connection = db::checkout(&state).await.expect("post-undo connection");
            let status: String = connection
                .query_one("SELECT status FROM issues WHERE id = 9501", &[])
                .await
                .expect("issue row")
                .get(0);
            assert_eq!(status, "read", "rejected identity reverts nothing: {label}");
            let undo_events: i64 = connection
                .query_one(
                    "SELECT count(*) FROM events WHERE type = 'undo' AND user_id = 9101",
                    &[],
                )
                .await
                .expect("undo events")
                .get(0);
            assert_eq!(
                undo_events, 0,
                "rejected identity records no undo event: {label}"
            );
            let stored: i64 = connection
                .query_one("SELECT count(*) FROM snapshots WHERE id = 9401", &[])
                .await
                .expect("snapshot count")
                .get(0);
            assert_eq!(stored, 1, "rejection is non-destructive: {label}");
            connection.execute(restore, &[]).await.expect(label);
            drop(connection);
        }
    }

    /// #3230: a full (session-start) snapshot is a retired restore-to-start
    /// point. Applying it must fail as a missing snapshot and mutate nothing:
    /// live catalog links (including one the payload would have cleared) and
    /// the stored snapshot row itself survive untouched.
    #[tokio::test]
    async fn full_session_start_restore_is_rejected_without_mutating_catalog_links() {
        let state = test_support::test_state(2)
            .await
            .expect("RUST_ROLL_TEST_DATABASE_URL is required");
        let _guard = test_support::reset_for_test(&state).await;
        let connection = db::checkout(&state).await.expect("fixture connection");
        connection
            .batch_execute(
                "INSERT INTO users (id, username) VALUES (9101, 'undo-catalog-test');
                 INSERT INTO external_identities (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
                 VALUES (9711, 'comicvine', 'issue', 'ext-1', '{}'::json, NOW(), NOW()),
                        (9722, 'comicvine', 'issue', 'ext-2', '{}'::json, NOW(), NOW());
                 INSERT INTO catalog_issues (id, canonical_external_identity_id, created_at, updated_at)
                 VALUES (9611, 9711, NOW(), NOW()), (9622, 9722, NOW(), NOW());
                 INSERT INTO threads (id, user_id, title, issues_remaining, total_issues, queue_position, status, is_blocked)
                 VALUES (9201, 9101, 'Linked Comic', 2, 2, 1, 'active', false);
                 INSERT INTO issues (id, thread_id, issue_number, status, read_at, created_at, position, catalog_issue_id)
                 VALUES (9501, 9201, '1', 'read', NOW(), NOW(), 1, 9611),
                        (9502, 9201, '2', 'unread', NULL, NOW(), 2, 9622);
                 INSERT INTO sessions (id, user_id, started_at, ended_at, start_die, manual_die, reading_mode_suggested, snoozed_thread_ids)
                 VALUES (9301, 9101, NOW(), NULL, 12, NULL, false, '[]'::json);
                 INSERT INTO snapshots (id, session_id, user_id, thread_states, session_state, created_at, description)
                 VALUES (9401, 9301, 9101,
                   '{\"9201\": {\"uses_issue_tracking\": true, \"issue_states\": [{\"id\": 9501, \"number\": \"1\", \"status\": \"read\", \"position\": 1}, {\"id\": 9502, \"number\": \"2\", \"status\": \"unread\", \"position\": 2, \"catalog_issue_id\": null}]}}'::json,
                   '{\"start_die\": 12, \"manual_die\": null}'::json,
                   NOW(), 'Session start');"
            )
            .await
            .expect("seed catalog-link restore fixture");
        drop(connection);

        let error = undo_to_snapshot(
            Path((9301, 9401)),
            AuthenticatedUser::for_test(9101),
            State(state.clone()),
        )
        .await
        .expect_err("a session-start snapshot is not a restore point (#3230)");
        assert_eq!(error.status(), StatusCode::NOT_FOUND);
        assert_eq!(error.detail(), "Snapshot not found");

        let connection = db::checkout(&state).await.expect("post-undo connection");
        let kept: Option<i64> = connection
            .query_one("SELECT catalog_issue_id FROM issues WHERE id = 9501", &[])
            .await
            .expect("issue 9501 row")
            .get(0);
        assert_eq!(
            kept,
            Some(9611),
            "a rejected restore must preserve the live catalog link"
        );
        let other: Option<i64> = connection
            .query_one("SELECT catalog_issue_id FROM issues WHERE id = 9502", &[])
            .await
            .expect("issue 9502 row")
            .get(0);
        assert_eq!(
            other,
            Some(9622),
            "a rejected restore must not clear the other catalog link either"
        );
        let stored: i64 = connection
            .query_one("SELECT count(*) FROM snapshots WHERE id = 9401", &[])
            .await
            .expect("snapshot count")
            .get(0);
        assert_eq!(
            stored, 1,
            "rejection is non-destructive: the row stays inert"
        );
    }

    /// #3230: a session-start restore is retired, so a thread added after the
    /// snapshot (and the pending pointer to it) must survive untouched instead
    /// of being deleted by a restore-to-start replay.
    #[tokio::test]
    async fn full_session_start_restore_is_rejected_and_keeps_later_thread_pending() {
        let state = test_support::test_state(2)
            .await
            .expect("RUST_ROLL_TEST_DATABASE_URL is required");
        let _guard = test_support::reset_for_test(&state).await;
        let connection = db::checkout(&state).await.expect("fixture connection");
        connection
            .batch_execute(
                "INSERT INTO users (id, username) VALUES (9101, 'undo-pending-test');
                 INSERT INTO threads (id, user_id, title, issues_remaining, total_issues, queue_position, status, is_blocked)
                 VALUES (9201, 9101, 'In Snapshot', 3, 3, 1, 'active', false),
                        (9299, 9101, 'Added Later', 1, 1, 2, 'active', false);
                 INSERT INTO sessions (id, user_id, started_at, ended_at, start_die, manual_die, pending_thread_id, reading_mode_suggested, snoozed_thread_ids)
                 VALUES (9301, 9101, NOW(), NULL, 12, NULL, 9299, false, '[]'::json);
                 INSERT INTO snapshots (id, session_id, user_id, thread_states, session_state, created_at, description)
                 VALUES (9401, 9301, 9101,
                   '{\"9201\": {\"uses_issue_tracking\": false, \"issues_remaining\": 3}}'::json,
                   '{\"start_die\": 12, \"manual_die\": null}'::json,
                   NOW(), 'Session start');"
            )
            .await
            .expect("seed pending-thread restore fixture");
        drop(connection);

        let error = undo_to_snapshot(
            Path((9301, 9401)),
            AuthenticatedUser::for_test(9101),
            State(state.clone()),
        )
        .await
        .expect_err("a session-start snapshot is not a restore point (#3230)");
        assert_eq!(error.status(), StatusCode::NOT_FOUND);
        assert_eq!(error.detail(), "Snapshot not found");

        let connection = db::checkout(&state).await.expect("post-undo connection");
        let late_thread: i64 = connection
            .query_one("SELECT count(*) FROM threads WHERE id = 9299", &[])
            .await
            .expect("thread count")
            .get(0);
        assert_eq!(
            late_thread, 1,
            "the post-snapshot thread survives a rejected restore"
        );
        let pending_thread: Option<i32> = connection
            .query_one(
                "SELECT pending_thread_id FROM sessions WHERE id = 9301",
                &[],
            )
            .await
            .expect("session row")
            .get(0);
        assert_eq!(
            pending_thread,
            Some(9299),
            "the pending pointer is untouched by a rejected restore"
        );
    }

    /// Greptile #4617381428: undo persists the whole session row, so it must
    /// take the per-reader advisory lock before reading the session and hold it
    /// through commit. A roll in another tab must not save a newer pending
    /// offer that undo then overwrites from a stale read.
    #[tokio::test]
    async fn undo_holds_the_per_reader_lock_and_preserves_a_newer_offer() {
        let state = test_support::test_state(2)
            .await
            .expect("RUST_ROLL_TEST_DATABASE_URL is required");
        let _guard = test_support::reset_for_test(&state).await;
        let connection = db::checkout(&state).await.expect("fixture connection");
        connection
            .batch_execute(
                "INSERT INTO users (id, username) VALUES (9101, 'undo-lock-test');
                 INSERT INTO threads (id, user_id, title, issues_remaining, total_issues, queue_position, status, is_blocked)
                 VALUES (9201, 9101, 'Offer Target', 3, 3, 1, 'active', false);
                 INSERT INTO sessions (id, user_id, started_at, ended_at, start_die, manual_die, pending_thread_id, reading_mode_suggested, snoozed_thread_ids)
                 VALUES (9301, 9101, NOW(), NULL, 12, NULL, NULL, false, '[]'::json);
                 INSERT INTO snapshots (id, session_id, user_id, thread_states, session_state, created_at, description)
                 VALUES (9401, 9301, 9101,
                   '{\"9201\": {\"uses_issue_tracking\": false, \"issues_remaining\": 3}}'::json,
                   '{\"start_die\": 12, \"manual_die\": null}'::json,
                   NOW(), 'Session start');"
            )
            .await
            .expect("seed lock undo fixture");
        drop(connection);

        // A concurrent roll holds the per-reader dice lock and writes a newer
        // offer, but has not committed yet.
        let holder_state = test_support::test_state(1)
            .await
            .expect("holder state requires RUST_ROLL_TEST_DATABASE_URL");
        let holder = db::checkout(&holder_state)
            .await
            .expect("holder connection");
        holder.batch_execute("BEGIN").await.expect("holder begin");
        holder
            .execute("SELECT pg_advisory_xact_lock($1::bigint)", &[&(9101_i64)])
            .await
            .expect("holder takes the per-reader lock");
        holder
            .execute(
                "UPDATE sessions SET pending_thread_id = 9201 WHERE id = 9301",
                &[],
            )
            .await
            .expect("holder writes a newer offer");

        let undo_state = state.clone();
        let mut undo = tokio::spawn(async move {
            undo_to_snapshot(
                Path((9301, 9401)),
                AuthenticatedUser::for_test(9101),
                State(undo_state),
            )
            .await
        });

        // Undo cannot finish while the lock is held: with the lock it blocks
        // before its first read; without it the stale whole-session write would
        // complete here and clobber the in-flight offer.
        let still_blocked = tokio::time::timeout(std::time::Duration::from_millis(400), &mut undo)
            .await
            .is_err();

        // The roll commits (releasing the lock), then undo proceeds.
        holder
            .batch_execute("COMMIT")
            .await
            .expect("holder commit releases the lock");
        // The seeded snapshot is a retired session-start row (#3230): once the
        // lock is released undo reads it, rejects it, and changes nothing.
        let error = undo
            .await
            .expect("undo task joined")
            .expect_err("a session-start snapshot is not a restore point (#3230)");
        assert_eq!(error.status(), StatusCode::NOT_FOUND);

        assert!(
            still_blocked,
            "undo must take the per-reader advisory lock before reading the session"
        );

        let connection = db::checkout(&state).await.expect("post-undo connection");
        let pending_thread: Option<i32> = connection
            .query_one(
                "SELECT pending_thread_id FROM sessions WHERE id = 9301",
                &[],
            )
            .await
            .expect("session row")
            .get(0);
        assert_eq!(
            pending_thread,
            Some(9201),
            "undo must not overwrite a newer pending offer written before it acquired the lock"
        );
    }

    /// Greptile 4621404676: undo now waits on the per-reader lock, so its event
    /// must be stamped at insert time (`clock_timestamp`) rather than at
    /// transaction start (`NOW`). A dice command that lands while undo waits
    /// also uses `clock_timestamp`, and dice projections order by timestamp
    /// before id, so a stale undo timestamp would let that command's die win.
    #[tokio::test]
    async fn undo_event_is_stamped_after_a_dice_change_written_while_it_waited() {
        let (state, user, _guard) = rating_undo_fixture().await;

        // Hold the per-reader lock so undo is forced to wait after its
        // transaction (and `NOW()`) has started.
        let holder_state = test_support::test_state(1)
            .await
            .expect("holder state requires RUST_ROLL_TEST_DATABASE_URL");
        let holder = db::checkout(&holder_state)
            .await
            .expect("holder connection");
        holder.batch_execute("BEGIN").await.expect("holder begin");
        holder
            .execute("SELECT pg_advisory_xact_lock($1::bigint)", &[&(9101_i64)])
            .await
            .expect("holder takes the per-reader lock");

        let undo_state = state.clone();
        let mut undo = tokio::spawn(async move {
            undo_to_snapshot(Path((9301, 9401)), user, State(undo_state)).await
        });

        let blocked = tokio::time::timeout(std::time::Duration::from_millis(400), &mut undo)
            .await
            .is_err();
        assert!(blocked, "undo must wait for the per-reader lock");

        // A manual dice change lands while undo is still waiting on the lock.
        holder
            .execute(
                "INSERT INTO events (user_id, session_id, type, timestamp, die, die_after)
                 VALUES (9101, 9301, 'manual_die', clock_timestamp(), 12, 50)",
                &[],
            )
            .await
            .expect("holder writes a manual dice change while undo waits");
        holder
            .batch_execute("COMMIT")
            .await
            .expect("holder commit releases the lock");

        let Json(response) = undo
            .await
            .expect("undo task joined")
            .expect("undo completes");
        assert_eq!(
            response.current_die, 12,
            "the session projection restores the die"
        );

        let connection = db::checkout(&state).await.expect("post-undo connection");
        let undo_is_newer: bool = connection
            .query_one(
                "SELECT (SELECT timestamp FROM events WHERE session_id = 9301 AND type = 'undo')
                        > (SELECT timestamp FROM events WHERE session_id = 9301 AND type = 'manual_die')",
                &[],
            )
            .await
            .expect("timestamp comparison")
            .get(0);
        assert!(
            undo_is_newer,
            "undo must be stamped after a dice event written while it waited on the lock"
        );
        let latest: i32 = connection
            .query_one(
                "SELECT die_after FROM events
                 WHERE user_id = 9101
                   AND type IN ('rate','snooze','undo','manual_die','reset_dice')
                   AND die_after IN (2,4,6,8,10,12,20,30,50,100)
                 ORDER BY timestamp DESC, id DESC LIMIT 1",
                &[],
            )
            .await
            .expect("latest owner-scoped die")
            .get(0);
        assert_eq!(
            latest, 12,
            "the restored die must win the timestamp-first ordering"
        );
    }
}
