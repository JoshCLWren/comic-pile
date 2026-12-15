//! Finish Him! ranking for Roll special faces (#6795, part of #4405).
//!
//! Finish Him! points at the comic on the die whose publishing run the reader
//! is closest to finishing. Only runs with trustworthy completion evidence
//! qualify; anything unknown keeps the existing Deep Cut / Roll Again faces.
//!
//! Evidence (owner decision recorded on #6795): the thread's owner marks the
//! run finished through the thread metadata correction surface
//! (`threads.publishing_run_complete`). No provider we ingest reports an ended
//! run, and completion is never inferred from counts, titles, dates or reading
//! status. A marked thread qualifies only when all of these hold:
//!
//! - `total_issues` is positive and equals its tracked, non-merged issue rows
//!   (consistent tracked coverage; manual-counter threads have no rows);
//! - at least one tracked issue is read (actual prior reading);
//! - at least one tracked issue is unread (positive remaining).
//!
//! Ranking: fewest unread remaining, then the highest read share of
//! `total_issues` (compared exactly), then canonical face order. There is no
//! threshold, and the target may be the same comic as Deep Cut.
//!
//! Only the exact pairs already on the bounded die are compared. The metadata
//! is one owner-scoped, set-based statement over at most `die` thread ids.

use crate::reading_constraints::EligibleFrontier;
use crate::roll_faces::{ActionTarget, ComicPair};
use crate::{db, ApiError, AppState};
use std::cmp::Ordering;

/// Bounded, owner-scoped completion metadata for the threads on one die.
///
/// Only threads the owner marked finished are returned, so an unmarked die
/// costs one index lookup per thread and no issue scan.
pub const RUN_SQL: &str = "SELECT t.id, t.total_issues, \
        count(i.id)::bigint AS tracked_issues, \
        count(i.id) FILTER (WHERE i.status = 'read')::bigint AS read_issues \
     FROM threads t \
     LEFT JOIN issues i \
       ON i.thread_id = t.id AND i.merged_into_issue_id IS NULL \
     WHERE t.user_id = $1 AND t.id = ANY($2::int[]) \
       AND t.publishing_run_complete \
     GROUP BY t.id, t.total_issues";

/// Completion metadata of one marked thread on the die.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThreadRun {
    pub thread_id: i32,
    /// The thread's issue total, when it has one.
    pub total_issues: Option<i32>,
    /// Tracked, non-merged issue rows.
    pub tracked_issues: i64,
    /// Tracked, non-merged issues the reader has read.
    pub read_issues: i64,
}

/// A qualifying run's rank inputs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Progress {
    remaining: i64,
    read: i64,
    total: i64,
}

impl Progress {
    /// Fewer remaining wins; then the higher read share; equal is a tie.
    fn beats(&self, other: &Progress) -> bool {
        match self.remaining.cmp(&other.remaining) {
            Ordering::Less => true,
            Ordering::Greater => false,
            // read / total > other.read / other.total, without division.
            Ordering::Equal => {
                i128::from(self.read) * i128::from(other.total)
                    > i128::from(other.read) * i128::from(self.total)
            }
        }
    }
}

impl ThreadRun {
    /// Rank inputs, or `None` when this run does not qualify.
    fn progress(&self) -> Option<Progress> {
        let total = i64::from(self.total_issues?);
        if total <= 0 || self.tracked_issues != total {
            return None;
        }
        let read = self.read_issues;
        let remaining = total - read;
        (read > 0 && remaining > 0).then_some(Progress {
            remaining,
            read,
            total,
        })
    }
}

/// Reader-facing reason for a run with `remaining` unread issues.
pub fn reason(remaining: i64) -> String {
    if remaining == 1 {
        "1 issue left".to_string()
    } else {
        format!("{remaining} issues left")
    }
}

