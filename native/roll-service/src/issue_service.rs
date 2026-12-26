//! Authenticated issue read/rate completion. Reading List selects offers, not
//! permissions: this writer applies the exact issue action a reader asked for,
//! and only a Roll-offer rating carries the Roll completion effects.
//! Uses the canonical issues/events schema and the shared PostgreSQL pool.
mod card_sql;

use crate::{
    auth::AuthenticatedUser,
    db,
    dice_mutation::{self, DiceCommand},
    dice_state, option_inputs, queue,
    request_phase::{evaluated, timed, Phase},
    roll_exclusions, ApiError,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use tokio_postgres::{types::ToSql, Transaction};

/// Upper bound for one visible issue-card group. Keeps the set request bounded
/// instead of degenerating into a per-card or whole-library lookup.
pub(crate) const MAX_CARD_ISSUES: usize = 200;

/// Source of one issue action: a manual read from a Thread row (#3581).
const DIRECT_SOURCE: &str = "direct";

/// Source of one issue action: finishing the issue Roll offered.
const ROLL_OFFER_SOURCE: &str = "roll_offer";

/// Rating applied to a new read that arrives without one. Mirrors the legacy
/// Roll default and the direct-read default this writer already used.
const DEFAULT_NEW_READ_RATING: f64 = 3.5;

/// Keep issue number display as `authored` with an optional alternate alias
/// when they differ, e.g. `23 (#2)`.
pub(crate) fn display_issue_number(authored: &str, alias: Option<&str>) -> String {
    let alias = alias.map(str::trim).filter(|value| !value.is_empty());
    let Some(alias) = alias else {
        return authored.to_string();
    };
    if alias.eq_ignore_ascii_case(authored.trim()) {
        authored.to_string()
    } else {
        format!("{authored} ({alias})")
    }
}

fn deserialize_optional_alias<'de, D>(deserializer: D) -> Result<Option<Option<String>>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(Some(Option::<String>::deserialize(deserializer)?))
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct IssueReadRateRequest {
    /// Explicit new status. Omit to leave read state unchanged.
    pub status: Option<String>,
    /// Effective issue rating in 0.5-point steps. Omit to keep the stored rating.
    pub rating: Option<f64>,
    /// Alternate overall/story number for the same physical comic (#4652).
    /// Set to a string to assign, empty string or null to clear. Omit to leave unchanged.
    #[serde(default, deserialize_with = "deserialize_optional_alias")]
    pub issue_number_alias: Option<Option<String>>,
    /// Client-generated retry key. Same key/payload replays the same receipt.
    pub idempotency_key: String,
    /// Source of the issue action. Omitted or "direct" is a manual read from a
    /// Thread row: it never steps the die and never repositions the queue.
    /// "roll_offer" is a Roll completion: it applies the Roll rating semantics
    /// (die stepping, queue placement, and a link back to the originating offer
    /// event) in the same transaction as the read.
    #[serde(default)]
    pub source: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, utoipa::ToSchema)]
pub struct IssueCard {
    /// Owned issue identifier.
    pub issue_id: i32,
    /// Owning thread identifier.
    pub thread_id: i32,
    /// Display series/run title.
    pub thread_title: String,
    /// Authored issue number within the run (reader's label).
    pub issue_number: String,
    /// Alternate overall/story-arc number when the physical comic has dual numbering.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issue_number_alias: Option<String>,
    /// Display number combining authored and alias when present.
    #[serde(default)]
    pub display_issue_number: String,
    /// Stored read state (``read`` or ``unread``).
    pub status: String,
    /// UTC read timestamp, when read.
    pub read_at: Option<String>,
    /// Effective per-issue saved rating.
    pub rating: Option<f64>,
    /// Whether a confirmed ComicVine issue mapping exists.
    pub has_confirmed_identity: bool,
    /// Stored mapping state (``confirmed``, ``candidate``, ...).
    pub mapping_state: String,
    /// Confirmed provider issue identifier, never a provisional candidate.
    pub comicvine_issue_id: Option<String>,
    /// Provider's own issue number from confirmed identity metadata, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider_issue_number: Option<String>,
    /// Exact provider-supplied CDN URL. Null when unmapped; never image bytes.
    pub cover_image_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct IssueCardsRequest {
    /// Visible issue identifiers requested for one bounded batch.
    pub issue_ids: Vec<i32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, utoipa::ToSchema)]
pub struct IssueCardsResponse {
    /// Owned cards in first-request order; foreign or missing IDs are omitted.
    pub items: Vec<IssueCard>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, utoipa::ToSchema)]
pub struct ThreadProgress {
    pub thread_id: i32,
    pub status: String,
    pub issues_remaining: i32,
    pub next_unread_issue_id: Option<i32>,
    pub reading_progress: Option<String>,
    pub last_rating: Option<f64>,
}

/// The reader's Roll last-read record, carried by a rating/read response (#7512).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, utoipa::ToSchema)]
pub struct RollLastRead {
    pub issue_id: i32,
    pub issue_number: String,
    pub thread_id: i32,
    pub thread_title: String,
    pub read_at: Option<String>,
    pub cover_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, utoipa::ToSchema)]
pub struct IssueReadRateResponse {
    pub issue: IssueCard,
    pub thread: ThreadProgress,
    pub read_event_created: bool,
    pub rating_event_created: bool,
    pub replayed: bool,
    pub final_rating: Option<f64>,
    /// Die after this rating, when source is "roll_offer". Null for "direct" source.
    pub die_after: Option<i32>,
    /// Current logical die and last roll after this write, as the GET returns it (#7512).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub die_state: Option<crate::roll_resources::RollDieStateResponse>,
    /// Reader's Roll pool version after this write, when the write committed alone (#7512).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pool_version: Option<i64>,
    /// The issue this write read, in Roll last-read shape. Present only when this
    /// save created a read event, so a rating correction cannot replace a newer record (#7512).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_read: Option<RollLastRead>,
}

/// Fill the last-read projection only when this save read the issue.
pub(crate) fn attach_last_read(response: &mut IssueReadRateResponse) {
    if !response.read_event_created {
        response.last_read = None;
        return;
    }
    response.last_read = response.issue.read_at.as_ref().map(|read_at| RollLastRead {
        issue_id: response.issue.issue_id,
        issue_number: response.issue.issue_number.clone(),
        thread_id: response.issue.thread_id,
        thread_title: response.issue.thread_title.clone(),
        read_at: Some(read_at.clone()),
        cover_url: response.issue.cover_image_url.clone(),
    });
}

fn invalid(message: &'static str) -> ApiError {
    ApiError::Unprocessable(message.into())
}

/// Resolve the requested action source to its canonical value.
///
/// An omitted source is a direct action, which is what every pre-source client
/// sent. `validate` already rejected any other value, so this only normalizes.
fn rating_source(request: &IssueReadRateRequest) -> Result<&'static str, ApiError> {
    match request.source.as_deref() {
        None | Some(DIRECT_SOURCE) => Ok(DIRECT_SOURCE),
        Some(ROLL_OFFER_SOURCE) => Ok(ROLL_OFFER_SOURCE),
        Some(_) => Err(invalid("Invalid issue action source")),
    }
}

pub(crate) fn validate(request: &IssueReadRateRequest) -> Result<(), ApiError> {
    if !(8..=128).contains(&request.idempotency_key.len())
        || !request
            .idempotency_key
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
    {
        return Err(invalid("Invalid issue idempotency key"));
    }
    if !matches!(
        request.status.as_deref(),
        None | Some("read") | Some("unread")
    ) {
        return Err(invalid("Invalid issue status"));
    }
    if let Some(rating) = request.rating {
        if !rating.is_finite() || !(0.5..=5.0).contains(&rating) || (rating * 2.0).fract() != 0.0 {
            return Err(invalid("Rating must be 0.5 to 5.0 in half steps"));
        }
    }
    if !matches!(
        request.source.as_deref(),
        None | Some(DIRECT_SOURCE) | Some(ROLL_OFFER_SOURCE)
    ) {
        return Err(invalid("Invalid issue action source"));
    }
    if request.source.as_deref() == Some(ROLL_OFFER_SOURCE) && request.rating.is_none() {
        return Err(invalid("A Roll offer rating requires a rating"));
    }
    if let Some(Some(alias)) = &request.issue_number_alias {
        let trimmed = alias.trim();
        if trimmed.chars().count() > 50 {
            return Err(invalid("Issue number alias must be 50 characters or fewer"));
        }
    }
    if request.status.is_none() && request.rating.is_none() && request.issue_number_alias.is_none()
    {
        return Err(invalid("Provide status, rating, or issue_number_alias"));
    }
    Ok(())
}

pub(crate) fn validate_cards(request: &IssueCardsRequest) -> Result<(), ApiError> {
    if request.issue_ids.is_empty() || request.issue_ids.len() > MAX_CARD_ISSUES {
        return Err(invalid("Provide 1 to 200 issue ids"));
    }
    if request.issue_ids.iter().any(|issue_id| *issue_id <= 0) {
        return Err(invalid("Issue ids must be positive"));
    }
    Ok(())
}

fn card_from_row(row: &tokio_postgres::Row) -> IssueCard {
    // Only a confirmed mapping may expose provider identity or a cover URL.
    // The exact provider-supplied URL is passed through without rewriting.
    let mapping_state: String = row.get(8);
    let confirmed = mapping_state == "confirmed";
    let issue_number: String = row.get(3);
    let issue_number_alias: Option<String> = row
        .get::<_, Option<String>>(4)
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty());
    let provider_issue_number: Option<String> = if confirmed {
        row.get::<_, Option<String>>(10)
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
    } else {
        None
    };
    IssueCard {
        issue_id: row.get(0),
        thread_id: row.get(1),
        thread_title: row.get(2),
        display_issue_number: display_issue_number(&issue_number, issue_number_alias.as_deref()),
        issue_number,
        issue_number_alias,
        status: row.get(5),
        read_at: row.get(6),
        rating: row.get(7),
        has_confirmed_identity: confirmed,
        mapping_state,
        comicvine_issue_id: if confirmed { row.get(9) } else { None },
        provider_issue_number,
        cover_image_url: if confirmed { row.get(11) } else { None },
    }
}

async fn card(
    tx: &Transaction<'_>,
    user: AuthenticatedUser,
    issue_id: i32,
) -> Result<IssueCard, ApiError> {
    // This is the mutated single owned card; the batch path below uses the
    // same fields and mapping precedence for every visible issue group.
    let row = tx
        .query_one(&card_sql::single(), &[&issue_id, &user.id()])
        .await
        .map_err(db::query_error)?;
    Ok(card_from_row(&row))
}

/// Bounded owner-scoped batch card projection for one visible issue group.
/// One set-based query resolves read state, rating, mapping state and the exact
/// stored provider CDN URL. No per-card round trip or provider metadata call.
pub(crate) async fn cards(
    connection: &tokio_postgres::Client,
    user: AuthenticatedUser,
    issue_ids: &[i32],
) -> Result<IssueCardsResponse, ApiError> {
    let mut requested: Vec<i32> = Vec::new();
    for issue_id in issue_ids {
        if !requested.contains(issue_id) {
            requested.push(*issue_id);
        }
    }
    let rows = connection
        .query(&card_sql::batch(), &[&user.id(), &requested])
        .await
        .map_err(db::query_error)?;
    let mut by_id: HashMap<i32, IssueCard> = HashMap::with_capacity(rows.len());
    for row in &rows {
        let card = card_from_row(row);
        by_id.insert(card.issue_id, card);
    }
    Ok(IssueCardsResponse {
        items: requested
            .into_iter()
            .filter_map(|issue_id| by_id.remove(&issue_id))
            .collect(),
    })
}

pub(crate) use crate::blocked_state::{refresh_blocked_from, refresh_blocked_threads};

async fn progress(tx: &Transaction<'_>, thread_id: i32) -> Result<ThreadProgress, ApiError> {
    let row = tx
        .query_one(
            "SELECT id,status,issues_remaining,next_unread_issue_id,reading_progress,last_rating
         FROM threads WHERE id=$1",
            &[&thread_id],
        )
        .await
        .map_err(db::query_error)?;
    Ok(ThreadProgress {
        thread_id: row.get(0),
        status: row.get(1),
        issues_remaining: row.get(2),
        next_unread_issue_id: row.get(3),
        reading_progress: row.get(4),
        last_rating: row.get(5),
    })
}

/// One Roll-offer rating intent, resolved before the shared transaction began.
struct RollOfferEffects<'a> {
    thread_id: i32,
    issue_id: i32,
    rating: f64,
    remaining: i32,
    idempotency_key: &'a str,
}

