//! Sessionless Roll/Reroll offer over the Reading List candidate pool.
//!
//! The logical die comes from the owner-scoped dice event history, never from
//! the legacy session die. Selection is uniform among the highest-ranked `N`
//! eligible Reading List frontiers, where `N` is that die. Roll Again names the
//! pending offer it passes (`expected_pending_thread_id`); the server then
//! records one snooze event, steps the die up, excludes that offer, and
//! immediately selects again. A Roll without that name is a fresh roll.
use crate::{
    auth::{AuthenticatedUser, VerifiedAccessClaims},
    db,
    dice_mutation::{self, DiceCommand},
    dice_state, option_inputs,
    roll_faces::{self, SystemFaceRng},
    roll_pool::{offer_frontiers, MAX_TEMPORARY_SNOOZES},
    roll_resources::mutation_projection::eligible_from_snapshot,
    ApiError, AppState,
};
use axum::{extract::{Query, State}, Json};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{collections::HashSet, sync::Arc, time::Instant};
use tokio_postgres::IsolationLevel;
use uuid::Uuid;

pub(crate) mod result_view;
mod names;
mod timing;
mod write;
mod latest_roll;
pub(crate) use latest_roll::latest_roll_for_issue;
pub mod write_through;
use names::{graph_problem_summary, issue_number};
use timing::{timed, Phase};
use write::{existing_offer, persist_offer, OfferSequence, OfferWrite};

