//! Native session resolution for bridged readers. Session creation
//! (`initialize`/`bootstrap`) was retired with its last callers (#4350);
//! live rows are resolved read-only via `current_session_id`.
//! All writes share Python's per-user advisory transaction lock. Pure
//! resolution never changes durable state. Initialization writes no
//! session_start snapshot (#3230): undo evidence is per-action, event-keyed
//! and expires after 90 days; see `issue_service`/`undo_apply`.
use crate::{auth::AuthenticatedUser, db, ApiError};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Component, Path};
use tokio_postgres::Transaction;

/// Python-compatible session policy, validated before database work.
#[derive(Clone, Copy)]
pub struct SessionPolicy {
    pub gap_hours: i32,
    pub start_die: i32,
}
impl SessionPolicy {
    pub fn new(gap_hours: i32, start_die: i32) -> Result<Self, &'static str> {
        if !(1..=168).contains(&gap_hours) || !(4..=20).contains(&start_die) {
            return Err("invalid reading session policy");
        }
        Ok(Self {
            gap_hours,
            start_die,
        })
    }
}
impl Default for SessionPolicy {
    fn default() -> Self {
        Self {
            gap_hours: 6,
            start_die: 6,
        }
    }
}

/// Complete persisted session state, independent of response assembly (#4309).
#[derive(Debug, Serialize, Deserialize)]
pub struct ReadingSession {
    pub id: i32,
    pub user_id: i32,
    pub started_at: String,
    pub ended_at: Option<String>,
    pub start_die: i32,
    pub pending_thread_id: Option<i32>,
    pub pending_issue_id: Option<i32>,
    pub pending_thread_updated_at: Option<String>,
    pub snoozed_thread_ids: Option<Vec<i32>>,
    pub timezone: Option<String>,
    pub predicted_bandwidth: Option<String>,
    pub active_bandwidth: Option<String>,
    pub bandwidth_confidence: Option<f64>,
    pub bandwidth_source: Option<String>,
    pub bandwidth_version: Option<String>,
    pub bandwidth_updated_at: Option<String>,
    pub reading_bandwidth: Option<String>,
    pub reading_intent: Option<String>,
    pub reading_mode_source: Option<String>,
    pub reading_mode_suggested: bool,
}
fn corrupt() -> ApiError {
    ApiError::Internal("Invalid reading session state".to_string())
}

/// Decode one SQLAlchemy `JSON` thread-id column that was selected as `::text`.
///
/// `sessions.snoozed_thread_ids` is a `json`
/// column, not PostgreSQL `integer[]`, so tokio-postgres cannot read it
/// straight into `Vec<i32>`; a direct `try_get` is a client-side type mismatch
/// that fails every reader. SQL `NULL` stays `None`, a stored JSON `null`
/// decodes to `None`, and a JSON array decodes to its ids.
pub(crate) fn decode_thread_ids(raw: Option<String>) -> Result<Option<Vec<i32>>, ApiError> {
    match raw {
        None => Ok(None),
        Some(text) => serde_json::from_str::<Option<Vec<i32>>>(&text).map_err(|e| {
            tracing::debug!(
                error_kind = crate::error_kind(&e),
                "preserved underlying error before mapping"
            );
            corrupt()
        }),
    }
}

fn decode_session(row: &tokio_postgres::Row) -> Result<ReadingSession, ApiError> {
    let json = row.try_get::<_, &str>(0).map_err(session_error)?;
    decode_session_json(json)
}