/// Apply the Roll completion effects for one offer rating inside the caller's
/// transaction.
///
/// This is the same writer composition the Roll offer command uses: the die
/// steps through the durable dice writer, so the ladder, the queue placement
/// and the rating event all commit or all roll back together. Eligibility is
/// only consulted to decide where a below-threshold rating seats the series; it
/// never gates the rating itself (#4453).
///
/// Returns the die after the step, the id of the roll event that offered this
/// exact issue when one is recorded, and the dice step's event id.
async fn apply_roll_offer_effects(
    tx: &Transaction<'_>,
    user: AuthenticatedUser,
    effects: &RollOfferEffects<'_>,
    placement_is_manual: bool,
    placement: &mut Option<option_inputs::OptionInputs>,
) -> Result<(i32, Option<i32>, i32), ApiError> {
    // Step the die first: this is the durable dice command, and its returned
    // `die_after` is the die the queue placement below must bound against.
    let dice_key = format!(
        "roll-rating-{}-{}",
        effects.thread_id, effects.idempotency_key
    );
    let dice = dice_mutation::persist_in_transaction(
        tx,
        user,
        &dice_key,
        &DiceCommand::RollRating {
            thread_id: effects.thread_id,
            issue_id: effects.issue_id,
            rating: effects.rating,
        },
    )
    .await?;
    let stepped = dice.die_after;

    // Link the rating back to the roll that offered this exact issue, so the
    // completion can be traced to its offer instead of to any roll of the
    // same series.
    let offered_by =
        crate::roll_offer::latest_roll_for_issue(tx, user.id(), effects.issue_id).await?;

    // Every queue writer for this reader takes the queue advisory lock before
    // it reads or rewrites positions, so a concurrent move or shuffle cannot
    // interleave with this placement.
    queue::lock_queue(tx, user.id()).await?;
    if effects.remaining == 0 {
        // A finished series leaves the pool behind the rest of the queue.
        queue::move_to_back(tx, user.id(), effects.thread_id).await?;
    } else if effects.rating >= crate::preferences::liked_threshold(tx, user.id()).await? {
        // A rating at or above the reader's liked threshold (#7504) moves the
        // series to the front. The die step above used the same threshold.
        queue::move_to_rank(tx, user.id(), effects.thread_id, 1).await?;
    } else if !placement_is_manual {
        // A below-threshold rating seats the series just beyond the die-sized
        // roll pool, so the next roll does not immediately repeat it. A reader
        // who placed this series by hand keeps that placement (#3638).
        let excluded = effective_roll_exclusions(tx, user).await?;
        let snapshot = option_inputs::load_inputs_in_transaction(tx, user);
        let inputs = timed(Phase::Snapshot, snapshot).await?;
        let eligible = evaluated(|| {
            eligible_thread_ids(&option_inputs::validated_contained(inputs.clone())?)
        })?;
        *placement = Some(inputs);
        if let Some(rank) = queue::safe_position_rank(
            tx,
            user.id(),
            effects.thread_id,
            stepped,
            &excluded,
            &eligible,
        )
        .await?
        {
            queue::move_to_rank(tx, user.id(), effects.thread_id, rank).await?;
        }
    }

    Ok((stepped, offered_by, dice.event_id))
}

/// The thread exclusions the next roll applies server-side (issue #3696): the
/// reader's durable "Remove from Queue" exclusions. Temporary snoozes are
/// browser-owned, and the legacy session snooze/skip arrays and Fibonacci
/// backoff carry no authority over the Roll pool, so they never shift a
/// below-threshold placement either.
async fn effective_roll_exclusions(
    tx: &Transaction<'_>,
    user: AuthenticatedUser,
) -> Result<Vec<i32>, ApiError> {
    roll_exclusions::excluded_status_ids(tx, user.id()).await
}

/// The Reading List eligible thread ids for one reader, resolved inside the caller's
/// transaction so placement uses the same authority the next Roll offer draws
/// from. Sorted so the SQL parameter array is deterministic.
fn eligible_thread_ids(
    validated: &crate::reading_constraints::ValidatedReadingInputs,
) -> Result<Vec<i32>, ApiError> {
    let mut ids: Vec<i32> = queue::evaluated_eligible_ids(validated)?
        .into_iter()
        .collect();
    ids.sort_unstable();
    Ok(ids)
}

/// One owned thread's queue position and derived blocked flag before an action.
#[derive(Clone, Copy)]
struct ThreadPreState {
    queue_position: i32,
    is_blocked: bool,
}

/// Capture every owned thread's queue position and derived blocked flag.
///
/// Undo restores the queue and blocking changes a rating caused, so the delta
/// snapshot records only the pre-action values that actually differ afterwards.
async fn thread_pre_states(
    tx: &Transaction<'_>,
    user: AuthenticatedUser,
) -> Result<HashMap<i32, ThreadPreState>, ApiError> {
    let rows = tx
        .query(
            "SELECT id, queue_position, is_blocked FROM threads WHERE user_id=$1",
            &[&user.id()],
        )
        .await
        .map_err(db::query_error)?;
    Ok(rows
        .into_iter()
        .map(|row| {
            (
                row.get(0),
                ThreadPreState {
                    queue_position: row.get(1),
                    is_blocked: row.get(2),
                },
            )
        })
        .collect())
}

/// One rating's bounded pre-action undo payload. Keyed by the rating event and
/// its owner (#3230); no reading-session identity is captured or consulted.
struct RatingSnapshot<'a> {
    event_id: i32,
    thread_id: i32,
    thread_state: Value,
    issue_state: Value,
    pre_positions: &'a HashMap<i32, ThreadPreState>,
    pre_die: i32,
}

/// Persist one bounded pre-action undo delta for an issue rating.
///
/// This is the native counterpart of the retired Python rate writer's
/// `snapshot_thread_states` call. The payload is the version-two compact delta
/// the undo service consumes: the rated thread's changed fields, the rated
/// issue's preimage, and only the queue/blocked rows that actually changed.
async fn insert_rating_snapshot(
    tx: &Transaction<'_>,
    user: AuthenticatedUser,
    snapshot: RatingSnapshot<'_>,
) -> Result<(), ApiError> {
    let after = thread_pre_states(tx, user).await?;
    let mut queue_changes = serde_json::Map::new();
    let mut blocked_changes = serde_json::Map::new();
    for (id, before) in snapshot.pre_positions {
        let Some(now) = after.get(id) else { continue };
        if before.queue_position != now.queue_position {
            queue_changes.insert(id.to_string(), json!(before.queue_position));
        }
        if before.is_blocked != now.is_blocked {
            blocked_changes.insert(id.to_string(), json!(before.is_blocked));
        }
    }

    let mut states = serde_json::Map::new();
    states.insert("_version".into(), json!(2));
    let mut rated = snapshot.thread_state;
    if let Some(object) = rated.as_object_mut() {
        object.insert("issue_changes".into(), json!([snapshot.issue_state]));
    }
    states.insert(snapshot.thread_id.to_string(), rated);
    if !queue_changes.is_empty() {
        states.insert("_queue_changes".into(), Value::Object(queue_changes));
    }
    if !blocked_changes.is_empty() {
        states.insert("_blocked_changes".into(), Value::Object(blocked_changes));
    }
    // The only session-shaped field undo consumes from a rating delta is the
    // restored die step: event-derived by the caller, never a session row.
    let session_state = json!({"current_die": snapshot.pre_die});
    // #3230: undo evidence is keyed by the rating event and its owner, never
    // by a session. It expires 90 days after creation
    // (U1797230178__event_keyed_undo_evidence); readers evaluate expiration.
    let snapshot_id: i32 = tx
        .query_one(
            "INSERT INTO snapshots
         (user_id,event_id,created_at,expires_at,description,snapshot_kind,schema_version)
         VALUES ($1,$2,NOW(),NOW() + interval '90 days','After rating','delta',2) RETURNING id",
            &[&user.id(), &snapshot.event_id],
        )
        .await
        .map_err(db::query_error)?
        .get(0);
    tx.execute(
        "SELECT public.snapshot_state_copy($1, $2::text::json, $3::text::json)",
        &[
            &snapshot_id,
            &Value::Object(states).to_string(),
            &session_state.to_string(),
        ],
    )
    .await
    .map_err(db::query_error)?;
    crate::undo_apply::purge_expired_snapshots(tx, user.id()).await
}