/// Leave room for the derived snooze key inside the writer's 128-byte limit.
const MAX_OFFER_KEY: usize = 100;

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct RollOfferRequest {
    /// Browser timezone; a named snooze expires at its next local midnight
    /// in this zone (#7903). Offers persist no session (#4350).
    #[serde(default)]
    pub timezone: Option<String>,
    /// Threads this browser has temporarily snoozed (cookie authority only).
    #[serde(default)]
    pub snoozed_thread_ids: Vec<i32>,
    /// Stable client key; retries return the original offer without re-rolling.
    pub idempotency_key: String,
    /// Roll Again and Queue actions name the exact pending thread they pass;
    /// only a named offer is snoozed. Omit it for a fresh Roll.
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
    /// One-based physical faces the die landed on, in order.
    pub face_landings: Vec<usize>,
    /// One-based face that resolved this offer.
    pub resolving_face: usize,
    /// One-based direct comic face of the final comic.
    pub direct_face: usize,
    // not-pagination: legacy Roll offer display field kept for wire
    // compatibility; it is not a list page position.
    pub offset: i32,
    pub snoozed_count: i32,
    #[schema(required)]
    pub issue_id: Option<i32>,
    #[schema(required)]
    pub issue_number: Option<String>,
    #[schema(required)]
    pub next_issue_id: Option<i32>,
    #[schema(required)]
    pub next_issue_number: Option<String>,
    #[schema(required)]
    pub total_issues: Option<i32>,
    #[schema(required)]
    pub reading_progress: Option<String>,
    #[schema(required)]
    pub explanation: Option<String>,
    #[schema(required)]
    pub last_rolled_result: Option<i32>,
    /// Thread snoozed by this request so the browser can extend its cookie.
    #[schema(required)]
    pub snoozed_thread_id: Option<i32>,
    /// Display data for the offered comic, from stored data only (#7497).
    /// The server always sends it, and null only when the offer names no
    /// issue. The schema keeps it optional so the change stays additive for
    /// clients and fixtures written before it.
    pub result_view: Option<result_view::RollResultView>,
    #[serde(flatten)]
    pub write_through: write_through::RollWriteThrough,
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

/// Load the thread projection and the result view on one connection.
///
/// Both reads are sent together, so tokio-postgres pipelines them and the
/// result view adds no network round trip to the offer.
async fn offer_display(
    conn: &tokio_postgres::Client,
    user: AuthenticatedUser,
    thread_id: i32,
    candidates: Vec<i32>,
    issue_id: Option<i32>,
) -> Result<OfferDisplay, ApiError> {
    // The offer never sets `explanation`, so the view's reason matches it.
    let explanation: Option<String> = None;
    let (metadata, view) = tokio::try_join!(
        offer_metadata(conn, user, thread_id, candidates),
        result_view::load(conn, user, issue_id, explanation),
    )?;
    Ok(OfferDisplay { metadata, view })
}

/// Thread projection plus the offered comic's result view.
struct OfferDisplay {
    metadata: OfferMetadata,
    view: Option<result_view::RollResultView>,
}

fn response(
    display: OfferDisplay,
    issue_id: Option<i32>,
    issue_number: Option<String>,
    die: i32,
    result: i32,
    snoozed_thread_id: Option<i32>,
    sequence: &OfferSequence,
) -> RollOfferResponse {
    let OfferDisplay {
        metadata,
        view: result_view,
    } = display;
    RollOfferResponse {
        thread_id: metadata.thread_id,
        title: metadata.title,
        issues_remaining: metadata.issues_remaining,
        queue_position: metadata.queue_position,
        die_size: die,
        result,
        face_landings: sequence.landings.clone(),
        resolving_face: sequence.resolving_face,
        direct_face: sequence.direct_face,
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
        result_view,
        write_through: Default::default(),
    }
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

/// Draw one offer from the eligible pool on an injectable RNG.
///
/// Kept pure so a scripted RNG can prove an automatic Roll Again repeats on
/// the frozen plan without any write, snooze, die step or extra request.
fn draw_offer(
    pool: &[crate::reading_constraints::EligibleFrontier],
    die: i32,
    deep_cut: Option<roll_faces::ActionTarget>,
    finish_him: Option<roll_faces::ActionTarget>,
    rng: &mut impl roll_faces::FaceRng,
) -> Option<(crate::reading_constraints::EligibleFrontier, OfferSequence)> {
    let plan = roll_faces::plan::plan_pool(pool, die, deep_cut, finish_him);
    let drawn = roll_faces::draw(&plan, rng)?;
    let selected = *pool.get(drawn.direct_face.checked_sub(1)?)?;
    Some((selected, OfferSequence::from_draw(&drawn)))
}

#[utoipa::path(
    post,
    path = "/api/v2/roll/offer",
    tag = "roll",
    operation_id = "offer",
    request_body = RollOfferRequest,
    responses(
        (status = 200, description = "Recorded Roll offer for the active session", body = RollOfferResponse),
        (status = 400, description = "No eligible thread remains for this roll; a body that is not valid JSON is plain text", body = crate::ErrorBody<'static>),
        (status = 415, description = "Body is not application/json (plain text)"),
        (status = 401, description = "Not authenticated", body = crate::ErrorBody<'static>),
        (status = 409, description = "Reading session changed during the offer", body = crate::ErrorBody<'static>),
        (status = 422, description = "Invalid idempotency key or too many temporary snoozes, or the JSON body does not match the request schema (plain text)", body = crate::ErrorBody<'static>),
        (status = 500, description = "Roll offer projection unavailable", body = crate::ErrorBody<'static>),
        (status = 503, description = "Database temporarily unavailable", body = crate::ErrorBody<'static>)
    ),
    security(("HTTPBearer" = []))
)]
pub async fn offer(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    claims: VerifiedAccessClaims,
    Json(request): Json<RollOfferRequest>,
) -> Result<Json<RollOfferResponse>, ApiError> {
    validate_key(&request.idempotency_key)?;
    if request.snoozed_thread_ids.len() > MAX_TEMPORARY_SNOOZES {
        return Err(ApiError::Unprocessable(
            "Too many temporary snoozes".to_string(),
        ));
    }
    // Event-derived offer (#4350, completed by #3230): no session is
    // resolved, created or written; the previous offer is derived from
    // `events` inside the locked transaction.
    let total_started = Instant::now();
    let mut phases = timing::Phases::default();
    let mut pending = timed!(
        phases,
        Phase::WriteCheckout,
        crate::dice_api::Pending::new(db::checkout(&state).await?)
    );
    let tx = timed!(
        phases,
        Phase::Begin,
        pending
            .connection()
            .build_transaction()
            .isolation_level(IsolationLevel::ReadCommitted)
            .start()
            .await
            .map_err(db::query_error)?
    );
    // The write transaction's first statement is the per-reader advisory lock.
    timed!(
        phases,
        Phase::Lock,
        tx.query_one(
            "SELECT pg_advisory_xact_lock($1::bigint)",
            &[&(user.id() as i64)],
        )
        .await
        .map_err(db::query_error)?
    );

    let snoozing = request.expected_pending_thread_id.is_some();
    let version_before = write_through::version_before(&tx, user.id(), snoozing).await?;
    // One snapshot, read after taking the Roll lock and on the same connection,
    // so no other Roll can change this offer between the read and the write
    // below (#7814). Queue and list edits take a different lock, so an edit
    // committed after this read shows up in the next Roll.
    let validated = timed!(
        phases,
        Phase::Inputs,
        option_inputs::compact::load_contained_in_transaction(&tx, user).await?
    );
    // The canonical position shown for a pending Roll comes from the same
    // evaluated ordering the Queue list and Thread Detail use.
    let eligible_ids = timed!(
        phases,
        Phase::Candidates,
        crate::threads::eligible_candidate_ids(&validated)?
    );
    let candidates = timed!(
        phases,
        Phase::Frontiers,
        validated.eligible_frontiers().map_err(|e| {
            tracing::debug!(
                error_kind = crate::error_kind(&e),
                "preserved underlying error before mapping"
            );
            ApiError::Internal("Invalid reading constraints".to_string())
        })?
    );
    if candidates.is_empty() && validated.graph_problem().is_some() {
        let summary = graph_problem_summary(&tx, user).await?;
        tx.rollback().await.map_err(db::query_error)?;
        return Err(ApiError::Conflict(format!(
            "No healthy series remain while a reading constraint cycle exists. {summary} Open Reading Graph to repair."
        )));
    }

    if let Some(stored) = timed!(
        phases,
        Phase::ExistingOffer,
        existing_offer(tx.client(), user, &request.idempotency_key).await?
    ) {
        tx.rollback().await.map_err(db::query_error)?;
        let display = timed!(
            phases,
            Phase::Metadata,
            offer_display(
                &*pending.connection(),
                user,
                stored.thread_id,
                eligible_ids.clone(),
                stored.issue_id,
            )
            .await?
        );
        phases.log(total_started.elapsed());
        return Ok(Json(response(
            display,
            stored.issue_id,
            stored.issue_number,
            stored.die,
            stored.result,
            stored.snoozed_thread_id,
            &stored.sequence,
        )));
    }

    // Re-read the pending offer under the lock, so two different-key presses
    // cannot both roll and overwrite the first offer without snoozing it.
    // The previous offer is event-derived for every reader (#3230: the
    // legacy session bridge is retired); the per-reader advisory lock held
    // since the transaction's first statement serializes this read.
    let previous_offer = timed!(
        phases,
        Phase::PendingRead,
        crate::reading_session_write::event_pending_offer(&tx, user)
            .await?
            .map(|(thread, _)| thread)
    );
    require_expected_pending(request.expected_pending_thread_id, previous_offer)?;

    // Temporary snoozes are cookie-owned. Legacy session skip/snooze arrays and
    // the durable Fibonacci backoff must not remove candidates from the new
    // offer, or clearing the midnight cookie could not restore them.
    let mut excluded: HashSet<i32> = HashSet::new();
    let candidate_ids: Vec<i32> = candidates
        .iter()
        .map(|candidate| candidate.thread_id)
        .collect();

    let mut die = timed!(phases, Phase::Die, dice_state::current_die(&tx, user).await?);
    let mut snoozed_thread_id = None;
    // The snooze event is linked to the offer event written below, in this
    // same transaction, so Activity never re-matches their JSON keys.
    let mut snooze_event_id = None;
    // The browser owns the pending selection (#6541) and Cancel is a local
    // clear (#4340), so the stored pointer can outlive a cancelled offer. Only
    // a Roll Again that names the offer it is passing snoozes it and steps the
    // die; a fresh Roll simply replaces a stale pointer.
    if let Some(previous) = request.expected_pending_thread_id.and(previous_offer) {
        let snooze_key = format!("{}-snooze", request.idempotency_key);
        let mutation = timed!(
            phases,
            Phase::Snooze,
            dice_mutation::persist_in_transaction(
                &tx,
                user,
                &snooze_key,
                &DiceCommand::Reroll {
                    thread_id: previous,
                },
            )
            .await?
        );
        snooze_event_id = Some(mutation.event_id);
        crate::thread_snoozes::record_snooze(
            &tx,
            user.id(),
            previous,
            request.timezone.as_deref(),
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
    // The eligible read and this offer compose the same ordered plan, Deep Cut
    // included: both rank the bounded pool with the same owner-scoped history
    // statement (#6790). The draw is pure: an automatic Roll Again repeats on
    // the frozen plan and never re-enters the snooze/die-step path above.
    // Deep Cut and Finish Him! rank only for a reader who turned special
    // faces on (#7528). Otherwise both stay `None`: comic faces only.
    let (deep_cut, finish_him) =
        special_faces::targets_in(tx.client(), user.id(), &pool, die, &mut phases).await?;
    let targets = (deep_cut.clone(), finish_him.clone());
    let (selected, sequence) = timed!(
        phases,
        Phase::Draw,
        draw_offer(&pool, die, deep_cut, finish_him, &mut SystemFaceRng)
            .ok_or_else(|| ApiError::Internal("Roll offer unavailable".to_string()))?
    );
    // `result` keeps its existing meaning: the one-based direct comic face.
    let result = sequence.direct_face as i32;

    let issue_number = issue_number(&tx, selected.issue_id).await?;
    let roll_event_id = timed!(
        phases,
        Phase::Persist,
        persist_offer(
            &tx,
            user,
            OfferWrite {
                thread_id: selected.thread_id,
                issue_id: selected.issue_id,
                issue_number: issue_number.clone(),
                die,
                result,
                idempotency_key: &request.idempotency_key,
                snoozed_thread_id,
                sequence: &sequence,
            },
        )
        .await?
    );
    if let Some(snooze_id) = snooze_event_id {
        // persist_offer returned the offer row it just inserted; link the
        // snooze directly to that id instead of resolving the offer key again.
        tx.execute(
            "UPDATE events SET linked_roll_event_id = $1 WHERE id = $2 AND user_id = $3",
            &[&roll_event_id, &snooze_id, &user.id()],
        )
        .await
        .map_err(db::query_error)?;
    }
    let snoozed_pool = write_through::committed_version(&tx, user.id(), version_before.filter(|_| snoozed_thread_id.is_some()))
        .await?
        .map(|version| eligible_from_snapshot(&validated, &candidates, pool.clone(), die, targets, version));
    timed!(
        phases,
        Phase::Commit,
        tx.commit().await.map_err(db::query_error)?
    );
    let display = timed!(
        phases,
        Phase::Metadata,
        offer_display(
            &*pending.connection(),
            user,
            selected.thread_id,
            eligible_ids,
            Some(selected.issue_id),
        )
        .await?
    );
    pending.release();
    phases.log(total_started.elapsed());
    let mut body = response(display, Some(selected.issue_id), issue_number, die, result, snoozed_thread_id, &sequence);
    if let Some(thread) = snoozed_thread_id {
        let snoozed = write_through::after_snooze(&request.snoozed_thread_ids, thread);
        body.write_through = write_through::project(&state, &claims, snoozed, snoozed_pool).await;
    }
    Ok(Json(body))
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
    // not-pagination: legacy Roll offer display field kept for wire
    // compatibility; it is not a list page position.
    pub offset: i32,
    #[schema(required)]
    pub issue_id: Option<i32>,
    #[schema(required)]
    pub issue_number: Option<String>,
    #[schema(required)]
    pub next_issue_id: Option<i32>,
    #[schema(required)]
    pub next_issue_number: Option<String>,
    #[schema(required)]
    pub total_issues: Option<i32>,
    #[schema(required)]
    pub reading_progress: Option<String>,
    #[schema(required)]
    pub explanation: Option<String>,
    #[schema(required)]
    pub last_rolled_result: Option<i32>,
    #[schema(required)]
    pub unsnoozed_thread_id: Option<i32>,
    /// True when the pending roll and die were restored; false when only the
    /// snooze was removed (older snooze, later die choice, or an already-removed
    /// snooze replayed after a lost response).
    pub restored: bool,
    #[serde(flatten)]
    pub write_through: write_through::RollWriteThrough,
}

/// Remove a temporary snooze. When it is the latest snooze and no later die
/// action exists, also restore it as the pending roll and revert the die.
#[utoipa::path(
    post,
    path = "/api/v2/roll/unsnooze",
    tag = "roll",
    operation_id = "unsnooze",
    request_body = UnsnoozeRequest,
    params(crate::roll_resources::EligibleIssueIdsQuery),
    responses(
        (status = 200, description = "Restored the previously snoozed roll", body = UnsnoozeResponse),
        (status = 400, description = "Body is not valid JSON (plain text)"),
        (status = 415, description = "Body is not application/json (plain text)"),
        (status = 401, description = "Not authenticated", body = crate::ErrorBody<'static>),
        (status = 404, description = "Thread not found", body = crate::ErrorBody<'static>),
        (status = 409, description = "Reading session changed", body = crate::ErrorBody<'static>),
        (status = 422, description = "The JSON body does not match the request schema (plain text)"),
        (status = 500, description = "Unsnooze projection unavailable", body = crate::ErrorBody<'static>),
        (status = 503, description = "Database temporarily unavailable", body = crate::ErrorBody<'static>)
    ),
    security(("HTTPBearer" = []))
)]
pub async fn unsnooze(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    claims: VerifiedAccessClaims,
    Query(query): Query<crate::roll_resources::EligibleIssueIdsQuery>,
    Json(request): Json<UnsnoozeRequest>,
) -> Result<Json<UnsnoozeResponse>, ApiError> {
    let snoozed = write_through::after_unsnooze(query.snoozed.as_deref(), request.thread_id)?;
    // Event-derived restore (#4350, completed by #3230): the newest-event
    // check, the die and the restored pending selection all come from
    // `events`/`dice_state`; no session is resolved, created or written.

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

    let version_before = write_through::version_before(&tx, user.id(), true).await?;
    // One snapshot, on the connection that already holds the lock (#7814).
    let validated = option_inputs::compact::load_contained_in_transaction(&tx, user).await?;
    let eligible_ids = crate::threads::eligible_candidate_ids(&validated)?;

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
                // #3230: the restored pending selection is carried by the
                // unsnooze event alone; the retired session bridge is not
                // written. The unsnooze event below is what every
                // event-derived pending reader consumes.
                let unsnooze_key = format!("{}-unsnooze", Uuid::new_v4());
                let context = json!({
                    "dice_command_key": unsnooze_key,
                    "dice_command": { "kind": "unsnooze", "thread_id": request.thread_id },
                });
                tx.execute(
                    "INSERT INTO events
                       (user_id, type, timestamp, die, die_after, thread_id, context, dice_command_key)
                     VALUES ($1, 'unsnooze', clock_timestamp(), $2, $3, $4, $5::text::json, $6)",
                    &[
                        &user.id(),
                        &die_before,
                        &die_before,
                        &request.thread_id,
                        &context.to_string(),
                        &unsnooze_key,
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
    let pool = match write_through::committed_version(&tx, user.id(), version_before).await? {
        Some(version) => Some(write_through::pool_in(&tx, user.id(), &validated, &snoozed, die_size, version).await?),
        None => None,
    };
    tx.commit().await.map_err(db::query_error)?;

    // Fetch metadata for the restored thread.
    let metadata =
        offer_metadata(&*pending.connection(), user, snoozed_thread, eligible_ids).await?;
    pending.release();
    let write_through = write_through::project(&state, &claims, snoozed, pool).await;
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
        write_through,
    }))
}

/// The documented operations in this module, registered from their handlers
/// for both the application router and the canonical OpenAPI document (#6758).
pub(crate) fn contract_routes() -> utoipa_axum::router::OpenApiRouter<Arc<AppState>> {
    utoipa_axum::router::OpenApiRouter::new()
        .routes(utoipa_axum::routes!(offer))
        .routes(utoipa_axum::routes!(unsnooze))
}

mod special_faces;

#[cfg(test)]
mod face_tests;
#[cfg(test)]
mod read_once_tests;
#[cfg(test)]
mod session_tests;
#[cfg(test)]
mod unsnooze_tests;

#[cfg(test)]
mod tests;
