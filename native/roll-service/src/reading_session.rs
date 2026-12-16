//! Native session bootstrap. No public route is mounted until full endpoint parity.
//! All writes share Python's per-user advisory transaction lock. Pure
//! resolution never changes durable state. Initialization writes no
//! session_start snapshot (#3230): undo evidence is per-action, event-keyed
//! and expires after 90 days; see `issue_service`/`undo_apply`.
use crate::{auth::AuthenticatedUser, db, ApiError, AppState};
use deadpool_postgres::Object;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    path::{Component, Path},
    time::{SystemTime, UNIX_EPOCH},
};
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
#[derive(Debug, Serialize)]
pub struct SessionBootstrap {
    pub session: ReadingSession,
    pub created: bool,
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

/// Resolve the suspended automatic die, excluding booleans, floats and invalid ladder sizes.
pub fn automatic_die_after(die_after: i32, context: &Value) -> i32 {
    context
        .get("automatic_die_after")
        .and_then(Value::as_i64)
        .filter(|v| [4, 6, 8, 10, 12, 20, 30, 50, 100].contains(v))
        .map(|v| v as i32)
        .unwrap_or(die_after)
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

// Discard a connection on outer cancellation, query timeout, or aborted transaction.
struct Pending(Option<Object>);
impl Drop for Pending {
    fn drop(&mut self) {
        if let Some(c) = self.0.take() {
            drop(Object::take(c));
        }
    }
}

/// Bootstrap with a real clock. Caller must pass the same policy as the Python backend.
pub async fn bootstrap(
    state: &AppState,
    user: AuthenticatedUser,
    timezone: Option<&str>,
    policy: SessionPolicy,
) -> Result<SessionBootstrap, ApiError> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|e| {
            tracing::debug!(
                error_kind = crate::error_kind(&e),
                "preserved underlying error before mapping"
            );
            corrupt()
        })?
        .as_secs_f64();
    bootstrap_at(state, user, timezone, policy, now).await
}

/// Bounded, cancellation-safe transactional entry point with deterministic clock for parity.
/// This GET is a read-only projection: it never creates or mutates a session (#4490).
pub async fn bootstrap_at(
    state: &AppState,
    user: AuthenticatedUser,
    timezone: Option<&str>,
    policy: SessionPolicy,
    now: f64,
) -> Result<SessionBootstrap, ApiError> {
    tokio::time::timeout(
        crate::db::db_budget(state),
        retry_deadlock(|| bootstrap_once(state, user, timezone, policy, now)),
    )
    .await
    .unwrap_or_else(|e| {
        tracing::debug!(
            error_kind = crate::error_kind(&e),
            "preserved underlying error before mapping"
        );
        Err(ApiError::DatabaseUnavailable)
    })
}

/// Total attempts for a deadlock-detected bootstrap or initialization.
const DEADLOCK_ATTEMPTS: u32 = 3;
/// Base deadlock-retry delay; each retry doubles it, capped at
/// [`DEADLOCK_MAX_DELAY_MS`].
const DEADLOCK_BASE_DELAY_MS: u64 = 100;
const DEADLOCK_MAX_DELAY_MS: u64 = 1_000;

fn is_deadlock<T>(result: &Result<T, ApiError>) -> bool {
    matches!(result, Err(ApiError::DeadlockDetected))
}