/// Apply the exact issue action inside an existing owner-serialized transaction.
///
/// A `direct` action only advances the issue and its thread progress. A
/// `roll_offer` action additionally applies the Roll completion effects the
/// legacy `/v1/rate/` route carried: the die steps through the durable dice
/// writer, the series is repositioned in the queue, and the rating event links
/// back to the originating offer event. Eligibility never re-tests the action
/// itself (#4453); it only decides where a low rating seats the series.
pub(crate) async fn persist(
    tx: &Transaction<'_>,
    user: AuthenticatedUser,
    issue_id: i32,
    request: &IssueReadRateRequest,
) -> Result<IssueReadRateResponse, ApiError> {
    validate(request)?;
    let source = rating_source(request)?;
    // Queue lock first, then row locks — one global order with every queue writer
    // (thread_lifecycle / Python oracle). Prevents deadlock with issue read-state
    // writers that race on the same thread/queue.
    timed(Phase::Lock, queue::lock_queue(tx, user.id())).await?;
    // This must be the first DB statement, consistent with the Rust dice writer.
    let lock_params: [&(dyn ToSql + Sync); 1] = [&i64::from(user.id())];
    let reader_lock = tx.query_one("SELECT pg_advisory_xact_lock($1::bigint)", &lock_params);
    timed(Phase::Lock, reader_lock)
        .await
        .map_err(db::query_error)?;

    let requested_alias = match &request.issue_number_alias {
        Some(Some(value)) => {
            let trimmed = value.trim();
            if trimmed.is_empty() {
                Some(None)
            } else {
                Some(Some(trimmed.to_string()))
            }
        }
        Some(None) => Some(None),
        None => None,
    };
    let payload = json!({
        "issue_id": issue_id,
        "status": request.status,
        "rating": request.rating,
        "issue_number_alias": requested_alias,
        "source": source,
    });
    // Lock the owner thread before the issue; owner transfers and concurrent
    // progress writers must not escape the ownership check. The manual-placement
    // flag rides along on the already-locked row: a below-threshold Roll rating
    // must not demote a placement the reader chose by hand (#3638).
    let owner = timed(
        Phase::Lock,
        tx.query_opt(
            "SELECT t.id, t.queue_position_is_manual,
                    t.issues_remaining, t.last_rating, t.last_activity_at::text,
                    t.total_issues, t.next_unread_issue_id, t.reading_progress,
                    t.status
             FROM threads t
             JOIN issues i ON i.thread_id=t.id
             WHERE i.id=$1 AND t.user_id=$2 FOR UPDATE OF t,i",
            &[&issue_id, &user.id()],
        ),
    )
    .await
    .map_err(db::query_error)?
    .ok_or_else(|| ApiError::NotFound("Issue not found".into()))?;
    let thread_id: i32 = owner.get(0);
    let placement_is_manual: bool = owner.get(1);
    let thread_pre_state = json!({
        "issues_remaining": owner.get::<_, i32>(2),
        "last_rating": owner.get::<_, Option<f64>>(3),
        "last_activity_at": owner.get::<_, Option<String>>(4),
        "total_issues": owner.get::<_, Option<i32>>(5),
        "next_unread_issue_id": owner.get::<_, Option<i32>>(6),
        "reading_progress": owner.get::<_, Option<String>>(7),
        "queue_position_is_manual": placement_is_manual,
        "status": owner.get::<_, String>(8),
        "uses_issue_tracking": owner.get::<_, Option<i32>>(5).is_some(),
    });

    // Replays, including a lost response to a no-op, return their original receipt.
    // Same user/key with a different issue or payload is a conflict.
    let existing = tx
        .query_opt(
            "SELECT context::text FROM events
         WHERE user_id=$1 AND issue_command_key=$2
         ORDER BY id DESC LIMIT 1",
            &[&user.id(), &request.idempotency_key],
        )
        .await
        .map_err(db::query_error)?;
    if let Some(row) = existing {
        let saved: String = row.get(0);
        let context: Value = serde_json::from_str(&saved).map_err(|e| {
            tracing::debug!(
                error_kind = crate::error_kind(&e),
                "preserved underlying error before mapping"
            );
            ApiError::Internal("Invalid stored issue receipt".into())
        })?;
        if context.get("issue_command_payload") != Some(&payload) {
            return Err(ApiError::Conflict(
                "Idempotency key reused for different action".into(),
            ));
        }
        let receipt = context
            .get("issue_command_receipt")
            .cloned()
            .ok_or_else(|| ApiError::Internal("Missing stored issue receipt".into()))?;
        let mut result: IssueReadRateResponse = serde_json::from_value(receipt).map_err(|e| {
            tracing::debug!(
                error_kind = crate::error_kind(&e),
                "preserved underlying error before mapping"
            );
            ApiError::Internal("Invalid stored issue receipt".into())
        })?;
        result.replayed = true;
        return Ok(result);
    }

    let issue = tx
        .query_one(
            "SELECT status, issue_number, position, read_at::text, catalog_issue_id,
                    NULLIF(BTRIM(issue_number_alias), '')
             FROM issues
             WHERE id=$1 AND thread_id=$2 FOR UPDATE",
            &[&issue_id, &thread_id],
        )
        .await
        .map_err(db::query_error)?;
    let old_status: String = issue.get(0);
    let issue_number: String = issue.get(1);
    let old_alias: Option<String> = issue.get(5);
    let issue_state = json!({
        "id": issue_id,
        "number": issue_number,
        "issue_number_alias": old_alias,
        "status": old_status,
        "read_at": issue.get::<_, Option<String>>(3),
        "position": issue.get::<_, i32>(2),
        "catalog_issue_id": issue.get::<_, Option<i64>>(4),
    });

    // Capture the pre-action undo payload before any read/progress/queue write.
    // Correction evidence is unconditional and event-keyed (#3230): a direct
    // rating with no active session still writes its undo delta, keyed by
    // user + rating event. No session row is created or consulted here.
    let pre_positions = thread_pre_states(tx, user).await?;
    // The undo event records the die the reader saw: the event-derived die
    // (#4352). The legacy session manual die is never consulted; a stale one
    // made undoing a d10 rating restore d12 (#6026).
    let pre_die = dice_state::current_die(tx, user).await?;
    let old_rating_row = tx
        .query_opt(
            "SELECT rating FROM events
         WHERE user_id=$1 AND issue_id=$2 AND type='rate' AND rating IS NOT NULL
           AND undone_by_snapshot_id IS NULL
         ORDER BY timestamp DESC,id DESC LIMIT 1",
            &[&user.id(), &issue_id],
        )
        .await
        .map_err(db::query_error)?;
    let old_rating: Option<f64> = old_rating_row.map(|row| row.get(0));
    let newly_read = request.status.as_deref() == Some("read") && old_status != "read";
    let newly_unread = request.status.as_deref() == Some("unread") && old_status == "read";
    let status_changed = newly_read || newly_unread;
    let requested_rating = request.rating.or(if newly_read {
        Some(DEFAULT_NEW_READ_RATING)
    } else {
        None
    });
    let rating_changed = requested_rating.is_some_and(|rating| Some(rating) != old_rating);
    let final_rating = requested_rating.or(old_rating);
    let alias_changed = requested_alias
        .as_ref()
        .is_some_and(|new_alias| new_alias.as_deref() != old_alias.as_deref());

    // If a direct Save already read the pending issue with this same rating,
    // completing its preserved Roll offer is still a real Roll command. A
    // second command with a fresh key after that offer has been retired is not:
    // otherwise it could step the die twice without any pending offer.
    // An alias-only change is a real write and must not be rejected as a stale offer.
    if source == ROLL_OFFER_SOURCE && !status_changed && !rating_changed && !alias_changed {
        // Event-derived pending (#3230: the legacy session bridge is
        // retired) reports whether this exact offer is still pending.
        let pending =
            crate::reading_session_write::roll_offer_still_pending(tx, user, issue_id, thread_id)
                .await?;
        if !pending {
            return Err(ApiError::Conflict(
                "This Roll offer is no longer pending. Refresh Roll and try again.".into(),
            ));
        }
    }

    // Track die_after and the durable companion ids for roll_offer source
    let (mut die_after, mut source_roll_event_id, mut rating_dice_event_id) = (None, None, None);

    if alias_changed {
        let new_alias = requested_alias.clone().unwrap_or(None);
        tx.execute(
            "UPDATE issues SET issue_number_alias=$1 WHERE id=$2 AND thread_id=$3",
            &[&new_alias, &issue_id, &thread_id],
        )
        .await
        .map_err(db::query_error)?;
    }

    if newly_read {
        tx.execute(
            "UPDATE issues SET status='read', read_at=NOW() WHERE id=$1 AND thread_id=$2",
            &[&issue_id, &thread_id],
        )
        .await
        .map_err(db::query_error)?;
    } else if newly_unread {
        tx.execute(
            "UPDATE issues SET status='unread', read_at=NULL WHERE id=$1 AND thread_id=$2",
            &[&issue_id, &thread_id],
        )
        .await
        .map_err(db::query_error)?;
    }

    // Completing a preserved Roll offer must run its die and queue effects
    // even when a previous independent direct Save read this exact issue with
    // the same rating. Idempotency receipt replay is handled above.
    let mut placement_blockers = None;
    if status_changed || rating_changed || alias_changed || source == ROLL_OFFER_SOURCE {
        let mut placement = None;
        let count_row = tx
            .query_one(
                "SELECT count(*)::int,
                (SELECT id FROM issues WHERE thread_id=$1 AND status='unread'
                 ORDER BY position,id LIMIT 1)
             FROM issues WHERE thread_id=$1 AND status='unread'",
                &[&thread_id],
            )
            .await
            .map_err(db::query_error)?;
        let remaining: i32 = count_row.get(0);
        let next_id: Option<i32> = count_row.get(1);
        let rating_for_thread = if rating_changed {
            requested_rating
        } else {
            None
        };

        if source == ROLL_OFFER_SOURCE {
            // `validate` rejects a Roll offer action without a rating, so the
            // effective rating is always resolved here.
            let rating_value = requested_rating.unwrap_or(DEFAULT_NEW_READ_RATING);
            let effects = RollOfferEffects {
                thread_id,
                issue_id,
                rating: rating_value,
                remaining,
                idempotency_key: &request.idempotency_key,
            };
            let (stepped, offered_by, dice_event_id) =
                apply_roll_offer_effects(tx, user, &effects, placement_is_manual, &mut placement)
                    .await?;
            die_after = Some(stepped);
            source_roll_event_id = offered_by;
            rating_dice_event_id = Some(dice_event_id);
        } else if status_changed && remaining > 0 {
            // Direct source: existing logic for reactivating completed series
            tx.execute(
                "UPDATE threads SET queue_position = (
                     SELECT COALESCE(MAX(other.queue_position), 0) + 1
                     FROM threads other
                     WHERE other.user_id = $1
                       AND other.status = 'active'
                       AND other.queue_position >= 1
                       AND other.id <> $2
                 )
                 WHERE id = $2 AND status = 'completed' AND queue_position < 1",
                &[&user.id(), &thread_id],
            )
            .await
            .map_err(db::query_error)?;
        }

        let updated = tx.query_one(
            "UPDATE threads SET
                 issues_remaining = CASE WHEN $2 THEN $3 ELSE issues_remaining END,
                 next_unread_issue_id = CASE WHEN $2 THEN $4 ELSE next_unread_issue_id END,
                 reading_progress = CASE WHEN $2
                     THEN CASE WHEN $3=0 THEN 'completed' ELSE 'in_progress' END
                     ELSE reading_progress END,
                 status = CASE WHEN $2 AND status NOT IN ('excluded','inactive')
                     THEN CASE WHEN $3=0 THEN 'completed' ELSE 'active' END ELSE status END,
                 queue_position_is_manual = CASE WHEN $2 AND $3=0 AND status NOT IN ('excluded','inactive')
                     THEN FALSE ELSE queue_position_is_manual END,
                 last_rating = COALESCE($5, last_rating),
                 last_activity_at = NOW()
             WHERE id=$1 RETURNING status, next_unread_issue_id",
            &[&thread_id, &status_changed, &remaining, &next_id, &rating_for_thread],
        ).await.map_err(db::query_error)?;
        placement_blockers = placement
            .map(|inputs| {
                evaluated(|| crate::blocked_state::placement_blockers(inputs, thread_id, &updated))
            })
            .transpose()?;
    }

    if let Some(validated) = placement_blockers {
        refresh_blocked_from(tx, user.id(), &validated).await?;
    } else {
        refresh_blocked_threads(tx, user.id()).await?;
    }

    // An already-read issue with a new rating must create correction history.
    // Every client action records its key, including an otherwise idempotent no-op.
    let event_type = if newly_read || rating_changed {
        "rate"
    } else if newly_unread {
        "issue_unread"
    } else {
        "issue_command"
    };
    let issues_read: i32 = i32::from(newly_read);
    let recorded_rating = if event_type == "rate" {
        final_rating
    } else {
        None
    };
    let context = json!({
        "source": source,
        "issue_command_key": request.idempotency_key,
        "issue_command_payload": payload,
        "source_roll_event_id": source_roll_event_id,
    });
    let event_id: i32 = tx
        .query_one(
            "INSERT INTO events
            (user_id,type,timestamp,thread_id,issue_id,issue_number,
             rating,issues_read,die_after,source_roll_event_id,rating_dice_event_id,context,
             issue_command_key,event_source)
         VALUES ($1,$2,NOW(),$3,$4,$5,$6,$7,$8,$9,$10,$11::text::json,$12,$13) RETURNING id",
            &[
                &user.id(),
                &event_type,
                &thread_id,
                &issue_id,
                &issue_number,
                &recorded_rating,
                &issues_read,
                &die_after,
                &source_roll_event_id,
                &rating_dice_event_id,
                &context.to_string(),
                &request.idempotency_key.as_str(),
                &source,
            ],
        )
        .await
        .map_err(db::query_error)?
        .get(0);

    let result = IssueReadRateResponse {
        issue: card(tx, user, issue_id).await?,
        thread: progress(tx, thread_id).await?,
        read_event_created: newly_read,
        rating_event_created: rating_changed,
        replayed: false,
        final_rating,
        die_after,
        die_state: None,
        pool_version: None,
        last_read: None,
    };
    let mut saved = context;
    saved["issue_command_receipt"] = serde_json::to_value(&result).map_err(|e| {
        tracing::debug!(
            error_kind = crate::error_kind(&e),
            "preserved underlying error before mapping"
        );
        ApiError::Internal("Cannot store issue receipt".into())
    })?;
    tx.execute(
        "UPDATE events SET context=$2::text::json WHERE id=$1 AND user_id=$3",
        &[&event_id, &saved.to_string(), &user.id()],
    )
    .await
    .map_err(db::query_error)?;
    // Only an explicit Roll-offer completion may retire the pending offer.
    // A direct read/rate is an independent manual intent, even when it targets
    // the same exact issue currently offered by Roll. Do not change the user's
    // pending selection, die, or queue state as a side effect of a manual Save.
    // #3230: the completion event above (context.source = 'roll_offer') is
    // what retires the event-derived pending offer; the bridge is not written.

    // Unconditional: every completed issue action leaves its bounded,
    // event-keyed undo delta (#3230), whether or not a reading session exists.
    insert_rating_snapshot(
        tx,
        user,
        RatingSnapshot {
            event_id,
            thread_id,
            thread_state: thread_pre_state,
            issue_state,
            pre_positions: &pre_positions,
            pre_die,
        },
    )
    .await?;
    Ok(result)
}

/// Generated OpenAPI document for the direct issue resource.
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(issue_read_rate_documentation, issue_cards_documentation),
    components(schemas(
        IssueReadRateRequest,
        IssueReadRateResponse,
        IssueCardsRequest,
        IssueCardsResponse,
        IssueCard,
        ThreadProgress,
        RollLastRead,
        crate::roll_resources::RollDieStateResponse,
        crate::roll_resources::RollLastRoll
    )),
    modifiers(&IssueSecurityAddon)
)]
pub struct IssueApi;

struct IssueSecurityAddon;
impl utoipa::Modify for IssueSecurityAddon {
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

/// Documentation-only operation used to emit the generated PATCH contract.
#[utoipa::path(
    patch,
    path = "/api/v2/issues/{issue_id}",
    tag = "issues",
    params(("issue_id" = i32, Path, description = "Exact owned issue identifier")),
    request_body = IssueReadRateRequest,
    responses(
        (status = 200, description = "Reconciled issue and thread state", body = IssueReadRateResponse),
        (status = 404, description = "Issue not found for this reader"),
        (status = 409, description = "Idempotency key reused for a different action"),
        (status = 422, description = "Invalid status, rating or idempotency key")
    ),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
fn issue_read_rate_documentation() {}

/// Documentation-only operation used to emit the generated batch card contract.
#[utoipa::path(
    post,
    path = "/api/v2/issues/cards",
    tag = "issues",
    request_body = IssueCardsRequest,
    responses(
        (status = 200, description = "Owner-scoped cards in request order", body = IssueCardsResponse),
        (status = 422, description = "Invalid or unbounded issue id list")
    ),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
fn issue_cards_documentation() {}

#[cfg(test)]
mod tests {
    mod card_plan;

    use super::*;
    use axum::http::StatusCode;
    use utoipa::OpenApi;

    #[path = "cover_parity_tests.rs"]
    mod cover_parity_tests;

    fn request(status: Option<&str>, rating: Option<f64>) -> IssueReadRateRequest {
        IssueReadRateRequest {
            status: status.map(str::to_owned),
            rating,
            issue_number_alias: None,
            idempotency_key: "direct-issue-012345".into(),
            source: None,
        }
    }

    /// One Roll-offer rating: finish the offered issue at `rating` under `key`.
    fn roll_offer(rating: Option<f64>, key: &str) -> IssueReadRateRequest {
        IssueReadRateRequest {
            status: Some("read".into()),
            rating,
            issue_number_alias: None,
            idempotency_key: key.into(),
            source: Some(ROLL_OFFER_SOURCE.into()),
        }
    }

