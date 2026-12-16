//! Session resolution and event-derived pending offer for write paths.
//!
//! There is no bootstrap GET anymore (#4299 retired it) and Roll writers no
//! longer initialize a session (#4350). A session row, when one already
//! exists, is resolved read-only under the caller's per-reader advisory lock
//! and its pending bridge is advanced in place; readers without one derive
//! the pending offer from `events` instead and none is created.

use crate::{
    auth::AuthenticatedUser,
    db,
    reading_mode::ReadingModeResponse,
    reading_session::{self, SessionPolicy},
    ApiError,
};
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
                       OR (c.context->>'source' = 'roll_offer'
                           AND (c.issue_id = n.issue_id
                                OR (n.issue_id IS NULL
                                    AND c.thread_id = n.thread_id)))))",
            &[&user.id()],
        )
        .await
        .map_err(db::query_error)?;
    Ok(row.map(|row| (row.get(0), row.get(1))))
}

/// Resolve the pending offer under the caller's advisory lock: the optional
/// live session (read-only via `current_session_id`) plus the previous
/// offered thread. With a session, the pending pointer is re-read
/// `FOR UPDATE` exactly as before (a vanished row conflicts); without one,
/// the previous offer is event-derived and no session is created.
pub(crate) async fn pending_offer_thread(
    tx: &Transaction<'_>,
    user: AuthenticatedUser,
) -> Result<(Option<i32>, Option<i32>), ApiError> {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs_f64())
        .unwrap_or(0.0);
    let session_id =
        reading_session::current_session_id(tx, user, now, SessionPolicy::default()).await?;
    let previous = match session_id {
        Some(id) => {
            let locked = tx
                .query_opt(
                    "SELECT pending_thread_id FROM sessions
                      WHERE id = $1 AND user_id = $2 FOR UPDATE",
                    &[&id, &user.id()],
                )
                .await
                .map_err(db::query_error)?
                .ok_or(ApiError::Conflict(
                    "Reading session changed; try again".to_string(),
                ))?;
            locked.try_get(0).map_err(db::query_error)?
        }
        None => event_pending_offer(tx, user)
            .await?
            .map(|(thread, _)| thread),
    };
    Ok((session_id, previous))
}

/// Whether a Roll-offer completion for this exact issue still owns the
/// pending offer: the legacy session bridge match first (locking the row,
/// as before), otherwise the event-derived pending offer. A direct Save
/// never retires it; a consumed or superseded offer reports `false`.
pub(crate) async fn roll_offer_still_pending(
    tx: &Transaction<'_>,
    user: AuthenticatedUser,
    issue_id: i32,
    thread_id: i32,
) -> Result<bool, ApiError> {
    let bridged = tx
        .query_opt(
            "SELECT 1 FROM sessions
              WHERE user_id = $1 AND ended_at IS NULL
                AND (pending_issue_id = $2
                     OR (pending_issue_id IS NULL AND pending_thread_id = $3))
              FOR UPDATE",
            &[&user.id(), &issue_id, &thread_id],
        )
        .await
        .map_err(db::query_error)?;
    if bridged.is_some() {
        return Ok(true);
    }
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

/// Effective reading-mode state: the newest `reading_mode` event wins over
/// the legacy session-row columns, which are consulted only when no such
/// event exists. Every mode writer updates both in one transaction, so the
/// event stream is a superset of row writes — a stale row value (e.g. from
/// a fresh `initialize` insert) can never shadow a newer event.
pub(crate) async fn effective_reading_mode(
    tx: &Transaction<'_>,
    user: AuthenticatedUser,
    session_id: Option<i32>,
) -> Result<ReadingModeResponse, ApiError> {
    let event = tx
        .query_opt(
            "SELECT context FROM events
             WHERE user_id = $1 AND type = $2 ORDER BY id DESC LIMIT 1",
            &[&user.id(), &READING_MODE_EVENT],
        )
        .await
        .map_err(db::query_error)?;
    if let Some(event) = event {
        let context: serde_json::Value = event.get(0);
        return Ok(mode_from_context(&context));
    }
    if let Some(id) = session_id {
        let row = tx
            .query_opt(
                "SELECT reading_bandwidth, reading_intent, reading_mode_source,
                        reading_mode_suggested
                 FROM sessions WHERE id = $1 AND user_id = $2",
                &[&id, &user.id()],
            )
            .await
            .map_err(db::query_error)?;
        if let Some(row) = row {
            return Ok(ReadingModeResponse {
                bandwidth: row.get(0),
                intent: row.get(1),
                source: row.get(2),
                suggested: row.get(3),
            });
        }
    }
    Ok(ReadingModeResponse {
        bandwidth: None,
        intent: None,
        source: None,
        suggested: false,
    })
}

/// Persist one mode transition: update the legacy session row when a live
/// one exists (the bridge readers still consult it) and append the
/// `reading_mode` event carrying the full resulting state — but only when
/// the effective state actually changes. Repeated no-op dismissals or
/// suggestions therefore accumulate no durable rows (the #7092 sessionless
/// dismissal wrote nothing at all). The caller holds the queue+session
/// locks, so the before-image read and the write are one atomic unit.
pub(crate) async fn persist_reading_mode(
    tx: &Transaction<'_>,
    user: AuthenticatedUser,
    session_id: Option<i32>,
    state: &ReadingModeResponse,
) -> Result<(), ApiError> {
    let changed = effective_reading_mode(tx, user, session_id).await? != *state;
    if let Some(id) = session_id {
        tx.execute(
            "UPDATE sessions
             SET reading_bandwidth=$1, reading_intent=$2, reading_mode_source=$3,
                 reading_mode_suggested=$4
             WHERE id=$5 AND user_id=$6",
            &[
                &state.bandwidth,
                &state.intent,
                &state.source,
                &state.suggested,
                &id,
                &user.id(),
            ],
        )
        .await
        .map_err(db::query_error)?;
    }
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
        "INSERT INTO events (type,user_id,session_id,context,timestamp)
         VALUES ($1,$2,$3,$4::text::json,NOW())",
        &[
            &READING_MODE_EVENT,
            &user.id(),
            &session_id,
            &serde_json::to_string(&context)
                .map_err(|_| ApiError::Internal("Invalid reading-mode state".to_string()))?,
        ],
    )
    .await
    .map_err(db::query_error)?;
    Ok(())
}
