//! The special faces switch on the Roll offer path (#7528).
//!
//! Deep Cut (#6790) and Finish Him! (#6795) rank only for a reader who turned
//! special faces on. Every other reader gets `None` for both targets, so the
//! plan that `draw_offer` passes to `roll_faces::plan::plan_pool` holds comic
//! and Roll Again faces only. The eligible face plan read applies the same rule
//! (`roll_resources::special_faces`), so the read and the offer agree.

use super::timing::{timed, Phase, Phases};
use crate::{reading_constraints::EligibleFrontier, roll_faces, ApiError};
use std::time::Instant;

/// The two ranked targets the offer draws on.
pub(super) type Targets = (
    Option<roll_faces::ActionTarget>,
    Option<roll_faces::ActionTarget>,
);

/// Rank the special faces inside the offer transaction, or skip both when the
/// reader keeps them off. Skipping also skips both ranking statements.
pub(super) async fn targets_in<C>(
    client: &C,
    user_id: i32,
    pool: &[EligibleFrontier],
    die: i32,
    phases: &mut Phases,
) -> Result<Targets, ApiError>
where
    C: tokio_postgres::GenericClient + Sync,
{
    if !crate::preferences::special_faces_enabled(client, user_id).await? {
        return Ok((None, None));
    }
    let deep_cut = timed!(
        phases,
        Phase::DeepCut,
        roll_faces::deep_cut::resolve_in(client, user_id, pool, die).await?
    );
    let finish_him = timed!(
        phases,
        Phase::FinishHim,
        roll_faces::finish_him::resolve_in(client, user_id, pool, die, deep_cut.is_some()).await?
    );
    Ok((deep_cut, finish_him))
}

#[cfg(test)]
#[path = "special_faces_tests.rs"]
mod tests;
