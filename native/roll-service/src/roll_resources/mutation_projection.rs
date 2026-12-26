//! Shared authoritative Roll projections for reads and successful filter writes.
use super::*;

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
    die: i32,
    targets: (Option<crate::roll_faces::ActionTarget>, Option<crate::roll_faces::ActionTarget>),
    pool_version: i64,
) -> RollEligibleIssueIdsResponse {
    let selection = EligibleSelection {
        die,
        pool,
        pool_reason: crate::reading_constraints::pool_reason(validated.inputs(), candidates),
        graph_status: crate::reading_graph::ReadingGraphStatus::of(validated.inputs(), Some(validated)),
    };
    eligible_response(selection, targets.0, targets.1, pool_version)
}
