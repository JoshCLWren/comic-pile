//! Sessionless Roll/Reroll offer over the Reading List candidate pool.
//!
//! The logical die comes from the owner-scoped dice event history, never from
//! the legacy session die. Selection is uniform among the highest-ranked `N`
//! eligible Reading List frontiers, where `N` is that die. Pressing Roll while an
//! offer is pending records one snooze event, steps the die up, excludes the
//! previous offer, and immediately selects again.
use crate::{
    auth::AuthenticatedUser,
    db,
    dice_mutation::{self, DiceCommand},
    dice_state, option_inputs,
    reading_session::{self, SessionPolicy},
    roll_pool::{offer_frontiers, MAX_TEMPORARY_SNOOZES},
    ApiError, AppState,
};
use axum::{extract::State, Json};
use rand::RngExt;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{collections::HashSet, sync::Arc};
use tokio_postgres::IsolationLevel;
use uuid::Uuid;

/// Leave room for the derived snooze key inside the writer's 128-byte limit.
const MAX_OFFER_KEY: usize = 100;

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct RollOfferRequest {
    /// Browser timezone used only by the retained session bridge.
    #[serde(default)]
    pub timezone: Option<String>,
    /// Threads this browser has temporarily snoozed (cookie authority only).
    #[serde(default)]
    pub snoozed_thread_ids: Vec<i32>,
    /// Stable client key; retries return the original offer without re-rolling.
    pub idempotency_key: String,
    /// A Queue action may only reroll the exact pending thread shown to the user.
    #[serde(default)]
    pub expected_pending_thread_id: Option<i32>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct RollOfferResponse {
    pub thread_id: i32,
    pub title: String,
    pub issues_remaining: i32,
    pub queue_position: i32,
    pub die_size: i32,
    pub result: i32,
    pub offset: i32,
    pub snoozed_count: i32,
    pub issue_id: Option<i32>,
    pub issue_number: Option<String>,
    pub next_issue_id: Option<i32>,
    pub next_issue_number: Option<String>,
    pub total_issues: Option<i32>,
    pub reading_progress: Option<String>,
    pub explanation: Option<String>,
    pub last_rolled_result: Option<i32>,
    /// Thread snoozed by this request so the browser can extend its cookie.
    pub snoozed_thread_id: Option<i32>,
}

fn invalid_key() -> ApiError {
    ApiError::Unprocessable("Invalid idempotency key".to_string())
}

fn validate_key(key: &str) -> Result<(), ApiError> {
    let valid_length = (8..=MAX_OFFER_KEY).contains(&key.len());
    let valid_chars = key
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-');
    if valid_length && valid_chars {
        Ok(())
    } else {
        Err(invalid_key())
    }
}

fn empty_pool(has_candidates: bool) -> ApiError {
    ApiError::BadRequest(if has_candidates {
            "No other eligible comics remain. Reset Dice to clear temporary snoozes, or wait until tomorrow."
        } else {
            "No eligible comics to roll. Add comics or resolve reading constraints."
        }.to_string())
}

/// Cookie IDs are exclusion hints only. Intersecting with the live Reading List
/// frontier keeps them from granting or removing anything else, and clearing
/// the cookie restores the thread without touching die history.
fn cookie_exclusions(snoozed: &[i32], eligible: &HashSet<i32>) -> HashSet<i32> {
    snoozed
        .iter()
        .copied()
        .filter(|thread_id| eligible.contains(thread_id))
        .collect()
}

struct OfferMetadata {
    thread_id: i32,
    title: String,
    issues_remaining: i32,
    queue_position: i32,
    total_issues: Option<i32>,
    reading_progress: Option<String>,
    next_unread_issue_id: Option<i32>,
    next_unread_issue_number: Option<String>,
}

/// Load the retained thread projection only. Issue identity always comes from
/// the live evaluated frontier, never from the denormalized stored pointer.
async fn offer_metadata(
    conn: &tokio_postgres::Client,
    user: AuthenticatedUser,
    thread_id: i32,
    candidates: Vec<i32>,
) -> Result<OfferMetadata, ApiError> {
    // The pending Roll view must show the same canonical display position as
    // the Queue list and Thread Detail, not the raw stored `queue_position`.
    let position = crate::threads::display_position_expr("$2", "$1", "$3");
    let sql = format!(
        "SELECT t.id,t.title,t.issues_remaining,t.queue_position,
                t.total_issues,t.reading_progress,
                {position} AS computed_position,
                t.next_unread_issue_id,
                i.issue_number
          FROM threads t
          LEFT JOIN issues i ON i.id = t.next_unread_issue_id AND i.thread_id = t.id
          WHERE t.id=$1 AND t.user_id=$2",
    );
    let row = conn
        .query_opt(&sql, &[&thread_id, &user.id(), &candidates])
        .await
        .map_err(db::query_error)?
        .ok_or_else(|| ApiError::Internal("Roll offer unavailable".to_string()))?;
    // SQL NULL means the thread is outside the active queue; fall back to the
    // stored value instead of panicking on a NULL -> i32 read.
    let computed_position: Option<i32> = row.try_get(6).map_err(db::query_error)?;
    let stored_position: i32 = row.try_get(3).map_err(db::query_error)?;
    Ok(OfferMetadata {
        thread_id: row.try_get(0).map_err(db::query_error)?,
        title: row.try_get(1).map_err(db::query_error)?,
        issues_remaining: row.try_get(2).map_err(db::query_error)?,
        queue_position: computed_position.unwrap_or(stored_position),
        total_issues: row.try_get(4).map_err(db::query_error)?,
        reading_progress: row.try_get(5).map_err(db::query_error)?,
        next_unread_issue_id: row.try_get(7).map_err(db::query_error)?,
        next_unread_issue_number: row.try_get(8).map_err(db::query_error)?,
    })
}

fn response(
    metadata: OfferMetadata,
    issue_id: Option<i32>,
    issue_number: Option<String>,
    die: i32,
    result: i32,
    snoozed_thread_id: Option<i32>,
) -> RollOfferResponse {
    RollOfferResponse {
        thread_id: metadata.thread_id,
        title: metadata.title,
        issues_remaining: metadata.issues_remaining,
        queue_position: metadata.queue_position,
        die_size: die,
        result,
        offset: 0,
        snoozed_count: i32::from(snoozed_thread_id.is_some()),
        next_issue_id: issue_id,
        next_issue_number: issue_number.clone(),
        issue_id,
        issue_number,
        total_issues: metadata.total_issues,
        reading_progress: metadata.reading_progress,
        explanation: None,
        last_rolled_result: Some(result),
        snoozed_thread_id,
    }
}

struct StoredOffer {
    thread_id: i32,
    die: i32,
    result: i32,
    issue_id: Option<i32>,
    issue_number: Option<String>,
    snoozed_thread_id: Option<i32>,
}

/// Return a stored offer for an exact key retry, including the thread this
/// offer snoozed so the browser cookie can reconcile an ambiguous response.
async fn existing_offer(
    conn: &tokio_postgres::Client,
    user: AuthenticatedUser,
    key: &str,
) -> Result<Option<StoredOffer>, ApiError> {
    let row = conn
        .query_opt(
            "SELECT selected_thread_id,die,result,issue_id,issue_number,
                    NULLIF(context->>'snoozed_thread_id','')::int
             FROM events
             WHERE user_id=$1 AND type='roll'
               AND selected_thread_id IS NOT NULL
               AND die IS NOT NULL AND result IS NOT NULL
               AND context->>'roll_offer_key'=$2
             ORDER BY timestamp DESC,id DESC LIMIT 1",
            &[&user.id(), &key],
        )
        .await
        .map_err(db::query_error)?;
    match row {
        Some(row) => Ok(Some(StoredOffer {
            thread_id: row.try_get(0).map_err(db::query_error)?,
            die: row.try_get(1).map_err(db::query_error)?,
            result: row.try_get(2).map_err(db::query_error)?,
            issue_id: row.try_get(3).map_err(db::query_error)?,
            issue_number: row.try_get(4).map_err(db::query_error)?,
            snoozed_thread_id: row.try_get(5).map_err(db::query_error)?,
        })),
        None => Ok(None),
    }
}

/// Text-first cast: the driver binds `context` as text, so `$8::json` makes
/// PostgreSQL infer a JSON parameter and reject the String. `::text::json`
/// keeps the wire type text and performs the cast server-side.
const OFFER_EVENT_INSERT: &str = "INSERT INTO events
   (type,user_id,session_id,selected_thread_id,die,result,issue_id,
    issue_number,selection_method,context,timestamp)
 VALUES ('roll',$1,$2,$3,$4,$5,$6,$7,'rust_uniform',$8::text::json,NOW())
 RETURNING id";

pub(crate) struct OfferWrite<'a> {
    pub session_id: i32,
    pub thread_id: i32,
    pub issue_id: i32,
    pub issue_number: Option<String>,
    pub die: i32,
    pub result: i32,
    pub idempotency_key: &'a str,
    pub snoozed_thread_id: Option<i32>,
}