/// Whether the plan could place a Finish Him! face.
///
/// Fewer than two comics or a full die has no vacancy. With exactly one
/// vacancy an available Deep Cut takes it, so the statement is skipped.
pub fn needs_ranking(pool: &[EligibleFrontier], die: i32, deep_cut_available: bool) -> bool {
    if pool.len() < 2 {
        return false;
    }
    let vacancies = (die.max(0) as usize).saturating_sub(pool.len());
    vacancies >= 2 || (vacancies == 1 && !deep_cut_available)
}

/// Pick the Finish Him! target among the exact pairs on the die.
///
/// Runs without a metadata row, or that do not qualify, never win. Ties keep
/// canonical face order.
pub fn rank(pool: &[EligibleFrontier], runs: &[ThreadRun]) -> Option<ActionTarget> {
    let mut best: Option<(Progress, &EligibleFrontier)> = None;
    for frontier in pool {
        let Some(progress) = runs
            .iter()
            .find(|run| run.thread_id == frontier.thread_id)
            .and_then(ThreadRun::progress)
        else {
            continue;
        };
        if best.is_none_or(|(best_progress, _)| progress.beats(&best_progress)) {
            best = Some((progress, frontier));
        }
    }
    best.map(|(progress, frontier)| ActionTarget {
        comic: ComicPair {
            thread_id: frontier.thread_id,
            issue_id: frontier.issue_id,
        },
        reason: Some(reason(progress.remaining)),
    })
}

fn runs_from_rows(rows: &[tokio_postgres::Row]) -> Result<Vec<ThreadRun>, ApiError> {
    rows.iter()
        .map(|row| {
            Ok(ThreadRun {
                thread_id: row.try_get(0).map_err(db::query_error)?,
                total_issues: row.try_get(1).map_err(db::query_error)?,
                tracked_issues: row.try_get(2).map_err(db::query_error)?,
                read_issues: row.try_get(3).map_err(db::query_error)?,
            })
        })
        .collect()
}

fn thread_ids(pool: &[EligibleFrontier]) -> Vec<i32> {
    pool.iter().map(|frontier| frontier.thread_id).collect()
}

/// Resolve the Finish Him! target inside an open transaction (the offer path).
pub async fn resolve_in<C>(
    client: &C,
    user_id: i32,
    pool: &[EligibleFrontier],
    die: i32,
    deep_cut_available: bool,
) -> Result<Option<ActionTarget>, ApiError>
where
    C: tokio_postgres::GenericClient + Sync,
{
    if !needs_ranking(pool, die, deep_cut_available) {
        return Ok(None);
    }
    let ids = thread_ids(pool);
    let rows = client
        .query(RUN_SQL, &[&user_id, &ids])
        .await
        .map_err(db::query_error)?;
    Ok(rank(pool, &runs_from_rows(&rows)?))
}

/// Resolve the Finish Him! target on a pooled connection (the eligible read).
///
/// Mirrors [`crate::roll_faces::deep_cut::resolve`]: the request budget bounds
/// the statement, and a timed-out connection is discarded.
pub async fn resolve(
    state: &AppState,
    user_id: i32,
    pool: &[EligibleFrontier],
    die: i32,
    deep_cut_available: bool,
) -> Result<Option<ActionTarget>, ApiError> {
    if !needs_ranking(pool, die, deep_cut_available) {
        return Ok(None);
    }
    let connection = db::checkout(state).await?;
    let ids = thread_ids(pool);
    let params: [&(dyn tokio_postgres::types::ToSql + Sync); 2] = [&user_id, &ids];
    let query = connection.query(RUN_SQL, &params);
    match tokio::time::timeout(db::db_budget(state), query).await {
        Err(_) => {
            drop(deadpool_postgres::Object::take(connection));
            Err(db::request_deadline_error())
        }
        Ok(rows) => Ok(rank(
            pool,
            &runs_from_rows(&rows.map_err(db::query_error)?)?,
        )),
    }
}

#[cfg(test)]
#[path = "finish_him_tests.rs"]
mod tests;