/// Decode one session row, normalizing fields whose persisted JSON shape drifted.
///
/// `row_to_json` always emits valid JSON, so a deserialization failure means a
/// persisted column no longer matches [`ReadingSession`] (for example a legacy
/// `NULL` boolean or a malformed JSON list). Replacing the whole session would
/// drop the pending roll and its durable events, and an unrepaired session makes
/// every Roll bootstrap return 500 until some other actor ends it. Repair only
/// the individually unreadable fields and keep the session identity so pending
/// state, events and roll results survive.
fn decode_session_json(json: &str) -> Result<ReadingSession, ApiError> {
    match serde_json::from_str(json) {
        Ok(session) => Ok(session),
        Err(_) => {
            let mut value: Value = serde_json::from_str(json).map_err(|e| {
                tracing::debug!(
                    error_kind = crate::error_kind(&e),
                    "preserved underlying error before mapping"
                );
                corrupt()
            })?;
            let repaired = repair_session_value(&mut value);
            if repaired.is_empty() {
                return Err(corrupt());
            }
            let session: ReadingSession = serde_json::from_value(value).map_err(|e| {
                tracing::debug!(
                    error_kind = crate::error_kind(&e),
                    "preserved underlying error before mapping"
                );
                corrupt()
            })?;
            tracing::warn!(
                session_id = session.id,
                fields = ?repaired,
                "repaired reading session fields with unusable values"
            );
            Ok(session)
        }
    }
}

/// Null out optional session fields that do not deserialize, and coerce the one
/// required boolean. Required identity fields are left alone so genuine schema
/// corruption still fails closed instead of fabricating a session.
fn repair_session_value(value: &mut Value) -> Vec<&'static str> {
    fn repair_optional<T: serde::de::DeserializeOwned>(
        object: &mut serde_json::Map<String, Value>,
        key: &'static str,
        repaired: &mut Vec<&'static str>,
    ) {
        let Some(field) = object.get_mut(key) else {
            return;
        };
        if serde_json::from_value::<Option<T>>(field.clone()).is_err() {
            *field = Value::Null;
            repaired.push(key);
        }
    }
    let Some(object) = value.as_object_mut() else {
        return Vec::new();
    };
    let mut repaired = Vec::new();
    for key in ["pending_thread_id", "pending_issue_id"] {
        repair_optional::<i32>(object, key, &mut repaired);
    }
    repair_optional::<Vec<i32>>(object, "snoozed_thread_ids", &mut repaired);
    for key in [
        "ended_at",
        "pending_thread_updated_at",
        "timezone",
        "predicted_bandwidth",
        "active_bandwidth",
        "bandwidth_source",
        "bandwidth_version",
        "bandwidth_updated_at",
        "reading_bandwidth",
        "reading_intent",
        "reading_mode_source",
    ] {
        repair_optional::<String>(object, key, &mut repaired);
    }
    repair_optional::<f64>(object, "bandwidth_confidence", &mut repaired);
    if let Some(field) = object.get_mut("reading_mode_suggested") {
        if !field.is_boolean() {
            *field = Value::Bool(false);
            repaired.push("reading_mode_suggested");
        }
    }
    repaired
}
/// One session-resolution rule shared by every reader of the current session.
///
/// Roll offer, Reset, bootstrap and the folded eligible-identifier read must
/// agree on which session row is current: a pending offer that one caller
/// snoozes must not be invisible to another, or a read reports a pool the next
/// write will not draw from. Only the owner expression and the two parameter
/// positions differ, so callers fill this template instead of restating the
/// predicate.
///
/// Placeholders: `{owner}`, `{now}`, `{gap}` and the twice-used `{recency}`.
pub(crate) const SESSION_RESOLUTION_BODY: &str = "FROM sessions s LEFT JOIN LATERAL
 (SELECT max(timestamp) AS last_event FROM events WHERE session_id = s.id) e ON true
 WHERE s.user_id = {owner} AND s.ended_at IS NULL
 AND {recency} >= to_timestamp({now}) - make_interval(hours => {gap})
 ORDER BY (s.pending_thread_id IS NOT NULL OR s.pending_issue_id IS NOT NULL) DESC,
 {recency} DESC, s.started_at DESC, s.id DESC LIMIT 1";

/// The last-activity expression: start, pending update and newest event.
const SESSION_ACTIVITY: &str = "greatest(s.started_at, CASE WHEN s.pending_thread_id IS NOT NULL OR s.pending_issue_id IS NOT NULL THEN s.pending_thread_updated_at END, e.last_event)";