/// Write the roll event and advance the retained pending bridge atomically.
/// Extracted so the real write path can be exercised against disposable Postgres.
pub(crate) async fn persist_offer(
    tx: &tokio_postgres::Transaction<'_>,
    user: AuthenticatedUser,
    write: OfferWrite<'_>,
) -> Result<i32, ApiError> {
    let context = json!({
        "roll_offer_key": write.idempotency_key,
        "snoozed_thread_id": write.snoozed_thread_id,
    });
    let row = tx
        .query_one(
            OFFER_EVENT_INSERT,
            &[
                &user.id(),
                &write.session_id,
                &write.thread_id,
                &write.die,
                &write.result,
                &write.issue_id,
                &write.issue_number,
                &context.to_string(),
            ],
        )
        .await
        .map_err(db::query_error)?;
    // The legacy rating bridge reads both pending columns; leaving the issue
    // unset would make the next bootstrap fail its pending validation.
    let updated = tx
        .execute(
            "UPDATE sessions
             SET pending_thread_id=$1,pending_issue_id=$2,
                 pending_thread_updated_at=NOW()
             WHERE id=$3 AND user_id=$4",
            &[
                &write.thread_id,
                &write.issue_id,
                &write.session_id,
                &user.id(),
            ],
        )
        .await
        .map_err(db::query_error)?;
    if updated != 1 {
        return Err(ApiError::Conflict(
            "Reading session changed; try again".to_string(),
        ));
    }
    Ok(row.get(0))
}

/// Reject a stale Queue action before recording any snooze/die/offer event.
fn require_expected_pending(expected: Option<i32>, actual: Option<i32>) -> Result<(), ApiError> {
    if expected.is_some() && expected != actual {
        return Err(ApiError::Conflict(
            "Pending roll changed; refresh Queue before snoozing".to_string(),
        ));
    }
    Ok(())
}

