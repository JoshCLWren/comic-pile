//! Write-through projection for snooze and unsnooze (#7513).
//!
//! A successful snooze (a Roll Again that names its offer) or unsnooze returns
//! the Roll resources it changed: the die state, the eligible pool, its pool
//! version and the snooze list the pool was built from. The browser writes
//! them into its cache and skips the follow-up reads. The projection uses the
//! same code as `GET /api/v2/roll/die-state` and
//! `GET /api/v2/roll/eligible-issue-ids`, so it cannot drift from a fresh read.
use crate::{
    auth::VerifiedAccessClaims,
    db,
    roll_resources::{
        mutation_projection::{die_projection, eligible_from_snapshot, eligible_projection}, pool_version::roll_pool_version,
        RollDieStateResponse, RollEligibleIssueIdsResponse,
    },
    ApiError, AppState,
};
use serde::Serialize;
use std::collections::HashSet;

/// Roll resources a snooze or unsnooze changed. All fields are absent when the
/// write was a replay, the projection failed, or a newer write changed the
/// pool first. The browser then refreshes with the existing reads.
#[derive(Debug, Default, Serialize, utoipa::ToSchema)]
pub struct RollWriteThrough {
    /// Die state after the write, as `GET /api/v2/roll/die-state` returns it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub die_state: Option<RollDieStateResponse>,
    /// Eligible pool after the write, as `GET /api/v2/roll/eligible-issue-ids`
    /// returns it for `snoozed_thread_ids`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub eligible_issue_ids: Option<RollEligibleIssueIdsResponse>,
    /// Pool version that the write committed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pool_version: Option<i64>,
    /// Browser snooze list the pool was built from, sorted.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub snoozed_thread_ids: Option<Vec<i32>>,
}

/// Read the reader's pool version before the write reads its snapshot, when
/// the write may return a write-through.
pub(super) async fn version_before(
    tx: &impl deadpool_postgres::GenericClient,
    user_id: i32,
    wanted: bool,
) -> Result<Option<i64>, ApiError> {
    if !wanted {
        return Ok(None);
    }
    roll_pool_version(tx, user_id).await.map(Some)
}

/// The pool version the write commits, when nothing else changed the pool
/// after `before` was read. Every writer of a table the pool reads bumps the
/// version once for each transaction, so the version is `before` plus this
/// transaction's own bump only when the snapshot is still current. Otherwise
/// the write-through is skipped and the browser reads the pool again.
pub(super) async fn committed_version(
    tx: &impl deadpool_postgres::GenericClient,
    user_id: i32,
    before: Option<i64>,
) -> Result<Option<i64>, ApiError> {
    let Some(before) = before else {
        return Ok(None);
    };
    // `bump_roll_pool_version` records each reader it bumped in this
    // transaction as `,<id>,` in a transaction-local setting.
    let row = tx
        .query_one(
            "SELECT coalesce(current_setting('comicpile.roll_pool_bumped', true), '')",
            &[],
        )
        .await
        .map_err(db::query_error)?;
    let seen: String = row.try_get(0).map_err(db::query_error)?;
    let bumped = seen.contains(&format!(",{user_id},"));
    let after = roll_pool_version(tx, user_id).await?;
    Ok((after == before + i64::from(bumped)).then_some(after))
}

/// Build the pool an unsnooze leaves from the snapshot it already holds, as
/// the offer does for a snooze, so the response adds no snapshot load (#7814).
pub(super) async fn pool_in(
    tx: &tokio_postgres::Transaction<'_>,
    user_id: i32,
    validated: &crate::reading_constraints::ValidatedReadingInputs,
    snoozed: &HashSet<i32>,
    die: i32,
    version: i64,
) -> Result<RollEligibleIssueIdsResponse, ApiError> {
    let candidates = validated
        .eligible_frontiers()
        .map_err(|_| ApiError::Internal("Invalid reading constraints".to_string()))?;
    let pool = crate::roll_pool::offer_frontiers(&candidates, snoozed, die);
    let mut phases = super::timing::Phases::default();
    let targets = super::special_faces::targets_in(tx.client(), user_id, &pool, die, &mut phases).await?;
    Ok(eligible_from_snapshot(validated, &candidates, pool, die, targets, version))
}

/// Attach the die state to the pool the write built in its transaction. Call
/// it after the write connection is released. The write has committed, so a
/// failed or outdated die read returns an empty value and never fails the
/// request.
pub(super) async fn project(
    state: &AppState,
    claims: &VerifiedAccessClaims,
    snoozed: HashSet<i32>,
    pool: Option<RollEligibleIssueIdsResponse>,
) -> RollWriteThrough {
    let Some(pool) = pool else {
        return RollWriteThrough::default();
    };
    match die_projection(state, claims).await {
        Ok(die) if die.die == pool.die => {
            let mut snoozed_thread_ids: Vec<i32> = snoozed.into_iter().collect();
            snoozed_thread_ids.sort_unstable();
            RollWriteThrough {
                pool_version: Some(pool.pool_version),
                die_state: Some(die),
                eligible_issue_ids: Some(pool),
                snoozed_thread_ids: Some(snoozed_thread_ids),
            }
        }
        Ok(_) => RollWriteThrough::default(),
        Err(error) => {
            tracing::warn!(?error, "Roll snooze write committed but die state unavailable");
            RollWriteThrough::default()
        }
    }
}

/// Read the Roll resources after a write that holds no pool snapshot of its
/// own, such as a queue move (#7514). It runs the same reads as the two GETs.
pub(crate) async fn read_after_commit(
    state: &AppState,
    claims: &VerifiedAccessClaims,
    snoozed: HashSet<i32>,
) -> RollWriteThrough {
    match eligible_projection(state, claims, &snoozed).await {
        Ok((pool, _etag)) => project(state, claims, snoozed, Some(pool)).await,
        Err(error) => {
            tracing::warn!(?error, "write committed but the Roll pool is unavailable");
            RollWriteThrough::default()
        }
    }
}

/// Snooze list after a snooze: the browser list plus the thread it passed.
pub(super) fn after_snooze(browser: &[i32], snoozed_thread_id: i32) -> HashSet<i32> {
    browser.iter().copied().chain([snoozed_thread_id]).collect()
}

/// Snooze list after an unsnooze: the browser list without the thread.
pub(super) fn after_unsnooze(
    browser: Option<&str>,
    thread_id: i32,
) -> Result<HashSet<i32>, ApiError> {
    let mut snoozed = crate::roll_resources::parse_snoozed(browser)?;
    snoozed.remove(&thread_id);
    Ok(snoozed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snooze_lists_add_or_remove_only_the_named_thread() {
        assert_eq!(after_snooze(&[4, 9, 4], 7), HashSet::from([4, 7, 9]));
        assert_eq!(after_unsnooze(Some("4,7,9"), 7).unwrap(), HashSet::from([4, 9]));
        assert_eq!(after_unsnooze(None, 7).unwrap(), HashSet::new());
    }

    #[test]
    fn an_empty_projection_serializes_no_fields() {
        let value = serde_json::to_value(RollWriteThrough::default()).unwrap();
        assert_eq!(value, serde_json::json!({}));
    }
}
