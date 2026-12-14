//! Deep Cut ranking for Roll special faces (#6790, part of #4405).
//!
//! Deep Cut is the comic on the die that the reader has waited longest to
//! return to. Owner contract (#4405, 2026-12-12): the oldest actual last-read
//! date wins, a never-started thread counts from when it entered the queue,
//! residual ties go to canonical face order, and nothing is guessed.
//!
//! - A started thread (at least one read, rollable issue) ranks by the newest
//!   `issues.read_at` among those reads. If any of its reads has no `read_at`,
//!   its real last read is unknown, so it is not a candidate.
//! - A never-started thread ranks by `threads.created_at`, which is set once
//!   when the thread is added to the library and queue and is never updated
//!   by status, exclusion, snooze, rating or Roll writes.
//! - `last_activity_at`, ratings, snoozes and publication dates never rank.
//!
//! Only the exact pairs already on the bounded die are compared, so canonical
//! eligibility, tags, holds, browser snoozes and replenishment all happened
//! upstream. The metadata is one owner-scoped, set-based statement over at most
//! `die` thread ids, shared by the eligible read and the offer.

use crate::reading_constraints::EligibleFrontier;
use crate::roll_faces::{ActionTarget, ComicPair};
use crate::{db, ApiError, AppState};

/// Reason shown for a started thread's Deep Cut face.
pub const REASON_OLDEST_LAST_READ: &str = "oldest last read";
/// Reason shown for a never-started thread's Deep Cut face.
pub const REASON_LONGEST_UNSTARTED: &str = "waiting longest to start";

/// Bounded, owner-scoped reading history for the threads on one die.
///
/// Times are microseconds since the Unix epoch so ranking stays integer-exact.
pub const HISTORY_SQL: &str = "SELECT t.id, \
        (extract(epoch FROM t.created_at) * 1000000)::bigint AS queued_at_us, \
        count(i.id)::bigint AS read_issues, \
        count(i.id) FILTER (WHERE i.read_at IS NULL)::bigint AS undated_reads, \
        (extract(epoch FROM max(i.read_at)) * 1000000)::bigint AS last_read_us \
     FROM threads t \
     LEFT JOIN issues i \
       ON i.thread_id = t.id AND i.status = 'read' AND i.merged_into_issue_id IS NULL \
     WHERE t.user_id = $1 AND t.id = ANY($2::int[]) \
     GROUP BY t.id, t.created_at";

/// Reading history of one thread on the die.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThreadHistory {
    pub thread_id: i32,
    /// When the thread entered the queue.
    pub queued_at_us: i64,
    /// Read, rollable issues.
    pub read_issues: i64,
    /// Read, rollable issues with no `read_at`.
    pub undated_reads: i64,
    /// Newest `read_at` among read, rollable issues.
    pub last_read_us: Option<i64>,
}

impl ThreadHistory {
    /// The timestamp this thread ranks by, or `None` when it is untrustworthy.
    fn rank_key(&self) -> Option<(i64, &'static str)> {
        if self.read_issues == 0 {
            return Some((self.queued_at_us, REASON_LONGEST_UNSTARTED));
        }
        if self.undated_reads > 0 {
            return None;
        }
        self.last_read_us
            .map(|last_read| (last_read, REASON_OLDEST_LAST_READ))
    }
}

/// Whether this die has a vacancy a Deep Cut could fill.
///
/// Fewer than two comics is Read Now or empty recovery, and a full die has no
/// vacancy, so neither needs the history statement.
pub fn needs_ranking(pool: &[EligibleFrontier], die: i32) -> bool {
    pool.len() >= 2 && pool.len() < die.max(0) as usize
}

/// Pick the Deep Cut target among the exact pairs on the die.
///
/// The oldest rank timestamp wins; equal timestamps keep canonical face order.
/// Threads without trustworthy history, or without a history row, never win.
pub fn rank(pool: &[EligibleFrontier], history: &[ThreadHistory]) -> Option<ActionTarget> {
    let mut best: Option<(i64, &'static str, &EligibleFrontier)> = None;
    for frontier in pool {
        let Some((key, reason)) = history
            .iter()
            .find(|row| row.thread_id == frontier.thread_id)
            .and_then(ThreadHistory::rank_key)
        else {
            continue;
        };
        // Strictly older only: an equal key keeps the earlier face.
        if best.is_none_or(|(best_key, _, _)| key < best_key) {
            best = Some((key, reason, frontier));
        }
    }
    best.map(|(_, reason, frontier)| ActionTarget {
        comic: ComicPair {
            thread_id: frontier.thread_id,
            issue_id: frontier.issue_id,
        },
        reason: Some(reason.to_string()),
    })
}

fn history_from_rows(rows: &[tokio_postgres::Row]) -> Result<Vec<ThreadHistory>, ApiError> {
    rows.iter()
        .map(|row| {
            Ok(ThreadHistory {
                thread_id: row.try_get(0).map_err(db::query_error)?,
                queued_at_us: row.try_get(1).map_err(db::query_error)?,
                read_issues: row.try_get(2).map_err(db::query_error)?,
                undated_reads: row.try_get(3).map_err(db::query_error)?,
                last_read_us: row.try_get(4).map_err(db::query_error)?,
            })
        })
        .collect()
}

fn thread_ids(pool: &[EligibleFrontier]) -> Vec<i32> {
    pool.iter().map(|frontier| frontier.thread_id).collect()
}

/// Resolve the Deep Cut target inside an open transaction (the offer path).
pub async fn resolve_in<C>(
    client: &C,
    user_id: i32,
    pool: &[EligibleFrontier],
    die: i32,
) -> Result<Option<ActionTarget>, ApiError>
where
    C: tokio_postgres::GenericClient + Sync,
{
    if !needs_ranking(pool, die) {
        return Ok(None);
    }
    let ids = thread_ids(pool);
    let rows = client
        .query(HISTORY_SQL, &[&user_id, &ids])
        .await
        .map_err(db::query_error)?;
    Ok(rank(pool, &history_from_rows(&rows)?))
}

/// Resolve the Deep Cut target on a pooled connection (the eligible read).
///
/// Mirrors `db::query_one_optional`: the request budget bounds the statement,
/// and a timed-out connection is discarded instead of recycled busy.
pub async fn resolve(
    state: &AppState,
    user_id: i32,
    pool: &[EligibleFrontier],
    die: i32,
) -> Result<Option<ActionTarget>, ApiError> {
    if !needs_ranking(pool, die) {
        return Ok(None);
    }
    let connection = db::checkout(state).await?;
    let ids = thread_ids(pool);
    let params: [&(dyn tokio_postgres::types::ToSql + Sync); 2] = [&user_id, &ids];
    let query = connection.query(HISTORY_SQL, &params);
    match tokio::time::timeout(db::db_budget(state), query).await {
        Err(_) => {
            drop(deadpool_postgres::Object::take(connection));
            Err(db::request_deadline_error())
        }
        Ok(rows) => Ok(rank(
            pool,
            &history_from_rows(&rows.map_err(db::query_error)?)?,
        )),
    }
}

#[cfg(test)]
#[path = "deep_cut_tests.rs"]
mod tests;