pub async fn offer(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Json(request): Json<RollOfferRequest>,
) -> Result<Json<RollOfferResponse>, ApiError> {
    validate_key(&request.idempotency_key)?;
    if request.snoozed_thread_ids.len() > MAX_TEMPORARY_SNOOZES {
        return Err(ApiError::Unprocessable(
            "Too many temporary snoozes".to_string(),
        ));
    }
    // A Roll offer is a write: it may initialize the reader's session when this
    // is their first Roll, while the bootstrap GET stays strictly read-only
    // (#4490, #6497).
    let active = reading_session::resolve_or_initialize(
        &state,
        user,
        request.timezone.as_deref(),
        SessionPolicy::default(),
    )
    .await?;
    // Compute the read-only reading-order snapshot before taking the write
    // connection so this request never nests two pool checkouts.
    let validated = option_inputs::load_option_inputs_contained(&state, user).await?;
    // The canonical position shown for a pending Roll comes from the same
    // evaluated ordering the Queue list and Thread Detail use.
    let eligible_ids = crate::threads::eligible_candidate_ids(&validated)?;
    let candidates = validated.eligible_frontiers().map_err(|e| {
        tracing::debug!(
            error_kind = crate::error_kind(&e),
            "preserved underlying error before mapping"
        );
        ApiError::Internal("Invalid reading constraints".to_string())
    })?;
    if candidates.is_empty() {
        if let Some(problem) = validated.graph_problem() {
            return Err(ApiError::Conflict(format!(
                    "No healthy series remain while a reading constraint cycle exists. {} Open Reading Graph to repair.",
                    problem.summary()
                )));
        }
    }

    let mut pending = crate::dice_api::Pending::new(db::checkout(&state).await?);
    let tx = pending
        .connection()
        .build_transaction()
        .isolation_level(IsolationLevel::ReadCommitted)
        .start()
        .await
        .map_err(db::query_error)?;
    // The write transaction's first statement is the per-reader advisory lock;
    // bootstrap and the read-only snapshot above use their own connections.
    tx.query_one(
        "SELECT pg_advisory_xact_lock($1::bigint)",
        &[&(user.id() as i64)],
    )
    .await
    .map_err(db::query_error)?;

    if let Some(stored) = existing_offer(tx.client(), user, &request.idempotency_key).await? {
        tx.rollback().await.map_err(db::query_error)?;
        let metadata = offer_metadata(
            &*pending.connection(),
            user,
            stored.thread_id,
            eligible_ids.clone(),
        )
        .await?;
        return Ok(Json(response(
            metadata,
            stored.issue_id,
            stored.issue_number,
            stored.die,
            stored.result,
            stored.snoozed_thread_id,
        )));
    }

    // Re-read the pending offer under the lock. The bootstrap snapshot above
    // predates it, so relying on it would let two different-key presses both
    // roll and overwrite the first offer without snoozing it.
    let locked = tx
        .query_opt(
            "SELECT pending_thread_id FROM sessions
             WHERE id=$1 AND user_id=$2 FOR UPDATE",
            &[&active.session.id, &user.id()],
        )
        .await
        .map_err(db::query_error)?
        .ok_or(ApiError::Conflict(
            "Reading session changed; try again".to_string(),
        ))?;
    let previous_offer: Option<i32> = locked.try_get(0).map_err(db::query_error)?;
    require_expected_pending(request.expected_pending_thread_id, previous_offer)?;

    // Temporary snoozes are cookie-owned. Legacy session skip/snooze arrays and
    // the durable Fibonacci backoff must not remove candidates from the new
    // offer, or clearing the midnight cookie could not restore them.
    let mut excluded: HashSet<i32> = HashSet::new();
    let candidate_ids: Vec<i32> = candidates
        .iter()
        .map(|candidate| candidate.thread_id)
        .collect();

    let mut die = dice_state::current_die(&tx, user).await?;
    let mut snoozed_thread_id = None;
    if let Some(previous) = previous_offer {
        let snooze_key = format!("{}-snooze", request.idempotency_key);
        let mutation = dice_mutation::persist_in_transaction(
            &tx,
            user,
            &snooze_key,
            &DiceCommand::Reroll {
                thread_id: previous,
            },
        )
        .await?;
        die = mutation.die_after;
        excluded.insert(previous);
        snoozed_thread_id = Some(previous);
    }

    let eligible_threads: HashSet<i32> = candidate_ids.iter().copied().collect();
    excluded.extend(cookie_exclusions(
        &request.snoozed_thread_ids,
        &eligible_threads,
    ));

    let pool = offer_frontiers(&candidates, &excluded, die);
    if pool.is_empty() {
        tx.rollback().await.map_err(db::query_error)?;
        return Err(empty_pool(!candidates.is_empty()));
    }
    let index = rand::rng().random_range(0..pool.len());
    let selected = pool[index];
    let result = index as i32 + 1;

    let issue_number = validated
        .inputs()
        .core
        .issues
        .iter()
        .find(|issue| issue.id == selected.issue_id)
        .map(|issue| issue.issue_number.clone());
    persist_offer(
        &tx,
        user,
        OfferWrite {
            session_id: active.session.id,
            thread_id: selected.thread_id,
            issue_id: selected.issue_id,
            issue_number: issue_number.clone(),
            die,
            result,
            idempotency_key: &request.idempotency_key,
            snoozed_thread_id,
        },
    )
    .await?;
    tx.commit().await.map_err(db::query_error)?;
    let metadata = offer_metadata(
        &*pending.connection(),
        user,
        selected.thread_id,
        eligible_ids,
    )
    .await?;
    pending.release();
    Ok(Json(response(
        metadata,
        Some(selected.issue_id),
        issue_number,
        die,
        result,
        snoozed_thread_id,
    )))
}