    /// A Roll rating fixture against the real Alembic schema, never a
    /// hand-written approximation. Hold the returned guard through assertions,
    /// since the canonical `public` schema is shared by all native tests.
    async fn roll_offer_fixture(
    ) -> Option<(tokio_postgres::Client, tokio::sync::MutexGuard<'static, ()>)> {
        let state = crate::test_support::test_state(2).await?;
        let guard = crate::test_support::reset_for_test(&state).await;
        let url = crate::test_support::database_url().await;
        let (client, connection) = tokio_postgres::connect(&url, tokio_postgres::NoTls)
            .await
            .expect("canonical test connection");
        tokio::spawn(async move {
            let _ = connection.await;
        });
        // References to next_unread_issue_id and pending_issue_id are linked
        // only after their Issue rows exist: the FKs are not deferrable.
        client
            .batch_execute(
                r#"INSERT INTO users (id, username)
                       VALUES (1, 'roll-reader'), (2, 'other-reader');
                   INSERT INTO threads
                       (id, user_id, title, status, issues_remaining,
                        reading_progress, queue_position, queue_position_is_manual,
                        is_blocked, total_issues)
                   VALUES
                       (10,1,'Offered run','active',2,'in_progress',1,false,false,2),
                       (20,1,'Second run','active',1,'in_progress',2,false,false,1),
                       (30,1,'Control run','active',1,'in_progress',3,false,false,1),
                       (40,1,'Blocked run','active',1,'in_progress',4,false,true,1),
                       (60,2,'Foreign run','active',1,'in_progress',1,false,false,1);
                   INSERT INTO issues
                       (id, thread_id, issue_number, status, position, created_at)
                   VALUES
                       (101,10,'1','unread',1,now()),
                       (102,10,'2','unread',2,now()),
                       (201,20,'1','unread',1,now()),
                       (301,30,'1','unread',1,now()),
                       (401,40,'1','unread',1,now()),
                       (601,60,'1','unread',1,now());
                   UPDATE threads
                      SET next_unread_issue_id = CASE id
                          WHEN 10 THEN 101 WHEN 20 THEN 201 WHEN 30 THEN 301
                          WHEN 40 THEN 401 WHEN 60 THEN 601 END
                    WHERE id IN (10,20,30,40,60);
                   INSERT INTO dependencies
                       (id,source_issue_id,target_issue_id,origin,created_at)
                   VALUES (1,102,401,'reader',now());
                   INSERT INTO events (user_id,type,rating,die_after)
                   VALUES (1,'rate',4.5,8);
                   INSERT INTO events
                       (user_id,type,selected_thread_id,die,result,
                        issue_id,issue_number,context)
                   VALUES (1,'roll',10,6,1,101,'1','{}'::json);"#,
            )
            .await
            .expect("seed canonical Roll offer fixture");
        Some((client, guard))
    }

    /// Queue positions of one reader's owned threads in id order.
    async fn queue_positions(client: &tokio_postgres::Client, ids: &[i32]) -> Vec<i32> {
        let rows = client
            .query(
                "SELECT id,queue_position FROM threads
                 WHERE id = ANY($1::int[]) ORDER BY id",
                &[&ids],
            )
            .await
            .unwrap();
        rows.iter().map(|row| row.get(1)).collect()
    }

    /// The die the latest stored outcome projects to.
    async fn current_die(client: &tokio_postgres::Client, user_id: i32) -> i32 {
        client
            .query_one(
                "SELECT COALESCE(
                    (SELECT die_after FROM events
                     WHERE user_id=$1
                       AND die_after IN (2,4,6,8,10,12,20,30,50,100)
                     ORDER BY timestamp DESC, id DESC LIMIT 1), 6)",
                &[&user_id],
            )
            .await
            .unwrap()
            .get(0)
    }

    #[test]
    fn validates_status_rating_and_idempotency_without_truncating() {
        for rating in [0.5, 3.5, 5.0] {
            assert!(validate(&request(Some("read"), Some(rating))).is_ok());
        }
        for rating in [0.75, 5.25, -0.5, 0.0, f64::NAN, f64::INFINITY] {
            assert!(validate(&request(Some("read"), Some(rating))).is_err());
        }
        assert!(validate(&request(Some("unread"), None)).is_ok());
        assert!(validate(&request(None, Some(4.5))).is_ok());
        assert!(validate(&request(Some("unknown"), None)).is_err());
        assert!(validate(&request(None, None)).is_err());
        let mut bad = request(Some("read"), None);
        bad.idempotency_key = "short".into();
        assert!(validate(&bad).is_err());
        assert!(validate_cards(&IssueCardsRequest {
            issue_ids: vec![1, 2]
        })
        .is_ok());
        assert!(validate_cards(&IssueCardsRequest { issue_ids: vec![] }).is_err());
        // Literal bounds pin the contract value itself, not the constant.
        assert!(
            validate_cards(&IssueCardsRequest {
                issue_ids: vec![1; 200]
            })
            .is_ok(),
            "200 issue ids are accepted at the bound"
        );
        assert!(
            validate_cards(&IssueCardsRequest {
                issue_ids: vec![1; 201]
            })
            .is_err(),
            "201 issue ids are rejected over the bound"
        );
        assert!(validate_cards(&IssueCardsRequest {
            issue_ids: vec![1; MAX_CARD_ISSUES + 1]
        })
        .is_err());
        assert!(validate_cards(&IssueCardsRequest { issue_ids: vec![0] }).is_err());
    }

    /// #3230 (review P1): a direct rating with no session storage writes its
    /// undo delta keyed by user + rating event.
    #[tokio::test]
    async fn direct_rating_without_any_session_writes_event_keyed_undo() {
        let _admin = crate::test_support::required_test_admin_url();
        let url = crate::test_support::database_url().await;
        let _state = crate::test_support::test_state(2)
            .await
            .expect("disposable PostgreSQL required");
        let _db = crate::test_support::reset_for_test(&_state).await;
        let (mut client, connection) = tokio_postgres::connect(&url, tokio_postgres::NoTls)
            .await
            .expect("disposable Postgres");
        tokio::spawn(async move {
            let _ = connection.await;
        });
        client
            .batch_execute(
                "INSERT INTO users (id, username) VALUES (1, 'sessionless-reader');
                 INSERT INTO threads
                     (id, user_id, title, status, issues_remaining,
                      reading_progress, queue_position, queue_position_is_manual,
                      is_blocked, total_issues)
                 VALUES (10, 1, 'Sessionless run', 'active', 2, 'in_progress', 1, false, false, 2);
                 INSERT INTO issues (id, thread_id, issue_number, status, position, created_at)
                 VALUES (101, 10, '1', 'unread', 1, now()), (102, 10, '2', 'unread', 2, now());
                 UPDATE threads SET next_unread_issue_id = 101 WHERE id = 10;",
            )
            .await
            .expect("seed sessionless rating fixture");

        let user = AuthenticatedUser::for_test(1);
        let tx = client.transaction().await.unwrap();
        let result = persist(&tx, user, 101, &request(Some("read"), Some(4.5)))
            .await
            .expect("direct rating succeeds without a session");
        tx.commit().await.unwrap();
        assert!(result.read_event_created);
        assert_eq!(result.final_rating, Some(4.5));

        let snapshot = client
            .query_one(
                "SELECT user_id, event_id, snapshot_kind,
                        schema_version, expires_at > NOW()
                 FROM snapshots WHERE user_id = 1",
                &[],
            )
            .await
            .expect("the sessionless rating still leaves undo evidence");
        assert_eq!(snapshot.get::<_, i32>(0), 1);
        assert!(
            snapshot.get::<_, Option<i32>>(1).is_some(),
            "keyed by rating event"
        );
        assert_eq!(snapshot.get::<_, String>(2), "delta");
        assert_eq!(snapshot.get::<_, i32>(3), 2);
        assert!(
            snapshot.get::<_, bool>(4),
            "evidence carries a live 90-day expiry"
        );
    }