/// Retry a transaction body when PostgreSQL chose it as a deadlock victim.
///
/// The backoff doubles per attempt (`100ms`, `200ms`). Any other error, and the
/// final attempt, is returned unchanged so callers see the real failure.
async fn retry_deadlock<T, F, Fut>(mut operation: F) -> Result<T, ApiError>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Result<T, ApiError>>,
{
    for attempt in 0..DEADLOCK_ATTEMPTS {
        let result = operation().await;
        if !is_deadlock(&result) || attempt + 1 == DEADLOCK_ATTEMPTS {
            return result;
        }
        tokio::time::sleep(std::time::Duration::from_millis(
            DEADLOCK_BASE_DELAY_MS
                .saturating_mul(1u64 << attempt.min(32))
                .min(DEADLOCK_MAX_DELAY_MS),
        ))
        .await;
    }
    unreachable!("retry_deadlock always returns on its final attempt")
}
fn session_error(error: tokio_postgres::Error) -> ApiError {
    if error.code() == Some(&tokio_postgres::error::SqlState::T_R_DEADLOCK_DETECTED) {
        ApiError::DeadlockDetected
    } else {
        db::query_error(error)
    }
}
async fn bootstrap_once(
    state: &AppState,
    user: AuthenticatedUser,
    _timezone: Option<&str>,
    policy: SessionPolicy,
    now: f64,
) -> Result<SessionBootstrap, ApiError> {
    SessionPolicy::new(policy.gap_hours, policy.start_die).map_err(|e| {
        tracing::debug!(
            error_kind = crate::error_kind(&e),
            "preserved underlying error before mapping"
        );
        corrupt()
    })?;
    if !now.is_finite() {
        return Err(corrupt());
    }
    let mut pending = Pending(Some(db::checkout(state).await?));
    let result = tokio::time::timeout(crate::db::db_budget(state), async {
        #[allow(clippy::unwrap_used)]
        let tx = pending
            .0
            .as_mut()
            .unwrap()
            .build_transaction()
            .isolation_level(tokio_postgres::IsolationLevel::ReadCommitted)
            .read_only(true)
            .start()
            .await
            .map_err(session_error)?;
        tx.batch_execute("SET LOCAL TIME ZONE 'UTC'")
            .await
            .map_err(session_error)?;
        if tx
            .query_opt("SELECT id FROM users WHERE id = $1", &[&user.id()])
            .await
            .map_err(session_error)?
            .is_none()
        {
            return Err(ApiError::Unauthorized(
                "Could not validate credentials".to_string(),
            ));
        }
        let existing = resolve_current_session(&tx, user, now, policy).await?;
        let mut session = match existing {
            Some(s) => s,
            None => return Err(ApiError::NotFound("No active session".to_string())),
        };
        // Pending selection is disposable UI state. Return a nulled projection for
        // stale pointers without persisting any repair; write paths repair on offer/reset.
        let (thread_valid, issue_valid) = pending_validity(
            &tx,
            user,
            session.pending_thread_id,
            session.pending_issue_id,
        )
        .await?;
        if !thread_valid {
            session.pending_thread_id = None;
            session.pending_issue_id = None;
            session.pending_thread_updated_at = None;
        } else if !issue_valid {
            session.pending_issue_id = None;
        }
        // Read-only bootstrap: do not infer bandwidth, checkpoint, or persist timezone.
        // Timezone is returned as stored; client preference is not persisted on GET.
        // Rollback to guarantee zero writes for the GET path.
        tx.rollback().await.map_err(session_error)?;
        Ok(SessionBootstrap {
            session,
            created: false,
        })
    })
    .await;
    match result {
        Err(e) => {
            tracing::debug!(
                error_kind = crate::error_kind(&e),
                "preserved underlying error before mapping"
            );
            Err(ApiError::DatabaseUnavailable)
        }
        Ok(result) => {
            if result.is_ok() {
                drop(pending.0.take());
            }
            result
        }
    }
}

/// Bootstrap with a real clock. Caller must pass the same policy as the Python backend.
pub async fn initialize(
    state: &AppState,
    user: AuthenticatedUser,
    timezone: Option<&str>,
    policy: SessionPolicy,
) -> Result<SessionBootstrap, ApiError> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|e| {
            tracing::debug!(
                error_kind = crate::error_kind(&e),
                "preserved underlying error before mapping"
            );
            corrupt()
        })?
        .as_secs_f64();
    initialize_at(state, user, timezone, policy, now).await
}