/// Fill [`SESSION_RESOLUTION_BODY`] for one caller's owner source and bindings.
pub(crate) fn session_resolution_body(owner: &str, now: &str, gap: &str) -> String {
    SESSION_RESOLUTION_BODY
        .replace("{recency}", SESSION_ACTIVITY)
        .replace("{owner}", owner)
        .replace("{now}", now)
        .replace("{gap}", gap)
}

/// Read-only authority lookup; takes a caller-owned transaction and injected UTC clock.
pub async fn resolve_current_session(
    tx: &Transaction<'_>,
    user: AuthenticatedUser,
    now: f64,
    policy: SessionPolicy,
) -> Result<Option<ReadingSession>, ApiError> {
    let sql = format!(
        "SELECT row_to_json(s)::text {}",
        session_resolution_body("$1", "$2", "$3")
    );
    tx.query_opt(&sql, &[&user.id(), &now, &policy.gap_hours])
        .await
        .map_err(session_error)?
        .as_ref()
        .map(decode_session)
        .transpose()
}

/// Same IANA tzdata as Python ZoneInfo. Reject path traversal before filesystem lookup.
/// Deployments must install tzdata; invalid/missing browser zones are a soft failure.
pub fn browser_timezone(value: &str) -> Option<String> {
    let value = value.trim();
    let path = Path::new(value);
    if value.is_empty()
        || value.chars().count() > 100
        || path.is_absolute()
        || path
            .components()
            .any(|p| !matches!(p, Component::Normal(_)))
        || value
            .split('/')
            .any(|p| p.is_empty() || p == "." || p == "..")
    {
        return None;
    }
    let bytes = std::fs::read(Path::new("/usr/share/zoneinfo").join(path)).ok()?;
    bytes.starts_with(b"TZif").then(|| value.to_owned())
}

fn session_error(error: tokio_postgres::Error) -> ApiError {
    if error.code() == Some(&tokio_postgres::error::SqlState::T_R_DEADLOCK_DETECTED) {
        ApiError::DeadlockDetected
    } else {
        db::query_error(error)
    }
}