    #[tokio::test]
    async fn direct_read_is_owner_scoped_and_does_not_touch_roll_or_queue() {
        let _admin = crate::test_support::required_test_admin_url();
        let url = crate::test_support::database_url().await;
        let _state = crate::test_support::test_state(2)
            .await
            .expect("disposable PostgreSQL required");
        let _db = crate::test_support::reset_for_test(&_state).await;
        let (mut first, connection) = tokio_postgres::connect(&url, tokio_postgres::NoTls)
            .await
            .expect("disposable Postgres");
        tokio::spawn(async move {
            let _ = connection.await;
        });
        first
            .batch_execute(r#"INSERT INTO users (id, username) VALUES (1, 'reader-1'), (2, 'reader-2');
                 INSERT INTO threads
                     (id, user_id, title, status, issues_remaining,
                      next_unread_issue_id, reading_progress, last_rating,
                      queue_position, queue_position_is_manual,
                      last_activity_at, is_blocked)
                 VALUES
                     (10, 1, 'Excluded run', 'excluded', 3, NULL,
                      'in_progress', 4.0, 0, true, NULL, false),
                     (20, 2, 'Private run', 'active', 1, NULL,
                      'in_progress', NULL, 1, false, NULL, false),
                     (30, 1, 'Dependent run', 'active', 1, NULL,
                      'in_progress', NULL, 2, false, NULL, true),
                     (40, 1, 'Cbl control run', 'active', 1, NULL,
                      'in_progress', NULL, 3, false, NULL, false),
                     (50, 1, 'Finished run', 'completed', 0, NULL,
                      'completed', NULL, 0, false, NULL, false),
                     (60, 1, 'Live source run', 'active', 3, NULL,
                      'in_progress', NULL, 4, false, NULL, false);
                 INSERT INTO issues
                     (id, thread_id, issue_number, status, position, read_at, created_at)
                 VALUES
                     (101, 10, '1', 'unread', 1, NULL, now()),
                     (102, 10, '2', 'unread', 2, NULL, now()),
                     (110, 10, '10', 'unread', 10, NULL, now()),
                     (201, 20, '1', 'unread', 1, NULL, now()),
                     (301, 30, '1', 'unread', 1, NULL, now()),
                     (401, 40, '1', 'unread', 1, NULL, now()),
                     (501, 50, '1', 'read', 1, NOW(), now()),
                     (601, 60, '1', 'unread', 1, NULL, now());
                 UPDATE threads SET next_unread_issue_id = 101 WHERE id = 10;
                 UPDATE threads SET next_unread_issue_id = 201 WHERE id = 20;
                 UPDATE threads SET next_unread_issue_id = 301 WHERE id = 30;
                 UPDATE threads SET next_unread_issue_id = 401 WHERE id = 40;
                 UPDATE threads SET next_unread_issue_id = 601 WHERE id = 60;
                 INSERT INTO dependencies
                     (id, created_at, source_issue_id, target_issue_id, note)
                 VALUES
                     (1, now(), 102, 301, NULL),
                     (2, now(), 101, 401, 'cbl-order:legacy-materialization'),
                     (3, now(), 601, 301, NULL);
                 INSERT INTO events
                     (user_id,type,selected_thread_id,die,result,issue_id,
                      issue_number,context,timestamp)
                 VALUES (1,'roll',10,6,1,101,'1',
                         '{"roll_offer_key":"direct-read-fixture-offer"}'::json,now());
                 INSERT INTO external_identities
                     (id, provider, entity_type, external_id, metadata_json,
                      created_at, updated_at)
                 VALUES (50, 'comicvine', 'issue', '4000-42',
                         '{"image":{"medium_url":"https://comicvine.example/covers/issue10.jpg"}}'::json,
                         now(), now()),
                        (51, 'comicvine', 'issue', '4000-43',
                         '{"primary_image":"https://comicvine.example/covers/issue2.jpg"}'::json,
                         now(), now()),
                        (52, 'comicvine', 'issue', '4000-44',
                         '{"image":{"super_url":"https://comicvine.example/covers/dependent.jpg"}}'::json,
                         now(), now());
                 INSERT INTO issue_external_identity_mappings
                     (id, issue_id, external_identity_id, status, 
                      created_at, updated_at)
                 VALUES (500, 110, 50, 'confirmed', now(), now()),
                        (501, 102, 51, 'confirmed', now(), now()),
                        (502, 301, 52, 'confirmed', now(), now());"#)
            .await
            .expect("seed canonical schema");
        let user = AuthenticatedUser::for_test(1);
        let mut command = request(Some("read"), Some(4.5));
        let tx = first.transaction().await.unwrap();
        let read = persist(&tx, user, 110, &command).await.unwrap();
        tx.commit().await.unwrap();
        assert!(read.read_event_created);
        assert!(read.rating_event_created);
        // A direct read never touches the Roll die ladder: that state belongs
        // to the Roll flow (issue #3581).
        assert_eq!(read.die_after, None);
        assert_eq!(read.issue.issue_number, "10");
        assert_eq!(read.issue.status, "read");
        assert_eq!(read.issue.rating, Some(4.5));
        assert!(read.issue.has_confirmed_identity);
        assert_eq!(read.issue.comicvine_issue_id.as_deref(), Some("4000-42"));
        assert_eq!(
            read.issue.cover_image_url.as_deref(),
            Some("https://comicvine.example/covers/issue10.jpg")
        );
        assert_eq!(read.thread.status, "excluded");
        assert_eq!(read.thread.issues_remaining, 2);
        assert_eq!(read.thread.next_unread_issue_id, Some(101));
        assert_eq!(
            first
                .query_one("SELECT status FROM issues WHERE id=102", &[])
                .await
                .unwrap()
                .get::<_, String>(0),
            "unread"
        );
        // The event-derived pending offer survives the direct read (#3230).
        let tx = first.transaction().await.unwrap();
        let still_pending = crate::reading_session_write::event_pending_offer(&tx, user)
            .await
            .unwrap();
        tx.rollback().await.unwrap();
        assert_eq!(still_pending, Some((10, Some(101))));
        let queue = first
            .query_one(
                "SELECT queue_position,queue_position_is_manual FROM threads WHERE id=10",
                &[],
            )
            .await
            .unwrap();
        assert_eq!(queue.get::<_, i32>(0), 0);
        assert!(queue.get::<_, bool>(1));

        let tx = first.transaction().await.unwrap();
        let replay = persist(&tx, user, 110, &command).await.unwrap();
        tx.commit().await.unwrap();
        assert!(replay.replayed);
        assert_eq!(replay.issue, read.issue);
        assert_eq!(replay.thread, read.thread);
        let count: i64 = first
            .query_one("SELECT COUNT(*) FROM events WHERE user_id=1", &[])
            .await
            .unwrap()
            .get(0);
        // The seeded roll offer event plus the one direct read event.
        assert_eq!(count, 2);
        command.rating = Some(3.5);
        let tx = first.transaction().await.unwrap();
        let collision = persist(&tx, user, 110, &command).await.unwrap_err();
        tx.rollback().await.unwrap();
        assert_eq!(collision.status(), StatusCode::CONFLICT);

        let correction = IssueReadRateRequest {
            status: None,
            rating: Some(3.5),
            issue_number_alias: None,
            idempotency_key: "direct-issue-correction-01".into(),
            source: None,
        };
        let tx = first.transaction().await.unwrap();
        let corrected = persist(&tx, user, 110, &correction).await.unwrap();
        tx.commit().await.unwrap();
        assert!(!corrected.read_event_created);
        assert!(corrected.rating_event_created);
        assert_eq!(corrected.issue.rating, Some(3.5));
        assert_eq!(corrected.thread.status, "excluded");
        assert_eq!(
            first
                .query_one("SELECT COUNT(*) FROM events WHERE type='rate'", &[])
                .await
                .unwrap()
                .get::<_, i64>(0),
            2
        );

        // #5525: an explicitly selected authorized issue from a blocked
        // thread is not a random Roll candidate. Its prerequisites cannot
        // veto a direct read, and the test rolls it back to keep the automatic
        // eligibility fixtures unmodified for the following assertions.
        let mut blocked_action = request(Some("read"), Some(4.0));
        blocked_action.idempotency_key = "direct-blocked-owned-issue-01".into();
        let tx = first.transaction().await.unwrap();
        let blocked_owned = persist(&tx, user, 301, &blocked_action)
            .await
            .expect("manual reading of a blocked owned issue must succeed");
        assert!(blocked_owned.read_event_created);
        assert_eq!(blocked_owned.issue.status, "read");
        assert_eq!(blocked_owned.die_after, None);
        tx.rollback().await.unwrap();

        // The persisted derived `threads.is_blocked` flag is what native Skip
        // and the legacy queue filter on. A source Thread removed from the
        // queue (#7755) contributes nothing: reading issue 102 in excluded
        // Thread 10 leaves thread 30 blocked only by the live prerequisite 601.
        let tx = first.transaction().await.unwrap();
        let removed_source_read = persist(
            &tx,
            user,
            102,
            &IssueReadRateRequest {
                status: Some("read".into()),
                rating: None,
                issue_number_alias: None,
                idempotency_key: "direct-issue-removed-source-01".into(),
                source: None,
            },
        )
        .await
        .unwrap();
        tx.commit().await.unwrap();
        assert!(removed_source_read.read_event_created);
        assert!(
            first
                .query_one("SELECT is_blocked FROM threads WHERE id=30", &[])
                .await
                .unwrap()
                .get::<_, bool>(0),
            "a removed source Thread must not clear another live prerequisite"
        );
        // Restore the removed source issue so the later next-unread
        // assertions keep their original fixture shape.
        let tx = first.transaction().await.unwrap();
        persist(
            &tx,
            user,
            102,
            &IssueReadRateRequest {
                status: Some("unread".into()),
                rating: None,
                issue_number_alias: None,
                idempotency_key: "direct-issue-removed-source-restore-01".into(),
                source: None,
            },
        )
        .await
        .unwrap();
        tx.commit().await.unwrap();
        // A direct read of the live prerequisite clears the dependent flag; a
        // direct unread sets it again.
        let tx = first.transaction().await.unwrap();
        let unblocked = persist(
            &tx,
            user,
            601,
            &IssueReadRateRequest {
                status: Some("read".into()),
                rating: None,
                issue_number_alias: None,
                idempotency_key: "direct-issue-unblock-01".into(),
                source: None,
            },
        )
        .await
        .unwrap();
        tx.commit().await.unwrap();
        assert!(unblocked.read_event_created);
        assert!(
            !first
                .query_one("SELECT is_blocked FROM threads WHERE id=30", &[])
                .await
                .unwrap()
                .get::<_, bool>(0),
            "reading the prerequisite must clear the dependent thread's flag"
        );
        // The undo delta records the pre-action blocked flag so undo re-blocks
        // the dependent series.
        let blocked_snapshot = first
            .query_one(
                "SELECT public.snapshot_thread_states_json(id)::text, public.snapshot_session_state_json(id)::text
                 FROM snapshots WHERE user_id=1 ORDER BY id DESC LIMIT 1",
                &[],
            )
            .await
            .unwrap();
        let blocked_states: Value =
            serde_json::from_str(&blocked_snapshot.get::<_, String>(0)).unwrap();
        assert_eq!(blocked_states["_blocked_changes"]["30"], true);
        let blocked_session: Value =
            serde_json::from_str(&blocked_snapshot.get::<_, String>(1)).unwrap();
        assert_eq!(
            blocked_session["current_die"], 6,
            "the undo event records the event-derived die, never the legacy session manual die (#6026)"
        );
        let tx = first.transaction().await.unwrap();
        let reblocked = persist(
            &tx,
            user,
            601,
            &IssueReadRateRequest {
                status: Some("unread".into()),
                rating: None,
                issue_number_alias: None,
                idempotency_key: "direct-issue-reblock-01".into(),
                source: None,
            },
        )
        .await
        .unwrap();
        tx.commit().await.unwrap();
        assert!(!reblocked.read_event_created);
        assert!(
            first
                .query_one("SELECT is_blocked FROM threads WHERE id=30", &[])
                .await
                .unwrap()
                .get::<_, bool>(0),
            "marking the prerequisite unread must restore the blocked flag"
        );
        assert!(
            !first
                .query_one("SELECT is_blocked FROM threads WHERE id=40", &[])
                .await
                .unwrap()
                .get::<_, bool>(0),
            "cbl-order edges must never contribute to the derived blocked flag"
        );

        // A completed series at position 0 is a reachable state (for example a
        // restored fully-read run). A direct unread reactivates it, and the
        // invariant `active => queue_position >= 1` means it must join the
        // queue behind the reader's existing positions without reordering them.
        let tx = first.transaction().await.unwrap();
        let reactivated = persist(
            &tx,
            user,
            501,
            &IssueReadRateRequest {
                status: Some("unread".into()),
                rating: None,
                issue_number_alias: None,
                idempotency_key: "direct-issue-reactivate-01".into(),
                source: None,
            },
        )
        .await
        .unwrap();
        tx.commit().await.unwrap();
        assert_eq!(reactivated.thread.status, "active");
        assert_eq!(reactivated.thread.issues_remaining, 1);
        let reactivated_queue = first
            .query_one("SELECT status,queue_position FROM threads WHERE id=50", &[])
            .await
            .unwrap();
        assert_eq!(reactivated_queue.get::<_, String>(0), "active");
        // max_queue_position(user 1) is 4 (threads 30, 40 and 60); the
        // reactivated series appends at 5 and nothing else moves.
        assert_eq!(reactivated_queue.get::<_, i32>(1), 5);
        let positions: Vec<(i32, i32)> = first
            .query(
                "SELECT id,queue_position FROM threads WHERE user_id=1 AND id IN (30,40) ORDER BY id",
                &[],
            )
            .await
            .unwrap()
            .iter()
            .map(|row| (row.get(0), row.get(1)))
            .collect();
        assert_eq!(positions, vec![(30, 2), (40, 3)]);
        // Canonical active-queue predicate plus the native Skip pool gate
        // (`status='active' AND queue_position>=1 AND is_blocked=false`).
        let eligible: i64 = first
            .query_one(
                "SELECT COUNT(*) FROM threads
                 WHERE id=50 AND status='active' AND queue_position>=1 AND is_blocked=false",
                &[],
            )
            .await
            .unwrap()
            .get(0);
        assert_eq!(
            eligible, 1,
            "a reactivated completed series must regain queue membership"
        );

        let tx = first.transaction().await.unwrap();
        let foreign = persist(&tx, user, 201, &request(Some("read"), None))
            .await
            .unwrap_err();
        tx.rollback().await.unwrap();
        assert_eq!(foreign.status(), StatusCode::NOT_FOUND);
        let tx = first.transaction().await.unwrap();
        let unmapped = persist(
            &tx,
            user,
            101,
            &IssueReadRateRequest {
                status: Some("read".into()),
                rating: None,
                issue_number_alias: None,
                idempotency_key: "direct-issue-default-01".into(),
                source: None,
            },
        )
        .await
        .unwrap();
        tx.commit().await.unwrap();
        assert_eq!(unmapped.issue.rating, Some(3.5));
        assert_eq!(unmapped.issue.mapping_state, "unmapped");
        assert_eq!(unmapped.issue.cover_image_url, None);
        assert_eq!(unmapped.thread.next_unread_issue_id, Some(102));
        // A manual read of the exact pending issue must also preserve the
        // existing Roll offer (#3230: the pending offer is event-derived).
        let tx = first.transaction().await.unwrap();
        let unchanged = crate::reading_session_write::event_pending_offer(&tx, user)
            .await
            .unwrap();
        tx.rollback().await.unwrap();
        assert_eq!(
            unchanged,
            Some((10, Some(101))),
            "a direct Save cannot replace or retire the pending Roll offer"
        );

        let bounded = cards(&first, user, &[110, 999_999, 110, 201, 101])
            .await
            .unwrap();
        assert_eq!(
            bounded
                .items
                .iter()
                .map(|card| card.issue_id)
                .collect::<Vec<_>>(),
            vec![110, 101]
        );
        assert_eq!(bounded.items[0].thread_title, "Excluded run");
        assert_eq!(bounded.items[0].rating, Some(3.5));
        assert_eq!(bounded.items[0].mapping_state, "confirmed");
        assert_eq!(
            bounded.items[0].cover_image_url.as_deref(),
            Some("https://comicvine.example/covers/issue10.jpg")
        );
        assert_eq!(bounded.items[1].mapping_state, "unmapped");
        assert_eq!(bounded.items[1].cover_image_url, None);

        // Production regression #4722: confirmed ComicVine mappings may have
        // only primary_image, even though Roll displays that stored artwork.
        // The batch and single-card (direct PATCH response) projections agree.
        let covers = cards(&first, user, &[102, 301]).await.unwrap();
        assert_eq!(covers.items.len(), 2);
        assert_eq!(covers.items[0].mapping_state, "confirmed");
        assert_eq!(
            covers.items[0].cover_image_url.as_deref(),
            Some("https://comicvine.example/covers/issue2.jpg")
        );
        assert_eq!(
            covers.items[1].cover_image_url.as_deref(),
            Some("https://comicvine.example/covers/dependent.jpg")
        );
        let tx = first.transaction().await.unwrap();
        let direct = card(&tx, user, 102).await.unwrap();
        assert_eq!(direct.comicvine_issue_id.as_deref(), Some("4000-43"));
        assert_eq!(direct.cover_image_url, covers.items[0].cover_image_url);
        tx.rollback().await.unwrap();
    }

    #[tokio::test]
    async fn roll_offer_rating_steps_the_die_down_and_moves_the_series_forward() {
        let Some((mut client, _db_guard)) = roll_offer_fixture().await else {
            return;
        };
        let user = AuthenticatedUser::for_test(1);

        let tx = client.transaction().await.unwrap();
        let rated = persist(
            &tx,
            user,
            101,
            &roll_offer(Some(4.5), "roll-offer-high-001"),
        )
        .await
        .unwrap();
        tx.commit().await.unwrap();

        // A rating at or above the threshold steps the die down from d8 to d6.
        assert!(rated.read_event_created);
        assert!(rated.rating_event_created);
        assert_eq!(rated.die_after, Some(6));
        assert_eq!(rated.final_rating, Some(4.5));
        assert_eq!(rated.thread.issues_remaining, 1);
        assert_eq!(rated.thread.next_unread_issue_id, Some(102));
        assert_eq!(current_die(&client, 1).await, 6);
        // The series moves to the front and every other row shifts back.
        assert_eq!(
            queue_positions(&client, &[10, 20, 30, 40]).await,
            vec![1, 2, 3, 4]
        );
        // The rating links back to the roll event that offered this exact issue.
        let offering_roll: i32 = client
            .query_one(
                "SELECT id FROM events WHERE type='roll' AND issue_id=101",
                &[],
            )
            .await
            .unwrap()
            .get(0);
        let linked = client
            .query_one(
                "SELECT context->>'source', context->>'source_roll_event_id',
                        source_roll_event_id, die_after
                 FROM events
                 WHERE context->>'issue_command_key'='roll-offer-high-001'",
                &[],
            )
            .await
            .unwrap();
        assert_eq!(linked.get::<_, String>(0), "roll_offer");
        assert_eq!(
            linked.get::<_, Option<String>>(1),
            Some(offering_roll.to_string())
        );
        assert_eq!(linked.get::<_, Option<i32>>(2), Some(offering_roll));
        assert_eq!(linked.get::<_, Option<i32>>(3), Some(6));
        // The completion event retires the pending offer for the exact rated
        // issue (#3230).
        let tx = client.transaction().await.unwrap();
        let pending = crate::reading_session_write::event_pending_offer(&tx, user)
            .await
            .unwrap();
        tx.rollback().await.unwrap();
        assert_eq!(pending, None);

        // The rating writes the version-two undo delta the Python undo service
        // consumes, so the Roll "Undo rating" action still restores this state.
        let snapshot = client
            .query_one(
                "SELECT public.snapshot_thread_states_json(id)::text, public.snapshot_session_state_json(id)::text, description,
                        snapshot_kind, schema_version, event_id
                 FROM snapshots WHERE user_id=1 ORDER BY id DESC LIMIT 1",
                &[],
            )
            .await
            .unwrap();
        assert_eq!(snapshot.get::<_, String>(2), "After rating");
        assert_eq!(snapshot.get::<_, String>(3), "delta");
        assert_eq!(snapshot.get::<_, i32>(4), 2);
        assert!(snapshot.get::<_, Option<i32>>(5).is_some());
        let states: Value = serde_json::from_str(&snapshot.get::<_, String>(0)).unwrap();
        assert_eq!(states["_version"], 2);
        assert_eq!(states["10"]["issues_remaining"], 2);
        assert_eq!(states["10"]["next_unread_issue_id"], 101);
        assert_eq!(states["10"]["issue_changes"][0]["status"], "unread");
        let session_doc: Value = serde_json::from_str(&snapshot.get::<_, String>(1)).unwrap();
        assert_eq!(session_doc["current_die"], 8);
        // #3230: the delta captures no session pre-state; the restored die is
        // the only session-shaped field the undo service consumes.
        assert_eq!(session_doc.get("pending_issue_id"), None);

        // An identical retry replays the original receipt and never steps the
        // ladder or the queue twice.
        let tx = client.transaction().await.unwrap();
        let replay = persist(
            &tx,
            user,
            101,
            &roll_offer(Some(4.5), "roll-offer-high-001"),
        )
        .await
        .unwrap();
        tx.commit().await.unwrap();
        assert!(replay.replayed);
        assert_eq!(replay.die_after, Some(6));
        assert_eq!(replay.issue, rated.issue);
        assert_eq!(current_die(&client, 1).await, 6);
        assert_eq!(
            queue_positions(&client, &[10, 20, 30, 40]).await,
            vec![1, 2, 3, 4]
        );
        // Four events: the seeded die outcome and offer, the dice command that
        // steps the ladder, and the issue event that records the read.
        assert_eq!(
            client
                .query_one("SELECT COUNT(*) FROM events WHERE user_id=1", &[])
                .await
                .unwrap()
                .get::<_, i64>(0),
            4
        );
        // A replayed request must not write a second undo point.
        assert_eq!(
            client
                .query_one("SELECT COUNT(*) FROM snapshots WHERE user_id=1", &[])
                .await
                .unwrap()
                .get::<_, i64>(0),
            1
        );
    }

    #[tokio::test]
    async fn roll_offer_completion_after_direct_read_still_steps_die_once() {
        let Some((mut client, _db_guard)) = roll_offer_fixture().await else {
            return;
        };
        let user = AuthenticatedUser::for_test(1);

        let mut direct = request(Some("read"), Some(4.5));
        direct.idempotency_key = "direct-while-offered-001".into();
        let tx = client.transaction().await.unwrap();
        let manually_read = persist(&tx, user, 101, &direct).await.unwrap();
        tx.commit().await.unwrap();
        assert!(manually_read.read_event_created);
        assert_eq!(manually_read.die_after, None);
        assert_eq!(current_die(&client, 1).await, 8);
        // A direct Save never retires the event-derived pending offer.
        let tx = client.transaction().await.unwrap();
        let still_pending = crate::reading_session_write::event_pending_offer(&tx, user)
            .await
            .unwrap();
        tx.rollback().await.unwrap();
        assert_eq!(still_pending, Some((10, Some(101))));

        // This is an actual Roll-offer completion with a different command key.
        // No issue status or rating changes remain, but the completion still
        // owns the die/queue action and retires the preserved offer.
        let completion = roll_offer(Some(4.5), "roll-after-direct-001");
        let tx = client.transaction().await.unwrap();
        let rated = persist(&tx, user, 101, &completion).await.unwrap();
        tx.commit().await.unwrap();
        assert!(!rated.read_event_created);
        assert!(!rated.rating_event_created);
        assert_eq!(rated.final_rating, Some(4.5));
        assert_eq!(rated.die_after, Some(6));
        assert_eq!(current_die(&client, 1).await, 6);
        assert_eq!(
            queue_positions(&client, &[10, 20, 30, 40]).await,
            vec![1, 2, 3, 4]
        );
        // The completion event retires the pending offer for every reader.
        let tx = client.transaction().await.unwrap();
        let retired = crate::reading_session_write::event_pending_offer(&tx, user)
            .await
            .unwrap();
        tx.rollback().await.unwrap();
        assert_eq!(retired, None);
        assert_eq!(
            client
                .query_one(
                    "SELECT COUNT(*) FROM events
                     WHERE user_id=1 AND issue_id=101 AND issues_read=1",
                    &[],
                )
                .await
                .unwrap()
                .get::<_, i64>(0),
            1,
            "Roll completion must never duplicate the direct read event"
        );

        let tx = client.transaction().await.unwrap();
        let replay = persist(&tx, user, 101, &completion).await.unwrap();
        tx.commit().await.unwrap();
        assert!(replay.replayed);
        assert_eq!(replay.die_after, Some(6));
        assert_eq!(current_die(&client, 1).await, 6);

        let tx = client.transaction().await.unwrap();
        let second_completion = persist(
            &tx,
            user,
            101,
            &roll_offer(Some(4.5), "roll-after-direct-again-001"),
        )
        .await
        .unwrap_err();
        tx.rollback().await.unwrap();
        assert_eq!(second_completion.status(), StatusCode::CONFLICT);
        assert_eq!(current_die(&client, 1).await, 6);
    }

    #[tokio::test]
    async fn roll_offer_low_rating_steps_the_die_up_and_seats_the_series_last() {
        let Some((mut client, _db_guard)) = roll_offer_fixture().await else {
            return;
        };
        let user = AuthenticatedUser::for_test(1);

        let tx = client.transaction().await.unwrap();
        let rated = persist(
            &tx,
            user,
            201,
            &roll_offer(Some(3.0), "roll-offer-low-0001"),
        )
        .await
        .unwrap();
        tx.commit().await.unwrap();

        // A below-threshold rating steps the die up, never down.
        assert_eq!(rated.die_after, Some(10));
        assert_eq!(current_die(&client, 1).await, 10);
        // This was the series' only unread issue, so it is completed and seats
        // behind every other queued series; the low rating never promotes it.
        assert_eq!(rated.thread.issues_remaining, 0);
        assert_eq!(rated.thread.status, "completed");
        assert_eq!(
            queue_positions(&client, &[10, 20, 30, 40]).await,
            vec![1, 4, 2, 3]
        );
        assert_eq!(
            client
                .query_one("SELECT status FROM threads WHERE id=20", &[])
                .await
                .unwrap()
                .get::<_, String>(0),
            "completed"
        );
        // The undo delta records the pre-rating queue positions of every row
        // the rating moved, so undo restores the exact queue order.
        let states: Value = serde_json::from_str(
            &client
                .query_one(
                    "SELECT public.snapshot_thread_states_json(id)::text FROM snapshots
                     WHERE user_id=1 ORDER BY id DESC LIMIT 1",
                    &[],
                )
                .await
                .unwrap()
                .get::<_, String>(0),
        )
        .unwrap();
        assert_eq!(states["_queue_changes"]["20"], 2);
        assert_eq!(states["_queue_changes"]["30"], 3);
        assert_eq!(states["_queue_changes"]["40"], 4);
    }

    #[tokio::test]
    async fn roll_offer_completion_moves_the_series_to_the_back() {
        let Some((mut client, _db_guard)) = roll_offer_fixture().await else {
            return;
        };
        let user = AuthenticatedUser::for_test(1);

        // The last unread issue of the front series, rated above threshold:
        // completion wins over the front move, exactly as the legacy writer
        // ordered it.
        let tx = client.transaction().await.unwrap();
        let rated = persist(
            &tx,
            user,
            101,
            &roll_offer(Some(4.5), "roll-offer-done-001"),
        )
        .await
        .unwrap();
        tx.commit().await.unwrap();
        assert_eq!(rated.thread.issues_remaining, 1);
        assert_eq!(rated.die_after, Some(6));
        let tx = client.transaction().await.unwrap();
        let finished = persist(
            &tx,
            user,
            102,
            &roll_offer(Some(4.5), "roll-offer-done-002"),
        )
        .await
        .unwrap();
        tx.commit().await.unwrap();

        assert_eq!(finished.thread.issues_remaining, 0);
        assert_eq!(finished.thread.status, "completed");
        assert_eq!(
            finished.thread.reading_progress.as_deref(),
            Some("completed")
        );
        assert_eq!(finished.die_after, Some(4));
        assert_eq!(current_die(&client, 1).await, 4);
        // The finished series sits behind every other queued series, and the
        // remaining positions stay dense.
        assert_eq!(
            queue_positions(&client, &[10, 20, 30, 40]).await,
            vec![4, 1, 2, 3]
        );
        // Completing a series clears its reader placement (#3638).
        assert!(!client
            .query_one(
                "SELECT queue_position_is_manual FROM threads WHERE id=10",
                &[]
            )
            .await
            .unwrap()
            .get::<_, bool>(0));
    }

    #[tokio::test]
    async fn roll_offer_rating_of_a_manually_placed_series_keeps_its_position() {
        let Some((mut client, _db_guard)) = roll_offer_fixture().await else {
            return;
        };
        // A second unread issue keeps the series in play after the first
        // rating, and the reader has placed it by hand.
        client
            .batch_execute(
                "INSERT INTO issues
                     (id,thread_id,issue_number,status,position,created_at)
                 VALUES (302,30,'2','unread',2,now());
                 UPDATE threads
                 SET issues_remaining=2, queue_position_is_manual=true WHERE id=30",
            )
            .await
            .unwrap();
        let user = AuthenticatedUser::for_test(1);

        // The reader placed this series by hand, so a below-threshold rating
        // must not demote it (#3638).
        let tx = client.transaction().await.unwrap();
        let rated = persist(
            &tx,
            user,
            301,
            &roll_offer(Some(2.5), "roll-offer-manual-01"),
        )
        .await
        .unwrap();
        tx.commit().await.unwrap();
        assert_eq!(rated.die_after, Some(10));
        assert_eq!(rated.thread.issues_remaining, 1);
        assert_eq!(rated.thread.status, "active");
        assert_eq!(
            queue_positions(&client, &[10, 20, 30, 40]).await,
            vec![1, 2, 3, 4],
            "a manual placement survives a below-threshold Roll rating"
        );
        assert!(
            client
                .query_one(
                    "SELECT queue_position_is_manual FROM threads WHERE id=30",
                    &[]
                )
                .await
                .unwrap()
                .get::<_, bool>(0),
            "the same rating keeps the reader's manual placement recorded"
        );

        // Finishing the series is a different transition: completion seats the
        // series behind the queue and clears the manual placement (#3638).
        let tx = client.transaction().await.unwrap();
        let finished = persist(
            &tx,
            user,
            302,
            &roll_offer(Some(4.5), "roll-offer-manual-02"),
        )
        .await
        .unwrap();
        tx.commit().await.unwrap();
        assert_eq!(finished.die_after, Some(8));
        assert_eq!(finished.thread.issues_remaining, 0);
        assert_eq!(finished.thread.status, "completed");
        assert_eq!(
            queue_positions(&client, &[10, 20, 30, 40]).await,
            vec![1, 2, 4, 3]
        );
        assert!(
            !client
                .query_one(
                    "SELECT queue_position_is_manual FROM threads WHERE id=30",
                    &[]
                )
                .await
                .unwrap()
                .get::<_, bool>(0),
            "completing a series clears its reader placement"
        );
    }

    #[tokio::test]
    async fn roll_offer_low_rating_never_repositions_a_blocked_series() {
        let Some((mut client, _db_guard)) = roll_offer_fixture().await else {
            return;
        };
        // A second unread issue keeps the blocked series in play, and that
        // remaining issue carries its own unread prerequisite so the series
        // stays outside the rollable set after the first issue is read. The
        // series is also moved to the front of the queue, so a completion move
        // to the back is observable.
        client
            .batch_execute(
                "INSERT INTO issues
                     (id,thread_id,issue_number,status,position,created_at)
                 VALUES (402,40,'2','unread',2,now());
                 INSERT INTO dependencies
                     (id,source_issue_id,target_issue_id,origin,created_at)
                 VALUES (2,102,402,'reader',now());
                 UPDATE threads SET issues_remaining=2 WHERE id=40;
                 UPDATE threads SET queue_position=1 WHERE id=40;
                 UPDATE threads SET queue_position=2 WHERE id=10;
                 UPDATE threads SET queue_position=3 WHERE id=20;
                 UPDATE threads SET queue_position=4 WHERE id=30;",
            )
            .await
            .unwrap();
        let user = AuthenticatedUser::for_test(1);

        // A blocked series is outside the rollable set, so the below-threshold
        // "seat it beyond the die pool" placement is not computed for it.
        let tx = client.transaction().await.unwrap();
        let low = persist(
            &tx,
            user,
            401,
            &roll_offer(Some(3.5), "roll-offer-block-001"),
        )
        .await
        .unwrap();
        tx.commit().await.unwrap();
        assert_eq!(low.die_after, Some(10));
        assert_eq!(low.thread.issues_remaining, 1);
        assert_eq!(low.thread.status, "active");
        assert_eq!(
            queue_positions(&client, &[10, 20, 30, 40]).await,
            vec![2, 3, 4, 1],
            "a below-threshold rating leaves a blocked series where it is"
        );

        // Completing it is a different transition: the finished series leaves
        // the pool behind the rest of the queue.
        let tx = client.transaction().await.unwrap();
        let finished = persist(
            &tx,
            user,
            402,
            &roll_offer(Some(4.5), "roll-offer-block-002"),
        )
        .await
        .unwrap();
        tx.commit().await.unwrap();
        assert_eq!(finished.die_after, Some(8));
        assert_eq!(finished.thread.issues_remaining, 0);
        assert_eq!(finished.thread.status, "completed");
        assert_eq!(
            queue_positions(&client, &[10, 20, 30, 40]).await,
            vec![1, 2, 3, 4]
        );
    }

    #[tokio::test]
    async fn roll_offer_rating_is_not_gated_by_a_changed_frontier_or_queue() {
        let Some((mut client, _db_guard)) = roll_offer_fixture().await else {
            return;
        };
        let user = AuthenticatedUser::for_test(1);

        // #4453: eligibility decides what Roll offers; it never revokes
        // permission to finish the comic that was offered. Reorder the queue,
        // push this series to the back, block it, and record a newer rating
        // step, then rate the exact offered issue.
        client
            .batch_execute(
                "UPDATE threads SET queue_position=4 WHERE id=10;
                 UPDATE threads SET queue_position=1 WHERE id=30;
                 UPDATE threads SET queue_position=2 WHERE id=20;
                 UPDATE threads SET queue_position=3 WHERE id=40;
                 UPDATE threads SET is_blocked=true WHERE id=10;
                 INSERT INTO events
                     (user_id,type,rating,die_after,thread_id)
                     VALUES (1,'rate',4.0,12,10);",
            )
            .await
            .unwrap();

        let tx = client.transaction().await.unwrap();
        let rated = persist(
            &tx,
            user,
            101,
            &roll_offer(Some(4.0), "roll-offer-front-001"),
        )
        .await
        .unwrap();
        tx.commit().await.unwrap();

        assert!(rated.read_event_created);
        assert_eq!(rated.issue.status, "read");
        // The die was seeded at d12, so a 4.0 rating steps it down to d10.
        assert_eq!(rated.die_after, Some(10));
        assert_eq!(rated.thread.issues_remaining, 1);
        // Reordering other series must not gate this rating: the exact offered
        // issue still rates, and its own high rating still promotes it to the
        // front of the queue the reader built.
        assert_eq!(
            queue_positions(&client, &[10, 20, 30, 40]).await,
            vec![1, 3, 2, 4]
        );
    }

    #[tokio::test]
    async fn roll_offer_rating_correction_creates_no_new_read() {
        let Some((mut client, _db_guard)) = roll_offer_fixture().await else {
            return;
        };
        let user = AuthenticatedUser::for_test(1);

        let tx = client.transaction().await.unwrap();
        let first = persist(
            &tx,
            user,
            101,
            &roll_offer(Some(4.5), "roll-offer-correct-01"),
        )
        .await
        .unwrap();
        tx.commit().await.unwrap();
        assert!(first.read_event_created);

        // Correcting the rating of an already-read issue creates correction
        // history, not a second read, and it still carries the Roll completion
        // effects the original rating carried.
        let tx = client.transaction().await.unwrap();
        let corrected = persist(
            &tx,
            user,
            101,
            &roll_offer(Some(2.0), "roll-offer-correct-02"),
        )
        .await
        .unwrap();
        tx.commit().await.unwrap();

        assert!(!corrected.read_event_created);
        assert!(corrected.rating_event_created);
        assert_eq!(corrected.final_rating, Some(2.0));
        assert_eq!(corrected.issue.rating, Some(2.0));
        assert_eq!(corrected.issue.status, "read");
        // The ladder stepped up from the corrected low rating (d6 to d8).
        assert_eq!(corrected.die_after, Some(8));
        assert_eq!(current_die(&client, 1).await, 8);
        // The already-read issue was never re-read, so the frontier did not
        // advance again and the series keeps its single remaining issue.
        assert_eq!(corrected.thread.issues_remaining, 1);
        assert_eq!(corrected.thread.next_unread_issue_id, Some(102));
        // The correction is a low rating on a series with unread issues, so it
        // seats the series beyond the die-sized roll pool instead of promoting
        // it: d8 leaves only three rollable series, so the series goes last.
        assert_eq!(
            queue_positions(&client, &[10, 20, 30, 40]).await,
            vec![4, 1, 2, 3]
        );
        // One dice event and one issue event per rating, and no repeated
        // read event for the same issue.
        let counts = client
            .query_one(
                "SELECT
                     (SELECT COUNT(*) FROM events WHERE user_id=1 AND type='rate'),
                     (SELECT COUNT(*) FROM events WHERE user_id=1
                        AND issue_id=101 AND context->>'issue_command_key'
                            LIKE 'roll-offer-correct-%')",
                &[],
            )
            .await
            .unwrap();
        // The seeded die outcome, then two dice events and two issue events.
        assert_eq!(counts.get::<_, i64>(0), 5);
        assert_eq!(counts.get::<_, i64>(1), 2);
    }

    #[tokio::test]
    async fn roll_offer_rating_retires_a_thread_only_pending_pick() {
        let Some((mut client, _db_guard)) = roll_offer_fixture().await else {
            return;
        };
        // A thread-only pending pick (an unsnooze restore) pins a series
        // without pinning its issue. Its successful completion must retire
        // that pick for every event-derived reader (#3230).
        client
            .execute(
                "INSERT INTO events (user_id, type, timestamp, thread_id, die, die_after)
                 VALUES (1, 'unsnooze', NOW(), 10, 6, 6)",
                &[],
            )
            .await
            .unwrap();
        let tx = client.transaction().await.unwrap();
        let rated = persist(
            &tx,
            AuthenticatedUser::for_test(1),
            101,
            &roll_offer(Some(4.0), "roll-offer-manual-pending-1"),
        )
        .await
        .unwrap();
        tx.commit().await.unwrap();
        assert!(rated.read_event_created);
        let tx = client.transaction().await.unwrap();
        let pending =
            crate::reading_session_write::event_pending_offer(&tx, AuthenticatedUser::for_test(1))
                .await
                .unwrap();
        tx.rollback().await.unwrap();
        assert_eq!(pending, None);
    }

    #[test]
    fn validates_source_and_roll_offer_rating_requirement() {
        assert!(validate(&roll_offer(Some(4.0), "roll-offer-valid-01")).is_ok());
        let no_rating = roll_offer(None, "roll-offer-norating1");
        assert!(validate(&no_rating).is_err());
        let mut bad = roll_offer(Some(4.0), "roll-offer-unknown-01");
        bad.source = Some("scheduled".into());
        assert!(validate(&bad).is_err());
        let mut direct = request(Some("read"), Some(4.0));
        direct.source = Some(DIRECT_SOURCE.into());
        assert!(validate(&direct).is_ok());
    }

    #[test]
    fn checked_in_openapi_contract_is_current() {
        let generated = IssueApi::openapi()
            .to_pretty_json()
            .expect("serializable OpenAPI document");
        let checked_in = include_str!("../../../native/contracts/issue-v2.openapi.json");
        assert_eq!(
            checked_in.trim_end(),
            generated.trim_end(),
            "Regenerate native/contracts/issue-v2.openapi.json with \
             cargo run --example issue_openapi"
        );
    }

    #[test]
    fn generated_openapi_declares_both_owner_scoped_issue_operations() {
        let document =
            serde_json::to_value(IssueApi::openapi()).expect("serializable OpenAPI document");
        let patch = &document["paths"]["/api/v2/issues/{issue_id}"]["patch"];
        assert_eq!(patch["security"][0]["HTTPBearer"], serde_json::json!([]));
        assert_eq!(
            patch["requestBody"]["content"]["application/json"]["schema"]["$ref"],
            serde_json::json!("#/components/schemas/IssueReadRateRequest")
        );
        let cards = &document["paths"]["/api/v2/issues/cards"]["post"];
        assert_eq!(cards["security"][0]["HTTPBearer"], serde_json::json!([]));
        assert_eq!(
            cards["requestBody"]["content"]["application/json"]["schema"]["$ref"],
            serde_json::json!("#/components/schemas/IssueCardsRequest")
        );
        assert_eq!(
            document["components"]["securitySchemes"]["HTTPBearer"]["scheme"],
            serde_json::json!("bearer")
        );
    }

    #[test]
    fn display_issue_number_includes_distinct_alias() {
        assert_eq!(display_issue_number("3", Some("100")), "3 (100)");
        assert_eq!(display_issue_number("3", Some(" 100 ")), "3 (100)");
        assert_eq!(display_issue_number("3", Some("3")), "3");
        assert_eq!(display_issue_number("3", Some(" 3 ")), "3");
        assert_eq!(display_issue_number("3", None), "3");
        assert_eq!(display_issue_number("3", Some("")), "3");
    }

    #[test]
    fn validate_accepts_alias_only_update() {
        let mut req = request(None, None);
        req.issue_number_alias = Some(Some("100".into()));
        assert!(validate(&req).is_ok());
        req.issue_number_alias = Some(Some("   ".into()));
        assert!(validate(&req).is_ok());
        req.issue_number_alias = Some(None);
        assert!(validate(&req).is_ok());
    }

    #[test]
    fn validate_rejects_long_alias() {
        let mut req = request(None, None);
        req.issue_number_alias = Some(Some("x".repeat(51)));
        let err = validate(&req).unwrap_err();
        assert_eq!(err.status(), StatusCode::UNPROCESSABLE_ENTITY);
    }

    /// #6039 / A11/A26: a transaction that fails before commit must leave no
    /// effect, and a retry with the same idempotency key must produce exactly
    /// one rating/read event, undo snapshot and Roll effect — never a replay
    /// of an uncertain or rolled-back commit.
    #[tokio::test]
    async fn rollback_before_commit_then_replay_has_exactly_one_effect() {
        let Some((mut client, _db_guard)) = roll_offer_fixture().await else {
            return;
        };
        let user = AuthenticatedUser::for_test(1);
        let request = roll_offer(Some(4.5), "db-resilience-rollback-001");
        {
            let tx = client.transaction().await.unwrap();
            let first = persist(&tx, user, 101, &request).await.unwrap();
            assert!(!first.replayed);
            // Simulate a failed/abandoned commit: dropping the transaction
            // rolls it back, so no mutation is visible.
            drop(tx);
        }
        let before: i64 = client
            .query_one(
                "SELECT COUNT(*) FROM events WHERE context->>'issue_command_key' = $1",
                &[&"db-resilience-rollback-001"],
            )
            .await
            .unwrap()
            .get(0);
        assert_eq!(before, 0, "an uncommitted transaction left no event");

        let tx = client.transaction().await.unwrap();
        let replay = persist(&tx, user, 101, &request).await.unwrap();
        tx.commit().await.unwrap();
        assert!(!replay.replayed, "the rolled-back attempt left no receipt");
        let after: i64 = client
            .query_one(
                "SELECT COUNT(*) FROM events WHERE context->>'issue_command_key' = $1",
                &[&"db-resilience-rollback-001"],
            )
            .await
            .unwrap()
            .get(0);
        assert_eq!(after, 1, "exactly one logical rating/read event");
        let snapshots: i64 = client
            .query_one("SELECT COUNT(*) FROM snapshots WHERE user_id = 1", &[])
            .await
            .unwrap()
            .get(0);
        assert_eq!(snapshots, 1, "exactly one undo point");
        assert_eq!(current_die(&client, 1).await, 6);
    }

    /// #6039 / A24: the exact production symptom — the first pool acquisition
    /// times out and the next succeeds — must return success in the *original*
    /// authenticated PATCH, with one logical read/rating and one undo point.
    /// A stale probe is recovered in the same checkout. Faults are injected at
    /// the shared `db::acquire`/`db::probe` seams, never by a parallel handler.
    #[tokio::test]
    async fn rating_recovers_from_transient_acquisition_in_the_original_request() {
        use crate::db::test_faults::{self, AcquireFault, ProbeFault};
        use axum::{body::Body, http::Request};
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;
        use tower::ServiceExt;

        let Some((client, _db_guard)) = roll_offer_fixture().await else {
            return;
        };
        let state = crate::test_support::test_state(4).await.unwrap();
        let app = crate::router(state);

        // Access claims for the fixture user; no refresh credential is touched.
        let now = jsonwebtoken::get_current_timestamp();
        let claims = serde_json::json!({
            "sub": "roll-reader",
            "jti": "db-resilience-rating-001",
            "type": "access",
            "iat": now,
            "exp": now + 3600,
            "pc": 0,
        });
        let token = jsonwebtoken::encode(
            &jsonwebtoken::Header::default(),
            &claims,
            &jsonwebtoken::EncodingKey::from_secret(
                crate::test_support::TEST_JWT_SECRET.as_bytes(),
            )
            .unwrap(),
        )
        .unwrap();

        let attempts = Arc::new(AtomicUsize::new(0));
        let response = test_faults::scope(
            // acquisition #1 (auth checkout) succeeds; the rating checkout's
            // first acquisition fails transiently as in the production 503.
            vec![None, Some(AcquireFault::Connect), None, None],
            // auth probe succeeds, the rating's first probe sees a stale socket.
            vec![None, Some(ProbeFault::Stale), None],
            attempts.clone(),
            app.oneshot(
                Request::builder()
                    .method("PATCH")
                    .uri("/api/v2/issues/101")
                    .header("content-type", "application/json")
                    .header("authorization", format!("Bearer {token}"))
                    .header("cookie", "csrf_token=db-resilience-csrf")
                    .header("x-csrf-token", "db-resilience-csrf")
                    .body(Body::from(
                        r#"{"status":"read","rating":4.5,"idempotency_key":"db-resilience-rating-001","source":"roll_offer"}"#,
                    ))
                    .unwrap(),
            ),
        )
        .await
        .unwrap();
        assert_eq!(
            response.status(),
            StatusCode::OK,
            "the original request must recover, not require a second click"
        );
        assert!(attempts.load(Ordering::SeqCst) >= 3);

        // Exactly one logical rating/read event and one undo snapshot; the
        // persisted rating, progress, die and queue effects are correct.
        let status: String = client
            .query_one("SELECT status FROM issues WHERE id = 101", &[])
            .await
            .unwrap()
            .get(0);
        assert_eq!(status, "read");
        let rating: Option<f64> = client
            .query_one(
                "SELECT rating FROM events WHERE user_id = 1 AND issue_id = 101 \
                 AND type = 'rate' AND rating IS NOT NULL ORDER BY id DESC LIMIT 1",
                &[],
            )
            .await
            .unwrap()
            .get(0);
        assert_eq!(rating, Some(4.5));
        let events: i64 = client
            .query_one(
                "SELECT COUNT(*) FROM events WHERE context->>'issue_command_key' = $1",
                &[&"db-resilience-rating-001"],
            )
            .await
            .unwrap()
            .get(0);
        assert_eq!(events, 1, "exactly one logical rating/read event");
        let snapshots: i64 = client
            .query_one("SELECT COUNT(*) FROM snapshots WHERE user_id = 1", &[])
            .await
            .unwrap()
            .get(0);
        assert_eq!(snapshots, 1, "exactly one undo point");
        let thread = client
            .query_one(
                "SELECT issues_remaining, next_unread_issue_id FROM threads WHERE id = 10",
                &[],
            )
            .await
            .unwrap();
        assert_eq!(thread.get::<_, i32>(0), 1);
        assert_eq!(thread.get::<_, Option<i32>>(1), Some(102));
        assert_eq!(current_die(&client, 1).await, 6);
    }

    #[tokio::test]
    async fn issue_command_queue_and_reading_session_dual_write_and_backfill() {
        let state = crate::test_support::test_state(2).await.expect("state");
        let _guard = crate::test_support::reset_for_test(&state).await;
        let url = crate::test_support::database_url().await;
        let (mut client, connection) = tokio_postgres::connect(&url, tokio_postgres::NoTls)
            .await
            .expect("connect");
        tokio::spawn(async move {
            let _ = connection.await;
        });
        client
            .batch_execute(
                r#"INSERT INTO users (id, username) VALUES (1, 'roll-reader'), (2, 'other-reader');
                   INSERT INTO threads
                       (id, user_id, title, status, issues_remaining,
                        reading_progress, queue_position, queue_position_is_manual,
                        is_blocked, total_issues)
                   VALUES
                       (10,1,'Offered run','active',2,'in_progress',1,false,false,2),
                       (20,1,'Second run','active',1,'in_progress',2,false,false,1);
                   INSERT INTO issues
                       (id, thread_id, issue_number, status, position, created_at)
                   VALUES
                       (101,10,'1','unread',1,now()),
                       (102,10,'2','unread',2,now()),
                       (201,20,'1','unread',1,now());
                   UPDATE threads SET next_unread_issue_id = CASE id WHEN 10 THEN 101 WHEN 20 THEN 201 END
                    WHERE id IN (10,20);
                   INSERT INTO events (user_id,type,rating,die_after) VALUES (1,'rate',4.5,8);
                   INSERT INTO events
                       (user_id,type,selected_thread_id,die,result,issue_id,issue_number,context)
                   VALUES (1,'roll',10,6,1,101,'1','{}'::json);"#,
            )
            .await
            .expect("seed");

        let user = AuthenticatedUser::for_test(1);
        let rate = roll_offer(Some(4.0), "dual-write-rate-001");
        let tx = client.transaction().await.expect("tx");
        persist(&tx, user, 101, &rate).await.expect("rate issue");
        tx.commit().await.expect("commit rate");

        let unread = IssueReadRateRequest {
            status: Some("unread".into()),
            rating: None,
            issue_number_alias: None,
            idempotency_key: "dual-write-unread-001".into(),
            source: None,
        };
        let tx = client.transaction().await.expect("tx2");
        persist(&tx, user, 101, &unread).await.expect("unread issue");
        tx.commit().await.expect("commit unread");

        let issue_row = client
            .query_one(
                "SELECT issue_command_key, event_source, context->>'issue_command_key', context->>'source'
                 FROM events
                 WHERE user_id = 1 AND issue_command_key = 'dual-write-rate-001'
                 ORDER BY id DESC LIMIT 1",
                &[],
            )
            .await
            .expect("issue row");
        assert_eq!(issue_row.get::<_, Option<String>>(0).as_deref(), Some("dual-write-rate-001"));
        assert_eq!(issue_row.get::<_, Option<String>>(1).as_deref(), Some("roll_offer"));
        assert_eq!(issue_row.get::<_, Option<String>>(2).as_deref(), Some("dual-write-rate-001"));
        assert_eq!(issue_row.get::<_, Option<String>>(3).as_deref(), Some("roll_offer"));

        let shuffle = crate::queue::create_queue_order(
            axum::extract::State(state.clone()),
            user,
            axum::Json(crate::queue::QueueOrderRequest {
                idempotency_key: Some("dual-write-shuffle-001".into()),
            }),
        )
        .await
        .expect("shuffle");
        assert_eq!(shuffle.0, axum::http::StatusCode::CREATED);
        let shuffle_row = client
            .query_one(
                "SELECT idempotency_key, context->>'idempotency_key', context->>'shuffled'
                 FROM events WHERE type='shuffle' AND idempotency_key = 'dual-write-shuffle-001'",
                &[],
            )
            .await
            .expect("shuffle row");
        assert_eq!(shuffle_row.get::<_, Option<String>>(0).as_deref(), Some("dual-write-shuffle-001"));
        assert_eq!(shuffle_row.get::<_, Option<String>>(1).as_deref(), Some("dual-write-shuffle-001"));
        assert!(shuffle_row.get::<_, Option<String>>(2).is_some());

        let replay = crate::queue::create_queue_order(
            axum::extract::State(state.clone()),
            user,
            axum::Json(crate::queue::QueueOrderRequest {
                idempotency_key: Some("dual-write-shuffle-001".into()),
            }),
        )
        .await
        .expect("shuffle replay");
        assert_eq!(replay.0, axum::http::StatusCode::OK);
        assert!(replay.1.replayed);

        let tx = client.transaction().await.expect("tx mode");
        let mode = crate::reading_mode::ReadingModeResponse {
            bandwidth: Some("light".into()),
            intent: Some("discover".into()),
            source: Some("roll_offer".into()),
            suggested: false,
        };
        crate::reading_session_write::persist_reading_mode(&tx, user, &mode)
            .await
            .expect("persist mode");
        tx.commit().await.expect("commit mode");
        let mode_row = client
            .query_one(
                "SELECT event_source, context->>'source'
                 FROM events WHERE user_id=1 AND type='reading_mode'
                 ORDER BY id DESC LIMIT 1",
                &[],
            )
            .await
            .expect("mode row");
        assert_eq!(mode_row.get::<_, Option<String>>(0).as_deref(), Some("roll_offer"));
        assert_eq!(mode_row.get::<_, Option<String>>(1).as_deref(), Some("roll_offer"));

        // Backfill fills pre-existing rows (JSON only).
        client
            .execute(
                "INSERT INTO events (user_id,type,timestamp,context)
                 VALUES (1,'issue_command',NOW(),$1::text::json)",
                &[&r#"{"issue_command_key":"backfill-issue-001","source":"direct"}"#],
            )
            .await
            .expect("insert legacy issue event");
        client
            .execute(
                "INSERT INTO events (user_id,type,timestamp,context)
                 VALUES (1,'shuffle',NOW(),$1::text::json)",
                &[&r#"{"idempotency_key":"backfill-shuffle-001","shuffled":2}"#],
            )
            .await
            .expect("insert legacy shuffle event");
        client
            .batch_execute(
                "UPDATE public.events SET issue_command_key = context->>'issue_command_key'
                 WHERE issue_command_key IS NULL AND context->>'issue_command_key' IS NOT NULL;
                 UPDATE public.events SET event_source = context->>'source'
                 WHERE event_source IS NULL AND context->>'source' IS NOT NULL;
                 UPDATE public.events SET idempotency_key = context->>'idempotency_key'
                 WHERE idempotency_key IS NULL AND context->>'idempotency_key' IS NOT NULL;",
            )
            .await
            .expect("backfill");
        let backfilled_issue = client
            .query_one(
                "SELECT issue_command_key, event_source FROM events
                 WHERE context->>'issue_command_key'='backfill-issue-001' ORDER BY id DESC LIMIT 1",
                &[],
            )
            .await
            .expect("backfilled issue");
        assert_eq!(backfilled_issue.get::<_, Option<String>>(0).as_deref(), Some("backfill-issue-001"));
        assert_eq!(backfilled_issue.get::<_, Option<String>>(1).as_deref(), Some("direct"));
        let backfilled_shuffle = client
            .query_one(
                "SELECT idempotency_key FROM events
                 WHERE context->>'idempotency_key'='backfill-shuffle-001' ORDER BY id DESC LIMIT 1",
                &[],
            )
            .await
            .expect("backfilled shuffle");
        assert_eq!(backfilled_shuffle.get::<_, Option<String>>(0).as_deref(), Some("backfill-shuffle-001"));

        // Shuffle dedup lookup returns identical result through the column for a backfilled row.
        let backfilled_replay = crate::queue::create_queue_order(
            axum::extract::State(state.clone()),
            user,
            axum::Json(crate::queue::QueueOrderRequest {
                idempotency_key: Some("backfill-shuffle-001".into()),
            }),
        )
        .await
        .expect("backfilled shuffle replay");
        assert_eq!(backfilled_replay.0, axum::http::StatusCode::OK);
        assert!(backfilled_replay.1.replayed);

        // Idempotency lookup returns identical result through the column (replay).
        let tx = client.transaction().await.expect("tx replay");
        let replay_issue = persist(
            &tx,
            user,
            101,
            &IssueReadRateRequest {
                status: Some("unread".into()),
                rating: None,
                issue_number_alias: None,
                idempotency_key: "dual-write-unread-001".into(),
                source: None,
            },
        )
        .await
        .expect("idempotent replay");
        assert!(replay_issue.replayed);
        tx.rollback().await.expect("rollback replay");

        // Source filter returns identical result through the column.
        let tx = client.transaction().await.expect("tx pending");
        tx.execute(
            "INSERT INTO events (user_id,type,timestamp,thread_id,issue_id,selected_thread_id,context,event_source)
             VALUES (1,'roll',NOW(),10,101,10,'{}'::json,'roll')",
            &[],
        )
        .await
        .expect("insert offer");
        let pending_before = crate::reading_session_write::event_pending_offer(&tx, user)
            .await
            .expect("pending before");
        assert_eq!(pending_before, Some((10, Some(101))));
        tx.execute(
            "INSERT INTO events (user_id,type,timestamp,thread_id,issue_id,context,event_source)
             VALUES (1,'rate',NOW(),10,101,$1::text::json,'roll_offer')",
            &[&r#"{"source":"roll_offer"}"#],
        )
        .await
        .expect("insert consuming event");
        let pending_after = crate::reading_session_write::event_pending_offer(&tx, user)
            .await
            .expect("pending after");
        assert_eq!(pending_after, None);
        tx.rollback().await.expect("rollback pending");
    }
}