/// Bounded, cancellation-safe transactional entry point with deterministic clock for parity.
/// This explicit write command initializes sessions; GET remains pure read-only.
pub async fn initialize_at(
    state: &AppState,
    user: AuthenticatedUser,
    timezone: Option<&str>,
    policy: SessionPolicy,
    now: f64,
) -> Result<SessionBootstrap, ApiError> {
    tokio::time::timeout(
        crate::db::db_budget(state),
        retry_deadlock(|| initialize_once(state, user, timezone, policy, now)),
    )
    .await
    .unwrap_or_else(|e| {
        tracing::debug!(
            error_kind = crate::error_kind(&e),
            "preserved underlying error before mapping"
        );
        Err(ApiError::DatabaseUnavailable)
    })
}
async fn initialize_once(
    state: &AppState,
    user: AuthenticatedUser,
    timezone: Option<&str>,
    policy: SessionPolicy,
    now: f64,
) -> Result<SessionBootstrap, ApiError> {
    SessionPolicy::new(policy.gap_hours, policy.start_die).map_err(|e| {
        tracing::debug!(
            error_kind = crate::error_kind(&e),
            "preserved underlying error before mapping"
        );
        corrupt()
    })?;
    if !now.is_finite() {
        return Err(corrupt());
    }
    let mut pending = Pending(Some(db::checkout(state).await?));
    let result = tokio::time::timeout(crate::db::db_budget(state), async {
        #[allow(clippy::unwrap_used)]
        let tx = pending
            .0
            .as_mut()
            .unwrap()
            .build_transaction()
            .isolation_level(tokio_postgres::IsolationLevel::ReadCommitted)
            .start()
            .await
            .map_err(session_error)?;
        tx.batch_execute("SET LOCAL TIME ZONE 'UTC'")
            .await
            .map_err(session_error)?;
        // Same lock key as Python get_or_create, held through initialization and snapshot.
        tx.query_one(
            "SELECT pg_advisory_xact_lock($1::bigint)",
            &[&(user.id() as i64)],
        )
        .await
        .map_err(session_error)?;
        if tx
            .query_opt(
                "SELECT id FROM users WHERE id = $1 FOR KEY SHARE",
                &[&user.id()],
            )
            .await
            .map_err(session_error)?
            .is_none()
        {
            return Err(ApiError::Unauthorized(
                "Could not validate credentials".to_string(),
            ));
        }
        let existing = resolve_current_session(&tx, user, now, policy).await?;
        let created = existing.is_none();
        let mut session = match existing {
            Some(s) => s,
            None => decode_session(
                &tx.query_one(
                    "INSERT INTO sessions (user_id, started_at,
              start_die, reading_mode_suggested) VALUES ($1,to_timestamp($2),$3,false)
              RETURNING row_to_json(sessions)::text",
                    &[&user.id(), &now, &policy.start_die],
                )
                .await
                .map_err(session_error)?,
            )?,
        };
        // Pending selection is disposable UI state. A legacy writer can leave
        // a stale issue pointer (or a dangling thread) behind; dropping that
        // pointer must not wedge every native Roll request with a 500.
        let (thread_valid, issue_valid) = pending_validity(
            &tx,
            user,
            session.pending_thread_id,
            session.pending_issue_id,
        )
        .await?;
        if !thread_valid {
            tx.execute(
                "UPDATE sessions
                 SET pending_thread_id=NULL,pending_issue_id=NULL,
                     pending_thread_updated_at=NULL
                 WHERE id=$1 AND user_id=$2",
                &[&session.id, &user.id()],
            )
            .await
            .map_err(session_error)?;
            session.pending_thread_id = None;
            session.pending_issue_id = None;
            session.pending_thread_updated_at = None;
        } else if !issue_valid {
            tx.execute(
                "UPDATE sessions SET pending_issue_id=NULL WHERE id=$1 AND user_id=$2",
                &[&session.id, &user.id()],
            )
            .await
            .map_err(session_error)?;
            session.pending_issue_id = None;
        }
        if session.bandwidth_source.is_none() {
            tx.batch_execute("SAVEPOINT bandwidth_inference")
                .await
                .map_err(session_error)?;
            // Python's first history SELECT autoflushes a new ORM session, so
            // started_at is available before infer_bandwidth applies its daypart.
            let prediction =
                super::session_bandwidth::predict(&tx, user, Some(&session.started_at)).await;
            let (level, confidence) = match prediction {
                Ok(prediction) => prediction,
                Err(_) => {
                    tx.batch_execute("ROLLBACK TO SAVEPOINT bandwidth_inference")
                        .await
                        .map_err(session_error)?;
                    tracing::warn!("bandwidth inference failed; using balanced default");
                    ("balanced", 0.1)
                }
            };
            tx.batch_execute("RELEASE SAVEPOINT bandwidth_inference")
                .await
                .map_err(session_error)?;
            tx.execute(
                "UPDATE sessions SET predicted_bandwidth=$2, active_bandwidth=$2,
              bandwidth_confidence=$3, bandwidth_source='inferred', bandwidth_version='v1',
              bandwidth_updated_at=to_timestamp($4) WHERE id=$1 AND user_id=$5",
                &[&session.id, &level, &confidence, &now, &user.id()],
            )
            .await
            .map_err(session_error)?;
        }
        session = decode_session(
            &tx.query_one(
                "SELECT row_to_json(s)::text FROM sessions s WHERE id=$1 AND user_id=$2",
                &[&session.id, &user.id()],
            )
            .await
            .map_err(session_error)?,
        )?;
        // #3230: initialization no longer writes a full-library
        // session_start snapshot. Undo evidence is per-action and
        // event-keyed (issue_service / issue_mutation writers); a new
        // session row carries no restore-to-start checkpoint.
        // Python captured the browser timezone during initialization.
        if let Some(zone) = timezone
            .filter(|_| session.timezone.is_none())
            .and_then(browser_timezone)
        {
            tx.execute(
                "UPDATE sessions SET timezone=$2 WHERE id=$1 AND user_id=$3",
                &[&session.id, &zone, &user.id()],
            )
            .await
            .map_err(session_error)?;
            session.timezone = Some(zone);
        }
        tx.commit().await.map_err(session_error)?;
        Ok(SessionBootstrap { session, created })
    })
    .await;
    match result {
        Err(e) => {
            tracing::debug!(
                error_kind = crate::error_kind(&e),
                "preserved underlying error before mapping"
            );
            Err(ApiError::DatabaseUnavailable)
        }
        Ok(result) => {
            if result.is_ok() {
                drop(pending.0.take());
            }
            result
        }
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

async fn pending_validity(
    tx: &Transaction<'_>,
    user: AuthenticatedUser,
    pending_thread_id: Option<i32>,
    pending_issue_id: Option<i32>,
) -> Result<(bool, bool), ApiError> {
    let row = tx
        .query_one(
            "SELECT
      ($2::int IS NULL OR EXISTS (SELECT 1 FROM threads WHERE id=$2 AND user_id=$1)),
      ($3::int IS NULL OR EXISTS (SELECT 1 FROM issues i JOIN threads t ON t.id=i.thread_id
        WHERE i.id=$3 AND t.user_id=$1 AND ($2::int IS NULL OR i.thread_id=$2)))",
            &[&user.id(), &pending_thread_id, &pending_issue_id],
        )
        .await
        .map_err(session_error)?;
    Ok((row.get(0), row.get(1)))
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
        assert_eq!(
            automatic_die_after(20, &json!({"automatic_die_after":8})),
            8
        );
        for value in [json!(true), json!(8.0), json!("8"), json!(7), Value::Null] {
            assert_eq!(
                automatic_die_after(20, &json!({"automatic_die_after":value})),
                20
            );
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

    #[tokio::test]
    async fn stale_pending_pointers_are_detected_for_repair() {
        let Some(state) = crate::test_support::test_state(2).await else {
            return;
        };
        let _db = crate::test_support::reset_for_test(&state).await;
        let url = crate::test_support::database_url().await;
        let (mut client, connection) = tokio_postgres::connect(&url, tokio_postgres::NoTls)
            .await
            .expect("disposable Postgres");
        tokio::spawn(async move {
            let _ = connection.await;
        });
        client
            .batch_execute(
                "INSERT INTO users (id, username) VALUES (1, 'reader-1'), (2, 'reader-2'); \
                 INSERT INTO threads (id, user_id, title, issues_remaining, status, \
                     queue_position) \
                 VALUES (10, 1, 'First', 1, 'active', 1), \
                        (20, 2, 'Second', 1, 'active', 2); \
                 INSERT INTO issues (id, thread_id, issue_number, status, created_at, position) \
                 VALUES (100, 10, '1', 'unread', now(), 1), (200, 20, '1', 'unread', now(), 1);",
            )
            .await
            .unwrap();
        let tx = client.transaction().await.unwrap();
        let user = AuthenticatedUser::for_test(1);

        assert_eq!(
            pending_validity(&tx, user, Some(10), Some(100))
                .await
                .unwrap(),
            (true, true)
        );
        // Legacy Python Roll can leave an issue from another thread in place.
        assert_eq!(
            pending_validity(&tx, user, Some(10), Some(200))
                .await
                .unwrap(),
            (true, false)
        );
        // A dangling or foreign thread invalidates the whole pending pointer.
        assert_eq!(
            pending_validity(&tx, user, Some(20), None).await.unwrap(),
            (false, true)
        );
        assert_eq!(
            pending_validity(&tx, user, None, None).await.unwrap(),
            (true, true)
        );

        tx.rollback().await.unwrap();
    }

    /// #3230 review: session initialization writes no undo evidence. The
    /// retired writer stamped a full-library `session_start` checkpoint on
    /// every init; per-action writers own undo evidence now, so init must
    /// leave the snapshots table untouched for the user.
    #[tokio::test]
    async fn initialize_writes_no_undo_snapshot() {
        let Some(state) = crate::test_support::test_state(2).await else {
            return;
        };
        let _db = crate::test_support::reset_for_test(&state).await;
        let connection = crate::db::checkout(&state)
            .await
            .expect("fixture connection");
        connection
            .batch_execute("INSERT INTO users (id, username) VALUES (1, 'init-reader');")
            .await
            .unwrap();
        drop(connection);

        let user = AuthenticatedUser::for_test(1);
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs_f64();
        initialize_at(&state, user, None, SessionPolicy::default(), now)
            .await
            .expect("initialize succeeds");

        let connection = crate::db::checkout(&state)
            .await
            .expect("assertion connection");
        let snapshots: i64 = connection
            .query_one("SELECT count(*) FROM snapshots WHERE user_id = 1", &[])
            .await
            .unwrap()
            .get(0);
        assert_eq!(
            snapshots, 0,
            "init creates no session_start/full undo evidence"
        );
    }

    fn deadlock() -> ApiError {
        ApiError::DeadlockDetected
    }

    #[tokio::test]
    async fn deadlock_is_retried_until_the_transaction_succeeds() {
        use std::cell::Cell;
        let calls = Cell::new(0_u32);
        let result: Result<u8, ApiError> = retry_deadlock(|| {
            let attempt = calls.get() + 1;
            calls.set(attempt);
            std::future::ready(if attempt < DEADLOCK_ATTEMPTS {
                Err(deadlock())
            } else {
                Ok(7)
            })
        })
        .await;
        assert_eq!(result.ok(), Some(7));
        assert_eq!(calls.get(), DEADLOCK_ATTEMPTS);
    }

    #[tokio::test]
    async fn persistent_deadlock_returns_the_original_error_after_the_last_attempt() {
        use std::cell::Cell;
        let calls = Cell::new(0_u32);
        let result: Result<u8, ApiError> = retry_deadlock(|| {
            calls.set(calls.get() + 1);
            std::future::ready(Err(deadlock()))
        })
        .await;
        let error = result.err().unwrap();
        assert!(error.is_deadlock());
        assert_eq!(calls.get(), DEADLOCK_ATTEMPTS);
    }

    #[tokio::test]
    async fn non_deadlock_errors_are_returned_without_retrying() {
        use std::cell::Cell;
        let calls = Cell::new(0_u32);
        let result: Result<u8, ApiError> = retry_deadlock(|| {
            calls.set(calls.get() + 1);
            std::future::ready(Err(ApiError::BadRequest("not a deadlock".to_string())))
        })
        .await;
        assert_eq!(result.err().unwrap().status(), StatusCode::BAD_REQUEST);
        assert_eq!(calls.get(), 1);
    }
}