/// Request body for unsnoozing a thread.
#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct UnsnoozeRequest {
    /// The thread ID to unsnooze. Idempotent: an already-removed snooze succeeds.
    pub thread_id: i32,
}

/// Response for unsnooze, mirroring the roll offer shape so the UI can rehydrate.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct UnsnoozeResponse {
    pub thread_id: i32,
    pub title: String,
    pub issues_remaining: i32,
    pub queue_position: i32,
    pub die_size: i32,
    pub result: i32,
    pub offset: i32,
    pub issue_id: Option<i32>,
    pub issue_number: Option<String>,
    pub next_issue_id: Option<i32>,
    pub next_issue_number: Option<String>,
    pub total_issues: Option<i32>,
    pub reading_progress: Option<String>,
    pub explanation: Option<String>,
    pub last_rolled_result: Option<i32>,
    pub unsnoozed_thread_id: Option<i32>,
    /// True when the pending roll and die were restored; false when only the
    /// snooze was removed (older snooze, later die choice, or an already-removed
    /// snooze replayed after a lost response).
    pub restored: bool,
}

/// Remove a temporary snooze. When it is the latest snooze and no later die
/// action exists, also restore it as the pending roll and revert the die.
pub async fn unsnooze(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Json(request): Json<UnsnoozeRequest>,
) -> Result<Json<UnsnoozeResponse>, ApiError> {
    let active = reading_session::bootstrap(&state, user, None, SessionPolicy::default()).await?;

    // Compute the read-only reading-order snapshot before taking the write
    // connection so this request never nests two pool checkouts.
    let validated = option_inputs::load_option_inputs_contained(&state, user).await?;
    let eligible_ids = crate::threads::eligible_candidate_ids(&validated)?;

    let mut pending = crate::dice_api::Pending::new(db::checkout(&state).await?);
    let tx = pending
        .connection()
        .build_transaction()
        .isolation_level(IsolationLevel::ReadCommitted)
        .start()
        .await
        .map_err(db::query_error)?;

    // Per-reader advisory lock, same as offer.
    tx.query_one(
        "SELECT pg_advisory_xact_lock($1::bigint)",
        &[&(user.id() as i64)],
    )
    .await
    .map_err(db::query_error)?;

    // Temporary snoozes are browser-owned (the cookie); the server keeps no
    // snooze list. Removing the cookie entry is the client's job. The pending
    // roll and die are restored only when the newest event of any kind is the
    // snooze of this series, so an unsnooze never erases a newer decision
    // (manual pick, die choice, rating, undo, reset) and a replay after a lost
    // response (newest event: the unsnooze itself) changes nothing.
    let mut die_size = crate::dice_state::current_die(&tx, user).await?;
    let mut restored = false;
    let latest_event = tx
        .query_opt(
            "SELECT type, thread_id, die FROM events
             WHERE user_id = $1
             ORDER BY timestamp DESC, id DESC LIMIT 1",
            &[&user.id()],
        )
        .await
        .map_err(db::query_error)?;
    if let Some(event) = latest_event {
        let event_type: String = event.try_get(0).map_err(db::query_error)?;
        let event_thread: Option<i32> = event.try_get(1).map_err(db::query_error)?;
        // Non-dice events (e.g. queue `reorder`) carry a NULL die; read it
        // as optional and only use it for a matching snooze event.
        let event_die: Option<i32> = event.try_get(2).map_err(db::query_error)?;
        if let ("snooze", Some(thread), Some(die_before)) =
            (event_type.as_str(), event_thread, event_die)
        {
            // The series must still belong in the pool: removing it from the
            // Queue changes status without recording an event.
            let still_active: bool = tx
                .query_opt(
                    "SELECT status = 'active' FROM threads WHERE id = $1 AND user_id = $2",
                    &[&request.thread_id, &user.id()],
                )
                .await
                .map_err(db::query_error)?
                .map(|row| row.get(0))
                .unwrap_or(false);
            if thread == request.thread_id && still_active {
                let updated = tx
                    .execute(
                        "UPDATE sessions
                         SET pending_thread_id=$1, pending_issue_id=NULL, pending_thread_updated_at=NOW()
                         WHERE id=$2 AND user_id=$3",
                        &[&request.thread_id, &active.session.id, &user.id()],
                    )
                    .await
                    .map_err(db::query_error)?;
                if updated != 1 {
                    return Err(ApiError::Conflict(
                        "Reading session changed; try again".to_string(),
                    ));
                }
                let unsnooze_key = format!("{}-unsnooze", Uuid::new_v4());
                let context = json!({
                    "dice_command_key": unsnooze_key,
                    "dice_command": { "kind": "unsnooze", "thread_id": request.thread_id },
                });
                tx.execute(
                    "INSERT INTO events
                       (user_id, type, timestamp, die, die_after, thread_id, context)
                     VALUES ($1, 'unsnooze', clock_timestamp(), $2, $3, $4, $5::text::json)",
                    &[
                        &user.id(),
                        &die_before,
                        &die_before,
                        &request.thread_id,
                        &context.to_string(),
                    ],
                )
                .await
                .map_err(db::query_error)?;
                die_size = die_before;
                restored = true;
            }
        }
    }
    let snoozed_thread = request.thread_id;

    tx.commit().await.map_err(db::query_error)?;

    // Fetch metadata for the restored thread.
    let metadata =
        offer_metadata(&*pending.connection(), user, snoozed_thread, eligible_ids).await?;
    pending.release();

    Ok(Json(UnsnoozeResponse {
        thread_id: metadata.thread_id,
        title: metadata.title,
        issues_remaining: metadata.issues_remaining,
        queue_position: metadata.queue_position,
        die_size,
        result: 0, // No roll result for unsnooze
        offset: 0,
        issue_id: metadata.next_unread_issue_id,
        issue_number: metadata.next_unread_issue_number.clone(),
        next_issue_id: metadata.next_unread_issue_id,
        next_issue_number: metadata.next_unread_issue_number,
        total_issues: metadata.total_issues,
        reading_progress: metadata.reading_progress,
        explanation: None,
        last_rolled_result: None,
        unsnoozed_thread_id: Some(snoozed_thread),
        restored,
    }))
}

