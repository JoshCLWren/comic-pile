//! Event-derived pending offer and reading-mode writes (#3230).
//!
//! There is no bootstrap GET anymore (#4299 retired it), Roll writers no
//! longer initialize a session (#4350), and the legacy session storage was
//! dropped by #5886. The pending offer is derived from `events` alone for
//! every reader, and the per-reader advisory lock the writers already hold
//! serializes concurrent Roll decisions. Reading-mode state is event-sourced
//! too (U1797453837 backfill).

use crate::{auth::AuthenticatedUser, db, reading_mode::ReadingModeResponse, ApiError};
use tokio_postgres::Transaction;

/// Event type carrying reading-mode state transitions (#4350). Internal
/// storage only: activity primaries exclude it (see `activity.rs`), and no
/// die/pending derivation reads it.
pub(crate) const READING_MODE_EVENT: &str = "reading_mode";

/// Newest pending offer derived from `events`: the latest offer-setting
/// event (`roll` with a selected thread, or an unsnooze restore) that no
/// newer consuming event retired. Consumption mirrors the session bridge:
/// Reset clears any pending offer, and a Roll-offer completion
/// (`context.source = 'roll_offer'`) retires the exact issue it completed
/// (or the thread of a thread-only pending pointer). Direct reads/rates do
/// not retire it. Returns `(thread_id, issue_id)`; the issue is `None` for
/// unsnooze-restored pointers, matching the bridge's thread-only shape.
pub(crate) async fn event_pending_offer(
    tx: &Transaction<'_>,
    user: AuthenticatedUser,
) -> Result<Option<(i32, Option<i32>)>, ApiError> {
    let row = tx
        .query_opt(
            "WITH newest AS (
               SELECT id, thread_id, issue_id FROM (
                 SELECT id, selected_thread_id AS thread_id, issue_id
                   FROM events
                  WHERE user_id = $1 AND type = 'roll'
                    AND selected_thread_id IS NOT NULL
                 UNION ALL
                 SELECT id, thread_id, NULL::int
                   FROM events
                  WHERE user_id = $1 AND type = 'unsnooze'
                    AND thread_id IS NOT NULL
               ) setting_events
               ORDER BY id DESC LIMIT 1
             )
             SELECT n.thread_id, n.issue_id FROM newest n
             WHERE NOT EXISTS (
               SELECT 1 FROM events c
                WHERE c.user_id = $1 AND c.id > n.id
                  AND (c.type = 'reset_dice'
                       OR (c.event_source = 'roll_offer'
                           AND (c.issue_id = n.issue_id
                                OR (n.issue_id IS NULL
                                    AND c.thread_id = n.thread_id)))))",
            &[&user.id()],
        )
        .await
        .map_err(db::query_error)?;
    Ok(row.map(|row| (row.get(0), row.get(1))))
}

/// Whether a Roll-offer completion for this exact issue still owns the
/// pending offer, derived from `events` alone (#3230: the legacy session
/// bridge is retired, so it is neither read nor written). A direct Save
/// never retires the offer; a consumed or superseded offer reports `false`.
/// The caller holds the per-reader advisory lock, which serializes this
/// check against every other Roll decision.
pub(crate) async fn roll_offer_still_pending(
    tx: &Transaction<'_>,
    user: AuthenticatedUser,
    issue_id: i32,
    thread_id: i32,
) -> Result<bool, ApiError> {
    Ok(event_pending_offer(tx, user)
        .await?
        .is_some_and(|(thread, issue)| {
            issue == Some(issue_id) || (issue.is_none() && thread == thread_id)
        }))
}

/// Take the per-reader session advisory lock (the lock `initialize` held).
pub(crate) async fn lock_session(
    tx: &Transaction<'_>,
    user: AuthenticatedUser,
) -> Result<(), ApiError> {
    tx.query_one(
        "SELECT pg_advisory_xact_lock($1::bigint)",
        &[&(user.id() as i64)],
    )
    .await
    .map_err(db::query_error)?;
    Ok(())
}