/// Return the authoritative current session id without creating a session or
/// writing a checkpoint. Uses the same window and ordering as the Roll/Python
/// resolver so Reset clears the session the rest of the app reads.
pub(crate) async fn current_session_id(
    tx: &Transaction<'_>,
    user: AuthenticatedUser,
    now: f64,
    policy: SessionPolicy,
) -> Result<Option<i32>, ApiError> {
    let sql = format!("SELECT s.id {}", session_resolution_body("$1", "$2", "$3"));
    let row = tx
        .query_opt(&sql, &[&user.id(), &now, &policy.gap_hours])
        .await
        .map_err(session_error)?;
    Ok(row.map(|row| row.get(0)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::StatusCode;
    use serde_json::json;

    #[test]
    fn thread_id_json_columns_decode_text_null_and_arrays() {
        // SQL NULL stays absent, stored JSON `null` stays absent, and an array
        // decodes to its ids. These columns are `json`, so they are always read
        // as text (#4850).
        assert_eq!(decode_thread_ids(None).unwrap(), None);
        assert_eq!(decode_thread_ids(Some("null".into())).unwrap(), None);
        assert_eq!(decode_thread_ids(Some("[]".into())).unwrap(), Some(vec![]));
        assert_eq!(
            decode_thread_ids(Some("[5,6]".into())).unwrap(),
            Some(vec![5, 6])
        );
        // A non-JSON payload fails closed instead of fabricating a session.
        assert!(decode_thread_ids(Some("not-json".into())).is_err());
    }

    #[test]
    fn timezone_validation_and_manual_ladder() {
        assert_eq!(
            browser_timezone(" America/Chicago ").as_deref(),
            Some("America/Chicago")
        );
        for invalid in [
            "",
            "../etc/passwd",
            "/etc/passwd",
            "America//Chicago",
            "No/SuchZone",
        ] {
            assert!(browser_timezone(invalid).is_none());
        }
        assert!(SessionPolicy::new(0, 6).is_err());
        assert!(SessionPolicy::new(6, 21).is_err());
    }

    fn session_json() -> Value {
        json!({
            "id": 7,
            "user_id": 3,
            "started_at": "2026-10-29T08:00:00+00:00",
            "ended_at": null,
            "start_die": 6,
            "pending_thread_id": 11,
            "pending_issue_id": 12,
            "pending_thread_updated_at": "2026-10-29T07:55:00+00:00",
            "snoozed_thread_ids": [11],
            "timezone": null,
            "predicted_bandwidth": null,
            "active_bandwidth": null,
            "bandwidth_confidence": null,
            "bandwidth_source": null,
            "bandwidth_version": null,
            "bandwidth_updated_at": null,
            "reading_bandwidth": null,
            "reading_intent": null,
            "reading_mode_source": null,
            "reading_mode_suggested": true
        })
    }

    /// #5886 repair: the serialized internal shape carries only live
    /// `sessions` columns. The eight dropped columns (skipped/intent/
    /// guidance/manual_die) must not reappear; the frozen historical
    /// `roll-bootstrap-v1` contract retains them as Python provenance and
    /// is not a live oracle (native/contracts/README.md).
    #[test]
    fn serialized_session_shape_has_no_dropped_columns() {
        let session = ReadingSession {
            id: 7,
            user_id: 3,
            started_at: "2026-10-29T08:00:00+00:00".into(),
            ended_at: None,
            start_die: 6,
            pending_thread_id: Some(11),
            pending_issue_id: Some(12),
            pending_thread_updated_at: Some("2026-10-29T07:55:00+00:00".into()),
            snoozed_thread_ids: Some(vec![11]),
            timezone: None,
            predicted_bandwidth: None,
            active_bandwidth: None,
            bandwidth_confidence: None,
            bandwidth_source: None,
            bandwidth_version: None,
            bandwidth_updated_at: None,
            reading_bandwidth: None,
            reading_intent: None,
            reading_mode_source: None,
            reading_mode_suggested: true,
        };
        let value = serde_json::to_value(&session).unwrap();
        let keys: std::collections::BTreeSet<&str> = value
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        for dropped in [
            "manual_die",
            "skipped_thread_ids",
            "active_intent",
            "predicted_intent",
            "intent_confidence",
            "intent_source",
            "intent_version",
            "session_mode_correction_guidance",
        ] {
            assert!(
                !keys.contains(dropped),
                "dropped column serialized: {dropped}"
            );
        }
        assert!(keys.contains("pending_thread_id"));
        assert!(keys.contains("snoozed_thread_ids"));
        assert!(keys.contains("reading_mode_suggested"));
    }

    #[test]
    fn healthy_session_json_needs_no_repair() {
        let session = decode_session_json(&session_json().to_string()).unwrap();
        assert_eq!(session.id, 7);
        assert_eq!(session.pending_thread_id, Some(11));
        assert_eq!(session.snoozed_thread_ids, Some(vec![11]));
        assert!(session.reading_mode_suggested);
    }

    #[test]
    fn unreadable_session_fields_are_repaired_without_losing_pending_state() {
        let mut value = session_json();
        value["snoozed_thread_ids"] = json!({"not": "a list"});
        value["reading_mode_suggested"] = Value::Null;
        let repaired = repair_session_value(&mut value);
        assert_eq!(repaired, ["snoozed_thread_ids", "reading_mode_suggested"]);

        // The same payload that previously produced "Invalid reading session state"
        // now decodes with identity, pending roll and events untouched.
        let session = decode_session_json(&value.to_string()).unwrap();
        assert_eq!(session.id, 7);
        assert_eq!(session.user_id, 3);
        assert_eq!(session.pending_thread_id, Some(11));
        assert_eq!(session.pending_issue_id, Some(12));
        assert_eq!(
            session.pending_thread_updated_at.as_deref(),
            Some("2026-10-29T07:55:00+00:00")
        );
        assert_eq!(session.snoozed_thread_ids, None);
        assert!(!session.reading_mode_suggested);
    }

    #[test]
    fn unrecoverable_session_identity_still_fails_closed() {
        let mut value = session_json();
        value["id"] = json!("not-an-integer");
        let error = decode_session_json(&value.to_string()).unwrap_err();
        assert_eq!(error.detail(), "Invalid reading session state");
    }
}