/// Documentation-only operation for the mounted v2 Roll unsnooze command.
#[utoipa::path(
    post,
    path = "/api/v2/roll/unsnooze",
    tag = "roll",
    request_body = UnsnoozeRequest,
    responses(
        (status = 200, description = "Restored the previously snoozed roll", body = UnsnoozeResponse),
        (status = 404, description = "Thread not found"),
        (status = 401, description = "Not authenticated"),
        (status = 409, description = "Reading session changed"),
        (status = 500, description = "Unsnooze projection unavailable"),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
pub fn unsnooze_documentation() {}

/// Documentation-only operation for the mounted v2 Roll offer command.
#[utoipa::path(
    post,
    path = "/api/v2/roll/offer",
    tag = "roll",
    request_body = RollOfferRequest,
    responses(
        (status = 200, description = "Recorded Roll offer for the active session", body = RollOfferResponse),
        (status = 400, description = "No eligible thread remains for this roll"),
        (status = 401, description = "Not authenticated"),
        (status = 409, description = "Reading session changed during the offer"),
        (status = 422, description = "Invalid idempotency key or too many temporary snoozes"),
        (status = 500, description = "Roll offer projection unavailable"),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
pub fn offer_documentation() {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{config::Config, router};
    use axum::{
        body::Body,
        http::{Request, StatusCode},
    };
    use tower::ServiceExt;

    #[test]
    fn stale_queue_snooze_cannot_target_a_different_pending_offer() {
        assert!(require_expected_pending(None, None).is_ok());
        assert!(require_expected_pending(None, Some(7)).is_ok());
        assert!(require_expected_pending(Some(7), Some(7)).is_ok());
        assert_eq!(
            require_expected_pending(Some(7), Some(8))
                .unwrap_err()
                .status(),
            StatusCode::CONFLICT
        );
        assert_eq!(
            require_expected_pending(Some(7), None)
                .unwrap_err()
                .status(),
            StatusCode::CONFLICT
        );
    }

    #[test]
    fn rejects_unbounded_or_malformed_idempotency_keys() {
        assert!(validate_key("roll-offer-0123456789").is_ok());
        assert!(validate_key("short").is_err());
        assert!(validate_key(&"a".repeat(MAX_OFFER_KEY + 1)).is_err());
        assert!(validate_key("roll offer key").is_err());
        assert!(validate_key("roll/offer").is_err());
    }

    fn frontier(thread_id: i32) -> crate::reading_constraints::EligibleFrontier {
        crate::reading_constraints::EligibleFrontier {
            thread_id,
            issue_id: thread_id * 100,
            queue_position: thread_id,
        }
    }

    fn ids(pool: &[crate::reading_constraints::EligibleFrontier]) -> Vec<i32> {
        pool.iter().map(|candidate| candidate.thread_id).collect()
    }

    #[test]
    fn exhaustion_is_distinct_from_having_no_eligible_comics() {
        assert!(empty_pool(true)
            .detail()
            .starts_with("No other eligible comics remain."));
        assert!(empty_pool(false)
            .detail()
            .starts_with("No eligible comics to roll."));
    }

    #[test]
    fn snoozes_replenish_from_deeper_eligible_ranks() {
        let candidates: Vec<_> = (1..=4).map(frontier).collect();
        let excluded = HashSet::from([2, 3]);
        let pool = offer_frontiers(&candidates, &excluded, 2);
        // Ranks 2 and 3 are excluded before the d2 limit.
        assert_eq!(ids(&pool), vec![1, 4]);

        let excluded = HashSet::from([3]);
        let pool = offer_frontiers(&candidates, &excluded, 4);
        assert_eq!(ids(&pool), vec![1, 2, 4]);

        assert!(offer_frontiers(&[], &HashSet::new(), 6).is_empty());
    }

    #[test]
    fn cookie_exclusions_are_bounded_and_restore_when_cleared() {
        let eligible = HashSet::from([1, 2, 3]);
        let snoozed = cookie_exclusions(&[2, 9], &eligible);
        assert_eq!(snoozed, HashSet::from([2]));
        assert!(cookie_exclusions(&[], &eligible).is_empty());

        let candidates: Vec<_> = (1..=3).map(frontier).collect();
        let pool = offer_frontiers(&candidates, &snoozed, 3);
        assert_eq!(ids(&pool), vec![1, 3]);

        let cleared = cookie_exclusions(&[], &eligible);
        let pool = offer_frontiers(&candidates, &cleared, 3);
        assert_eq!(
            ids(&pool),
            vec![1, 2, 3],
            "clearing the midnight cookie restores the candidate"
        );
    }

    #[test]
    fn unsnooze_request_shape_requires_explicit_thread_id_and_rejects_unknown_fields() {
        assert!(serde_json::from_str::<UnsnoozeRequest>(r#"{"thread_id": 42}"#).is_ok());
        assert!(
            serde_json::from_str::<UnsnoozeRequest>(r#"{"thread_id": 42, "user_id": 9}"#).is_err()
        );
        assert!(serde_json::from_str::<UnsnoozeRequest>(r#"{}"#).is_err());
    }

    #[test]
    fn request_shape_requires_an_explicit_key_and_rejects_unknown_fields() {
        assert!(serde_json::from_str::<RollOfferRequest>(
            r#"{"idempotency_key":"roll-offer-0123456789","snoozed_thread_ids":[4,8]}"#
        )
        .is_ok());
        assert!(serde_json::from_str::<RollOfferRequest>(
            r#"{"idempotency_key":"roll-offer-0123456789","user_id":9}"#
        )
        .is_err());
        assert!(serde_json::from_str::<RollOfferRequest>(r#"{}"#).is_err());
    }

    #[tokio::test]
    async fn offer_requires_authentication_before_database_access() {
        let config = Config::from_lookup(|name| match name {
            "RUST_ROLL_DATABASE_URL" => Some("postgresql://localhost/unused".into()),
            "RUST_ROLL_JWT_SECRET" => Some("synthetic-secret".into()),
            _ => None,
        })
        .unwrap();
        let app = router(Arc::new(AppState::new(config).unwrap()));
        let response = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v2/roll/offer")
                    .header("content-type", "application/json")
                    .header("cookie", "csrf_token=synthetic-test-csrf")
                    .header("x-csrf-token", "synthetic-test-csrf")
                    .body(Body::from(r#"{"idempotency_key":"roll-offer-0123456789"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    }

    /// Reset the canonical Alembic schema, seed `statements`, and hold the lock.
    async fn seeded(
        url: &str,
        statements: &str,
    ) -> (tokio_postgres::Client, tokio::sync::MutexGuard<'static, ()>) {
        let state = crate::test_support::test_state(2)
            .await
            .expect("disposable PostgreSQL required");
        let guard = crate::test_support::reset_for_test(&state).await;
        let (client, connection) = tokio_postgres::connect(url, tokio_postgres::NoTls)
            .await
            .expect("disposable Postgres");
        tokio::spawn(async move {
            let _ = connection.await;
        });
        client
            .batch_execute(statements)
            .await
            .expect("seed canonical schema");
        (client, guard)
    }

    #[tokio::test]
    async fn stored_offer_lookup_and_metadata_are_owner_scoped() {
        let _admin = crate::test_support::required_test_admin_url();
        let url = crate::test_support::database_url().await;
        let (client, _db) = seeded(
            &url,
            r#"INSERT INTO users (id, username) VALUES (1, 'reader-1'), (2, 'reader-2');
                 INSERT INTO threads
                     (id, user_id, title, issues_remaining, status,
                      queue_position, total_issues, reading_progress)
                 VALUES (10, 1, 'Saga', 3, 'active', 1, 12, '25%');
                 INSERT INTO issues
                     (id, thread_id, issue_number, status, created_at, position)
                 VALUES (100, 10, '1', 'unread', now(), 1);
                 UPDATE threads SET next_unread_issue_id = 100 WHERE id = 10;
                 INSERT INTO events
                     (user_id, type, selected_thread_id, die, result, issue_id,
                      issue_number, context)
                 VALUES (1, 'roll', 10, 6, 2, 100, '1',
                         '{"roll_offer_key":"roll-offer-abc","snoozed_thread_id":7}'::json);"#,
        )
        .await;
        let owner = AuthenticatedUser::for_test(1);
        let other = AuthenticatedUser::for_test(2);

        let stored = existing_offer(&client, owner, "roll-offer-abc")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(stored.thread_id, 10);
        assert_eq!(stored.die, 6);
        assert_eq!(stored.result, 2);
        assert_eq!(stored.issue_id, Some(100));
        assert_eq!(stored.issue_number.as_deref(), Some("1"));
        assert_eq!(stored.snoozed_thread_id, Some(7));
        assert!(existing_offer(&client, other, "roll-offer-abc")
            .await
            .unwrap()
            .is_none());

        let metadata = offer_metadata(&client, owner, 10, Vec::new())
            .await
            .unwrap();
        assert_eq!(metadata.thread_id, 10);
        assert_eq!(metadata.title, "Saga");
        assert!(offer_metadata(&client, other, 10, Vec::new())
            .await
            .is_err());
    }

    #[tokio::test]
    async fn offer_metadata_uses_canonical_display_position() {
        let _admin = crate::test_support::required_test_admin_url();
        let url = crate::test_support::database_url().await;
        let (client, _db) = seeded(
            &url,
            r#"INSERT INTO users (id, username) VALUES (1, 'reader-1');
                 INSERT INTO threads
                     (id, user_id, title, issues_remaining, status, queue_position)
                 VALUES (10, 1, 'Late', 0, 'active', 30),
                        (11, 1, 'Early', 0, 'active', 10),
                        (12, 1, 'Middle', 0, 'active', 20);"#,
        )
        .await;
        let owner = AuthenticatedUser::for_test(1);

        // Every thread is an evaluated candidate, so the canonical ranking is
        // purely queue_position: Early -> 1, Middle -> 2, Late -> 3. The old
        // code forwarded the raw stored positions (10/20/30) instead.
        let late = offer_metadata(&client, owner, 10, vec![10, 11, 12])
            .await
            .unwrap();
        assert_eq!(late.queue_position, 3);
        let middle = offer_metadata(&client, owner, 12, vec![10, 11, 12])
            .await
            .unwrap();
        assert_eq!(middle.queue_position, 2);
        let early = offer_metadata(&client, owner, 11, vec![10, 11, 12])
            .await
            .unwrap();
        assert_eq!(early.queue_position, 1);
    }

    #[tokio::test]
    async fn offer_event_insert_binds_text_json_context() {
        let _admin = crate::test_support::required_test_admin_url();
        let url = crate::test_support::database_url().await;
        let (client, _db) = seeded(
            &url,
            r#"INSERT INTO users (id, username) VALUES (1, 'reader-1');
                 INSERT INTO sessions (id, user_id, start_die) VALUES (1, 1, 6);
                 INSERT INTO threads
                     (id, user_id, title, issues_remaining, status, queue_position)
                 VALUES (10, 1, 'First', 1, 'active', 1);
                 INSERT INTO issues
                     (id, thread_id, issue_number, status, created_at, position)
                 VALUES (100, 10, '1', 'unread', now(), 1);"#,
        )
        .await;
        let context = json!({
            "roll_offer_key": "roll-offer-0123456789",
            "snoozed_thread_id": null,
        })
        .to_string();

        // This is the production binding: a Rust String for a text parameter
        // cast server-side to JSON. `$8::json` makes the driver infer JSON and
        // rejects the String, which is the 500 this regression pins.
        let row = client
            .query_one(
                OFFER_EVENT_INSERT,
                &[
                    &1i32,
                    &1i32,
                    &10i32,
                    &6i32,
                    &1i32,
                    &100i32,
                    &Some("1".to_string()),
                    &context,
                ],
            )
            .await
            .unwrap();
        assert!(row.get::<_, i32>(0) > 0);
    }

    #[tokio::test]
    async fn persist_offer_writes_the_event_and_pending_bridge() {
        let _admin = crate::test_support::required_test_admin_url();
        let url = crate::test_support::database_url().await;
        let (mut client, _db) = seeded(
            &url,
            r#"INSERT INTO users (id, username) VALUES (1, 'reader-1');
                 INSERT INTO sessions (id, user_id, start_die) VALUES (1, 1, 6);
                 INSERT INTO threads
                     (id, user_id, title, issues_remaining, status, queue_position)
                 VALUES (10, 1, 'First', 1, 'active', 1);
                 INSERT INTO issues
                     (id, thread_id, issue_number, status, created_at, position)
                 VALUES (100, 10, '1', 'unread', now(), 1);"#,
        )
        .await;
        let user = AuthenticatedUser::for_test(1);

        let tx = client.transaction().await.unwrap();
        let event_id = persist_offer(
            &tx,
            user,
            OfferWrite {
                session_id: 1,
                thread_id: 10,
                issue_id: 100,
                issue_number: Some("1".to_string()),
                die: 8,
                result: 2,
                idempotency_key: "test-offer-write-001",
                snoozed_thread_id: Some(9),
            },
        )
        .await
        .unwrap();
        tx.commit().await.unwrap();

        let event = client
            .query_one(
                "SELECT type,user_id,session_id,selected_thread_id,die,result,
                        issue_id,issue_number,context->>'roll_offer_key',
                        context->>'snoozed_thread_id'
                 FROM events WHERE id=$1",
                &[&event_id],
            )
            .await
            .unwrap();
        assert_eq!(event.get::<_, String>(0), "roll");
        assert_eq!(event.get::<_, i32>(1), 1);
        assert_eq!(event.get::<_, i32>(2), 1);
        assert_eq!(event.get::<_, i32>(3), 10);
        assert_eq!(event.get::<_, i32>(4), 8);
        assert_eq!(event.get::<_, i32>(5), 2);
        assert_eq!(event.get::<_, i32>(6), 100);
        assert_eq!(event.get::<_, String>(7), "1");
        assert_eq!(event.get::<_, String>(8), "test-offer-write-001");
        assert_eq!(event.get::<_, String>(9), "9");

        let pending = client
            .query_one(
                "SELECT pending_thread_id,pending_issue_id FROM sessions WHERE id=1",
                &[],
            )
            .await
            .unwrap();
        assert_eq!(pending.get::<_, i32>(0), 10);
        assert_eq!(pending.get::<_, i32>(1), 100);

        let stored = existing_offer(&client, user, "test-offer-write-001")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(stored.thread_id, 10);
        assert_eq!(stored.die, 8);
        assert_eq!(stored.result, 2);
        assert_eq!(stored.snoozed_thread_id, Some(9));

        // Regression from the retired v1 snooze route tests (#283): the offer
        // writes exactly one roll event, for the replacement, never a phantom
        // roll for the snoozed thread.
        let rolls = client
            .query_one(
                "SELECT COUNT(*), COUNT(*) FILTER (WHERE selected_thread_id=9) FROM events",
                &[],
            )
            .await
            .unwrap();
        assert_eq!(rolls.get::<_, i64>(0), 1);
        assert_eq!(rolls.get::<_, i64>(1), 0);
    }

    #[tokio::test]
    async fn stale_authenticated_queue_offer_returns_conflict_without_mutation() {
        let _admin = crate::test_support::required_test_admin_url();
        let state = crate::test_support::test_state(2)
            .await
            .expect("disposable PostgreSQL required");
        let _guard = crate::test_support::reset_for_test(&state).await;
        let url = crate::test_support::database_url().await;
        let (client, connection) = tokio_postgres::connect(&url, tokio_postgres::NoTls)
            .await
            .expect("disposable Postgres");
        tokio::spawn(async move {
            let _ = connection.await;
        });
        client
            .batch_execute(
                r#"INSERT INTO users (id, username) VALUES (1, 'route-reader');
                 INSERT INTO threads
                     (id, user_id, title, issues_remaining, status, queue_position)
                 VALUES (8, 1, 'Eight', 1, 'active', 1);
                 INSERT INTO issues
                     (id, thread_id, issue_number, status, created_at, position)
                 VALUES (80, 8, '1', 'unread', now(), 1);
                 INSERT INTO sessions (id, user_id, start_die, pending_thread_id,
                     pending_issue_id, pending_thread_updated_at)
                 VALUES (1, 1, 6, 8, 80, now());"#,
            )
            .await
            .expect("seed canonical schema");

        let app = router(state);
        let token = jsonwebtoken::encode(
            &jsonwebtoken::Header::default(),
            &json!({
                "sub": "route-reader",
                "type": "access",
                "jti": "stale-offer-route-token",
            }),
            &jsonwebtoken::EncodingKey::from_secret(
                crate::test_support::TEST_JWT_SECRET.as_bytes(),
            )
            .unwrap(),
        )
        .unwrap();
        let response = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v2/roll/offer")
                    .header("content-type", "application/json")
                    .header("authorization", format!("Bearer {token}"))
                    .header("cookie", "csrf_token=synthetic-test-csrf")
                    .header("x-csrf-token", "synthetic-test-csrf")
                    .body(Body::from(
                        r#"{"idempotency_key":"roll-offer-stale-012345","expected_pending_thread_id":7}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::CONFLICT);

        let pending: i32 = client
            .query_one("SELECT pending_thread_id FROM sessions WHERE id = 1", &[])
            .await
            .unwrap()
            .get(0);
        let events: i64 = client
            .query_one("SELECT count(*) FROM events WHERE user_id = 1", &[])
            .await
            .unwrap()
            .get(0);
        assert_eq!(pending, 8);
        assert_eq!(events, 0);
    }

    #[tokio::test]
    async fn offer_initializes_a_session_for_a_reader_with_none() {
        let _admin = crate::test_support::required_test_admin_url();
        let state = crate::test_support::test_state(2)
            .await
            .expect("disposable PostgreSQL required");
        let _guard = crate::test_support::reset_for_test(&state).await;
        let url = crate::test_support::database_url().await;
        let (client, connection) = tokio_postgres::connect(&url, tokio_postgres::NoTls)
            .await
            .expect("disposable Postgres");
        tokio::spawn(async move {
            let _ = connection.await;
        });
        client
            .batch_execute(
                r#"INSERT INTO users (id, username) VALUES (1, 'fresh-reader');
                 INSERT INTO threads
                     (id, user_id, title, issues_remaining, status, queue_position)
                 VALUES (9, 1, 'Fresh', 1, 'active', 1);
                 INSERT INTO issues
                     (id, thread_id, issue_number, status, created_at, position)
                 VALUES (90, 9, '1', 'unread', now(), 1);"#,
            )
            .await
            .expect("seed canonical schema");
        let sessions: i64 = client
            .query_one("SELECT count(*) FROM sessions WHERE user_id = 1", &[])
            .await
            .unwrap()
            .get(0);
        assert_eq!(sessions, 0);

        let app = router(state);
        let token = jsonwebtoken::encode(
            &jsonwebtoken::Header::default(),
            &json!({
                "sub": "fresh-reader",
                "type": "access",
                "jti": "fresh-offer-route-token",
            }),
            &jsonwebtoken::EncodingKey::from_secret(
                crate::test_support::TEST_JWT_SECRET.as_bytes(),
            )
            .unwrap(),
        )
        .unwrap();
        let response = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v2/roll/offer")
                    .header("content-type", "application/json")
                    .header("authorization", format!("Bearer {token}"))
                    .header("cookie", "csrf_token=synthetic-test-csrf")
                    .header("x-csrf-token", "synthetic-test-csrf")
                    .body(Body::from(
                        r#"{"idempotency_key":"roll-offer-fresh-012345"}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);

        // The first Roll write initializes the session the read-only bootstrap
        // projection refuses to create (#4490, #6497).
        let sessions: i64 = client
            .query_one("SELECT count(*) FROM sessions WHERE user_id = 1", &[])
            .await
            .unwrap()
            .get(0);
        assert_eq!(sessions, 1);
        let pending: Option<i32> = client
            .query_one(
                "SELECT pending_thread_id FROM sessions WHERE user_id = 1",
                &[],
            )
            .await
            .unwrap()
            .get(0);
        assert_eq!(pending, Some(9));
    }
}