fn mode_from_context(context: &serde_json::Value) -> ReadingModeResponse {
    let text = |key: &str| {
        context
            .get(key)
            .and_then(|v| v.as_str())
            .map(str::to_string)
    };
    ReadingModeResponse {
        bandwidth: text("bandwidth"),
        intent: text("intent"),
        source: text("source"),
        suggested: context
            .get("suggested")
            .and_then(|v| v.as_bool())
            .unwrap_or(false),
    }
}

fn mode_from_typed_or_context(
    bandwidth: Option<String>,
    intent: Option<String>,
    source: Option<String>,
    suggested: Option<bool>,
    context: Option<serde_json::Value>,
) -> ReadingModeResponse {
    if bandwidth.is_some() || intent.is_some() || source.is_some() || suggested.is_some() {
        return ReadingModeResponse {
            bandwidth,
            intent,
            source,
            suggested: suggested.unwrap_or(false),
        };
    }
    match context {
        Some(context) => mode_from_context(&context),
        None => ReadingModeResponse {
            bandwidth: None,
            intent: None,
            source: None,
            suggested: false,
        },
    }
}

/// Effective reading-mode state: the newest owner-scoped `reading_mode`
/// event wins; with no event the state is empty. Typed columns are preferred;
/// legacy context JSON is the fallback during rollout (#8275).
pub(crate) async fn effective_reading_mode(
    tx: &Transaction<'_>,
    user: AuthenticatedUser,
) -> Result<ReadingModeResponse, ApiError> {
    let event = tx
        .query_opt(
            "SELECT reading_bandwidth, reading_intent, event_source, reading_suggested, context
             FROM events
             WHERE user_id = $1 AND type = $2 ORDER BY id DESC LIMIT 1",
            &[&user.id(), &READING_MODE_EVENT],
        )
        .await
        .map_err(db::query_error)?;
    if let Some(event) = event {
        let bandwidth: Option<String> = event.try_get(0).map_err(db::query_error)?;
        let intent: Option<String> = event.try_get(1).map_err(db::query_error)?;
        let source: Option<String> = event.try_get(2).map_err(db::query_error)?;
        let suggested: Option<bool> = event.try_get(3).map_err(db::query_error)?;
        let context: Option<serde_json::Value> = event.try_get(4).map_err(db::query_error)?;
        return Ok(mode_from_typed_or_context(
            bandwidth, intent, source, suggested, context,
        ));
    }
    Ok(ReadingModeResponse {
        bandwidth: None,
        intent: None,
        source: None,
        suggested: false,
    })
}

/// Persist one mode transition: append the `reading_mode` event carrying the
/// full resulting state — but only when the effective state actually changes.
/// Repeated no-op dismissals or suggestions therefore accumulate no durable
/// rows (the #7092 sessionless dismissal wrote nothing at all). #3230: the
/// event is the only durable record. The caller holds the queue+reader locks,
/// so the before-image read and the write are one atomic unit.
pub(crate) async fn persist_reading_mode(
    tx: &Transaction<'_>,
    user: AuthenticatedUser,
    state: &ReadingModeResponse,
) -> Result<(), ApiError> {
    let changed = effective_reading_mode(tx, user).await? != *state;
    if !changed {
        return Ok(());
    }
    let context = serde_json::json!({
        "bandwidth": state.bandwidth,
        "intent": state.intent,
        "source": state.source,
        "suggested": state.suggested,
    });
    tx.execute(
        "INSERT INTO events (type,user_id,context,timestamp,event_source,reading_bandwidth,reading_intent,reading_suggested)
         VALUES ($1,$2,$3::text::json,NOW(),$4,$5,$6,$7)",
        &[
            &READING_MODE_EVENT,
            &user.id(),
            &serde_json::to_string(&context)
                .map_err(|_| ApiError::Internal("Invalid reading-mode state".to_string()))?,
            &state.source.as_deref(),
            &state.bandwidth.as_deref(),
            &state.intent.as_deref(),
            &state.suggested,
        ],
    )
    .await
    .map_err(db::query_error)?;
    Ok(())
}
