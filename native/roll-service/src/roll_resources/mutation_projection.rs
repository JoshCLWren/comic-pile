//! Shared authoritative Roll projections for reads and successful filter writes.
use super::*;
use std::collections::HashSet;

pub(crate) async fn eligible_projection(state: &AppState, claims: &VerifiedAccessClaims, snoozed: &HashSet<i32>) -> Result<(RollEligibleIssueIdsResponse, String), ApiError> {
    let payload = load_eligible_payload(state, claims).await?;
    let user_id = payload.user_id.ok_or_else(invalid_projection)?;
    let (Some(version), Some(as_of)) = (payload.pool_version, payload.as_of.as_deref()) else {
        return Err(invalid_projection());
    };
    let etag = pool_version::etag(version, as_of, snoozed);
    let inputs = option_inputs::compact::assemble_compact(payload.snapshot)?;
    let selection = select_pool(inputs, payload.die_after, snoozed)?;
    // Deep Cut (#6790) and Finish Him! (#6795) rank the same bounded pool the
    // offer will rank: each is one owner-scoped statement over at most `die`
    // threads, issued only when the die has a vacancy it could fill.
    //
    // A reader with special faces off (#7528, the default) gets no ranked
    // targets, so the face plan sends comic faces only, as the offer draws.
    let (pool, die) = (&selection.pool, selection.die);
    if !special_faces::enabled(state, user_id).await? {
        return Ok((eligible_response(selection, None, None, version), etag));
    }
    let deep_cut = crate::roll_faces::deep_cut::resolve(state, user_id, pool, die).await?;
    let finish_him =
        crate::roll_faces::finish_him::resolve(state, user_id, pool, die, deep_cut.is_some())
            .await?;
    Ok((eligible_response(selection, deep_cut, finish_him, version), etag))
}

pub(crate) async fn die_projection(state: &AppState, claims: &VerifiedAccessClaims) -> Result<RollDieStateResponse, ApiError> {
    die_response(load_die_payload(state, claims).await?)
}

/// [`die_projection`] on a connection the caller already holds, so a write
/// handler can project after its commit without a second pool checkout.
pub(crate) async fn die_projection_on(
    state: &AppState,
    claims: &VerifiedAccessClaims,
    connection: deadpool_postgres::Object,
) -> Result<RollDieStateResponse, ApiError> {
    die_response(load_die_payload_on(state, claims, connection).await?)
}

fn die_response(payload: DiePayload) -> Result<RollDieStateResponse, ApiError> {
    Ok(RollDieStateResponse {
        die: dice_state::projected_die(payload.die_after),
        ladder: dice_state::DICE_LADDER.to_vec(),
        default_die: dice_state::DEFAULT_DIE,
        last_roll: payload.last_roll.map(RollLastRoll::from),
    })
}

/// The eligible pool that a Roll write already holds (#7513). It composes the
/// `GET /api/v2/roll/eligible-issue-ids` body from the write's own snapshot,
/// candidates, bounded pool and ranked targets, so a write-through response
/// adds no second snapshot load (#7814).
pub(crate) fn eligible_from_snapshot(
    validated: &crate::reading_constraints::ValidatedReadingInputs,
    candidates: &[crate::reading_constraints::EligibleFrontier],
    pool: Vec<crate::reading_constraints::EligibleFrontier>,
    excluded: &HashSet<i32>,
    die: i32,
    targets: (Option<crate::roll_faces::ActionTarget>, Option<crate::roll_faces::ActionTarget>),
    pool_version: i64,
) -> RollEligibleIssueIdsResponse {
    let selection = EligibleSelection {
        die,
        pool,
        eligible_pool_size: crate::roll_pool::eligible_pool_size(candidates, excluded),
        pool_reason: crate::reading_constraints::pool_reason(validated.inputs(), candidates),
        graph_status: crate::reading_graph::ReadingGraphStatus::of(validated.inputs(), Some(validated)),
    };
    eligible_response(selection, targets.0, targets.1, pool_version)
}

/// Select the committed die's eligible identifiers.
///
/// Browser snoozes are excluded before the committed die limit, exactly as
/// [`crate::roll_pool::offer_frontiers`] does for `POST /api/v2/roll/offer`.
/// An unacted-on offer remains in the pool when eligible and in range: the
/// die step and exclusion a later Roll Again records are not previewed here.
fn select_pool(
    inputs: option_inputs::OptionInputs,
    die_after: Option<i32>,
    snoozed: &HashSet<i32>,
) -> Result<EligibleSelection, ApiError> {
    let validated = option_inputs::validated_contained(inputs)?;
    let candidates = validated.eligible_frontiers().map_err(|e| {
        tracing::debug!(
            error_kind = crate::error_kind(&e),
            "preserved underlying error before mapping"
        );
        ApiError::Internal("Invalid reading constraints".to_string())
    })?;
    let die = dice_state::projected_die(die_after);
    let eligible_pool_size = crate::roll_pool::eligible_pool_size(&candidates, snoozed);
    let pool = offer_frontiers(&candidates, snoozed, die);
    // A single reason, derived from the same validated inputs, keeps the
    // empty pool state truthful without re-materializing whole-library
    // diagnostics and without adding database work. It intentionally uses
    // `candidates` before the die bound and browser snoozes, so a pool that
    // is empty only because every face was snoozed still reports `ready`
    // and the frontend's snoozed copy owns the explanation.
    let pool_reason = crate::reading_constraints::pool_reason(validated.inputs(), &candidates);
    // The graph health rides the validator already run for the pool: a cycle
    // is reported even when unaffected series keep the die full, and the
    // frontend uses it to decide whether the audit-heavy diagnostic read is
    // needed. No second snapshot, evaluator run, or SQL round trip.
    let graph_status =
        crate::reading_graph::ReadingGraphStatus::of(validated.inputs(), Some(&validated));
    Ok(EligibleSelection {
        die,
        pool,
        eligible_pool_size,
        pool_reason,
        graph_status,
    })
}

/// The bounded pool, before ranked action targets are resolved for it.
struct EligibleSelection {
    die: i32,
    pool: Vec<crate::reading_constraints::EligibleFrontier>,
    eligible_pool_size: i32,
    pool_reason: crate::reading_constraints::PoolReason,
    graph_status: crate::reading_graph::ReadingGraphStatus,
}

/// Compose the response's face plan from the pool and its ranked targets.
fn eligible_response(
    selection: EligibleSelection,
    deep_cut: Option<crate::roll_faces::ActionTarget>,
    finish_him: Option<crate::roll_faces::ActionTarget>,
    pool_version: i64,
) -> RollEligibleIssueIdsResponse {
    let EligibleSelection {
        die,
        pool,
        eligible_pool_size,
        pool_reason,
        graph_status,
    } = selection;
    let plan = crate::roll_faces::plan::plan_pool(&pool, die, deep_cut, finish_him);
    RollEligibleIssueIdsResponse {
        die,
        issue_ids: pool.iter().map(|item| item.issue_id).collect(),
        thread_ids: pool.iter().map(|item| item.thread_id).collect(),
        eligible_pool_size,
        pool_reason,
        graph_status,
        face_plan: crate::roll_faces::plan::describe(&plan, die),
        pool_version,
    }
}

/// Select the pool without ranked actions (pure graph-health coverage).
#[cfg(test)]
pub(crate) fn select_eligible(
    inputs: option_inputs::OptionInputs,
    die_after: Option<i32>,
    snoozed: &HashSet<i32>,
) -> Result<RollEligibleIssueIdsResponse, ApiError> {
    Ok(eligible_response(
        select_pool(inputs, die_after, snoozed)?,
        None,
        None,
        0,
    ))
}
