//! Rating-time bounded reading-graph refresh (#8382, part of #7614/#7616).
//!
//! A rating PATCH used to materialize the reader's whole library twice: once
//! for the below-threshold Roll placement and once for the derived
//! `threads.is_blocked` refresh. This module replaces that with one scoped
//! statement per rating:
//!
//! * A server-side proof rejects the shapes whose exact refresh stays with the
//!   canonical whole-graph blocking statement (`blocked_state`): collection
//!   exclusions, removed threads, hold gates, overlap decisions, dangling
//!   entries, any enforced edge pointing backward in the reader's
//!   `(queue_position, position, id)` order (which is what lets a cycle form),
//!   and any collection over the scoped cap. With no cycle possible, the
//!   canonical validator never reports one and no flag needs cyclic containment.
//! * The affected set is the changed thread plus the series a changed issue can
//!   actually flip: a strict-list entry whose every other earlier entry is
//!   already read (the one series whose live blockers the change can release or
//!   add), and the enforced-prerequisite targets sourced at the changed issue.
//! * The subgraph is the transitive incoming closure of those seeds over the
//!   same enforced edges, plus every entry of the affected lists, so every issue
//!   that can block an affected frontier is present with its status. The payload reuses the compact snapshot wire
//!   (#7785), so the one canonical assembler/validator/evaluator decides the
//!   flags; this module only projects the affected threads' answer and writes
//!   the flips. Threads outside the affected set provably keep their stored
//!   flag: only the changed issue's incompleteness and frontier moved, and a
//!   flag can change only for a series whose frontier is an edge target of it.
//!
//! The queue-move capture helpers here mirror `queue::move_to_rank` /
//! `move_to_back` row-for-row but return the pre-action position of every row
//! the move actually changed, so the undo delta never re-reads the whole queue.

use crate::{
    auth::AuthenticatedUser,
    blocked_state::{self, BlockedFlagFlip},
    db,
    option_inputs::compact,
    request_phase::{evaluated, timed, Phase},
    ApiError,
};
use serde::Deserialize;
use tokio_postgres::Transaction;

/// Hard cap on the scoped subgraph's threads/issues/entries. Beyond it the
/// canonical whole-graph statement owns the refresh (its counts reject an
/// over-cap library exactly as before); the scoped walk never guesses.
const SCOPED_THREAD_CAP: i64 = 2_048;
const SCOPED_ISSUE_CAP: i64 = 8_192;
const SCOPED_ENTRY_CAP: i64 = 32_768;
const SCOPED_LIST_CAP: i64 = 8_192;

/// The flip rows of one rating's blocked refresh: every `is_blocked` the
/// action changed, with the stored pre-action value the undo delta records.
pub(crate) struct RatingBlockedRefresh {
    pub blocked_flips: Vec<BlockedFlagFlip>,
}

/// One affected thread's pre-action flag row: id, stored flag, current status.
#[derive(Debug, Deserialize)]
struct AffectedFlagRow(i32, bool, String);

/// The scoped statement's payload. `snapshot` reuses the compact wire so the
/// canonical assembler decodes it. A rejected shape returns SQL NULL instead.
#[derive(Debug, Deserialize)]
struct ScopedPayload {
    snapshot: compact::CompactSnapshot,
    affected_flags: Vec<AffectedFlagRow>,
}

/// Refresh the derived blocked flags for one rating of `changed_issue_id`,
/// bounded to the affected frontier (#8382). Returns the flips for the undo
/// delta. Falls back to the canonical whole-graph refresh for any shape the
/// scoped proof rejects, so behavior is never narrowed.
pub(crate) async fn refresh_blocked_for_rating(
    tx: &Transaction<'_>,
    user: AuthenticatedUser,
    changed_issue_id: i32,
) -> Result<RatingBlockedRefresh, ApiError> {
    let row = timed(
        Phase::Snapshot,
        tx.query_one(scoped_statement(), &[&changed_issue_id, &user.id()]),
    )
    .await
    .map_err(db::query_error)?;
    // The proof rejected this reader's graph shape: the canonical whole-graph
    // statement keeps its exact behavior. The NULL marker carries no snapshot,
    // so it is not counted as a snapshot load; the fallback's own read is.
    if row
        .try_get::<_, Option<&str>>(0)
        .map_err(db::query_error)?
        .is_none()
    {
        let blocked_flips = blocked_state::refresh_blocked_threads_tracking(tx, user.id()).await?;
        return Ok(RatingBlockedRefresh { blocked_flips });
    }
    let encoded = db::snapshot_cost::read_projection(&row)?;
    let payload: ScopedPayload = serde_json::from_str(&encoded).map_err(|error| {
        tracing::error!(%error, "Invalid rating frontier projection");
        ApiError::Internal(format!("Invalid rating frontier projection: {error}"))
    })?;
    let inputs = compact::assemble_compact(payload.snapshot)?;
    let validated = evaluated(|| blocked_state::validate_blocking_inputs(inputs))?;
    let blocked = evaluated(|| blocked_state::blocked_thread_ids(&validated))?;
    let blocked: std::collections::HashSet<i32> = blocked.into_iter().collect();
    // The canonical answer for an affected thread is `active AND in the
    // evaluator's blocked set`; a flip is recorded with the stored pre value,
    // which is exactly what the undo delta restores.
    let flips: Vec<BlockedFlagFlip> = payload
        .affected_flags
        .iter()
        .filter(|row| (row.2 == "active" && blocked.contains(&row.0)) != row.1)
        .map(|row| (row.0, row.1))
        .collect();
    write_blocked_flips(tx, user.id(), &flips).await?;
    Ok(RatingBlockedRefresh { blocked_flips: flips })
}

/// Write exactly the flips the scoped projection computed. Each flip carries
/// the stored pre-action flag, so the new value is its negation. Only affected
/// threads are touched; every other stored flag is left as-is because the
/// affected-set proof shows it cannot have changed.
async fn write_blocked_flips(
    tx: &Transaction<'_>,
    user_id: i32,
    flips: &[BlockedFlagFlip],
) -> Result<(), ApiError> {
    if flips.is_empty() {
        return Ok(());
    }
    let ids: Vec<i32> = flips.iter().map(|(id, _)| *id).collect();
    let flags: Vec<bool> = flips.iter().map(|(_, previous)| !previous).collect();
    tx.execute(
        "UPDATE threads t
         SET is_blocked = c.flag
         FROM (SELECT unnest($2::int[]) AS id, unnest($3::bool[]) AS flag) c
         WHERE t.id = c.id AND t.user_id = $1
           AND t.is_blocked IS DISTINCT FROM c.flag",
        &[&user_id, &ids, &flags],
    )
    .await
    .map_err(db::query_error)?;
    Ok(())
}

/// Mirror of `queue::move_to_rank` that returns the pre-action `queue_position`
/// of every row the move actually changed, as `(thread_id, pre_position)`.
pub(crate) async fn move_to_rank_capturing(
    tx: &Transaction<'_>,
    user_id: i32,
    thread_id: i32,
    raw_rank: i32,
) -> Result<Vec<(i32, i32)>, ApiError> {
    tx.query(
        "WITH ranked AS ( \
             SELECT id, queue_position, row_number() OVER (ORDER BY queue_position, id) AS seq \
             FROM threads \
             WHERE user_id = $1::int AND status = 'active' AND queue_position >= 1 \
         ), \
         target AS (SELECT seq, queue_position FROM ranked WHERE id = $2::int), \
         moved AS ( \
             SELECT ranked.id, ranked.queue_position AS old_position, \
                    CASE \
                        WHEN ranked.id = $2::int THEN $3::int \
                        WHEN target.seq < $3::int THEN \
                            CASE WHEN ranked.seq > target.seq AND ranked.seq <= $3::int \
                                 THEN ranked.seq - 1 ELSE ranked.seq END \
                        ELSE \
                            CASE WHEN ranked.seq >= $3::int AND ranked.seq < target.seq \
                                 THEN ranked.seq + 1 ELSE ranked.seq END \
                    END AS new_position \
             FROM ranked CROSS JOIN target \
         ), \
         upd AS ( \
             UPDATE threads AS t SET queue_position = moved.new_position \
             FROM moved WHERE t.id = moved.id \
             RETURNING t.id, t.queue_position AS new_position \
         ) \
         SELECT moved.id, moved.old_position \
         FROM upd JOIN moved ON moved.id = upd.id \
         WHERE upd.new_position <> moved.old_position",
        &[&user_id, &thread_id, &raw_rank],
    )
    .await
    .map_err(db::query_error)
    .map(|rows| rows.iter().map(|row| (row.get(0), row.get(1))).collect())
}

/// Mirror of `queue::move_to_back` with the same pre-position capture.
pub(crate) async fn move_to_back_capturing(
    tx: &Transaction<'_>,
    user_id: i32,
    thread_id: i32,
) -> Result<Vec<(i32, i32)>, ApiError> {
    tx.query(
        "WITH ranked AS ( \
             SELECT id, queue_position, row_number() OVER (ORDER BY queue_position, id) AS seq \
             FROM threads \
             WHERE user_id = $1::int AND queue_position >= 1 \
               AND (status = 'active' OR id = $2::int) \
         ), \
         target AS (SELECT seq FROM ranked WHERE id = $2::int), \
         bounds AS (SELECT count(*)::int AS total FROM ranked), \
         moved AS ( \
             SELECT ranked.id, ranked.queue_position AS old_position, \
                    CASE \
                        WHEN ranked.id = $2::int THEN bounds.total \
                        WHEN ranked.seq > target.seq THEN ranked.seq - 1 \
                        ELSE ranked.seq END AS new_position \
             FROM ranked, target, bounds \
         ), \
         upd AS ( \
             UPDATE threads AS t SET queue_position = moved.new_position \
             FROM moved WHERE t.id = moved.id \
             RETURNING t.id, t.queue_position AS new_position \
         ) \
         SELECT moved.id, moved.old_position \
         FROM upd JOIN moved ON moved.id = upd.id \
         WHERE upd.new_position <> moved.old_position",
        &[&user_id, &thread_id],
    )
    .await
    .map_err(db::query_error)
    .map(|rows| rows.iter().map(|row| (row.get(0), row.get(1))).collect())
}

fn scoped_statement() -> &'static str {
    static SQL: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    SQL.get_or_init(|| {
        format!(
            r#"WITH RECURSIVE me AS (SELECT $2::int AS user_id),
changed AS MATERIALIZED (
    SELECT i.id AS issue_id, i.thread_id
    FROM issues i JOIN threads t ON t.id = i.thread_id
    WHERE i.id = $1 AND t.user_id = (SELECT user_id FROM me)
),
-- Fallback triggers: every shape whose exact refresh stays with the canonical
-- whole-graph blocking statement. No collection exclusions, removed threads,
-- hold gates, overlap decisions or dangling entries, and no enforced edge
-- pointing backward in (queue_position, position, id) order: a backward edge
-- is the only way these series-order edges can close a cycle, and with none
-- the canonical validator never reports one.
fallback_probe AS MATERIALIZED (
    SELECT (
        EXISTS (SELECT 1 FROM collection_exclusions WHERE user_id = (SELECT user_id FROM me))
        OR EXISTS (SELECT 1 FROM threads WHERE user_id = (SELECT user_id FROM me) AND status = 'excluded')
        OR EXISTS (SELECT 1 FROM custom_cbl_entries e JOIN custom_cbl_lists l ON l.id = e.list_id
                   WHERE l.user_id = (SELECT user_id FROM me) AND e.gate = 'hold')
        OR EXISTS (SELECT 1 FROM custom_cbl_overlap_decisions d JOIN custom_cbl_lists l ON l.id = d.list_id
                   WHERE l.user_id = (SELECT user_id FROM me))
        OR EXISTS (SELECT 1 FROM custom_cbl_entries e
                   JOIN custom_cbl_lists l ON l.id = e.list_id AND l.user_id = (SELECT user_id FROM me)
                   WHERE NOT EXISTS (SELECT 1 FROM issues i WHERE i.id = e.issue_id
                                     AND i.merged_into_issue_id IS NULL))
        OR EXISTS (
            SELECT 1 FROM custom_cbl_lists l
            JOIN LATERAL (
                SELECT e.issue_id, e.position, e.id,
                       lag(e.issue_id) OVER w AS prev_issue
                FROM custom_cbl_entries e
                WHERE e.list_id = l.id AND e.skipped = false
                WINDOW w AS (ORDER BY e.position, e.id)
            ) x ON x.prev_issue IS NOT NULL
            JOIN issues si ON si.id = x.prev_issue
            JOIN threads st ON st.id = si.thread_id
            JOIN issues ti ON ti.id = x.issue_id
            JOIN threads tt ON tt.id = ti.thread_id
            WHERE l.user_id = (SELECT user_id FROM me) AND l.mode = 'strict'
              AND (st.queue_position, si.position, si.id) >= (tt.queue_position, ti.position, ti.id)
        )
        OR EXISTS (
            SELECT 1 FROM custom_cbl_entries e
            JOIN custom_cbl_lists l ON l.id = e.list_id AND l.user_id = (SELECT user_id FROM me)
            JOIN LATERAL (
                SELECT e2.issue_id, e2.position, e2.id
                FROM custom_cbl_entries e2
                WHERE e2.list_id = e.list_id AND e2.skipped = false
                  AND (e2.position, e2.id) < (e.position, e.id)
                ORDER BY e2.position DESC, e2.id DESC
                LIMIT 1
            ) prev ON true
            JOIN issues si ON si.id = prev.issue_id
            JOIN threads st ON st.id = si.thread_id
            JOIN issues ti ON ti.id = e.issue_id
            JOIN threads tt ON tt.id = ti.thread_id
            WHERE e.gate = 'after_previous'
              AND (st.queue_position, si.position, si.id) >= (tt.queue_position, ti.position, ti.id)
        )
        OR EXISTS (
            SELECT 1 FROM dependencies d
            JOIN issues si ON si.id = d.source_issue_id
            JOIN threads st ON st.id = si.thread_id
            JOIN issues ti ON ti.id = d.target_issue_id
            JOIN threads tt ON tt.id = ti.thread_id
            WHERE (d.origin = 'reader'
                   OR (d.origin IS NULL AND (d.note IS NULL
                       OR (d.note NOT LIKE 'cbl-order:%' AND d.note NOT LIKE 'canonical:rule:%'))))
              AND (st.user_id = (SELECT user_id FROM me) OR tt.user_id = (SELECT user_id FROM me))
              AND (st.queue_position, si.position, si.id) >= (tt.queue_position, ti.position, ti.id)
        )
    ) AS fallback
),
-- The series the changed issue can flip: its own thread, a strict-list entry
-- whose every other earlier entry is already read (the one series whose live
-- blockers the change can release or add), and enforced-prerequisite targets
-- sourced at the changed issue.
affected_threads AS MATERIALIZED (
    SELECT thread_id AS id FROM changed
    UNION
    SELECT i.thread_id
    FROM custom_cbl_entries x
    JOIN custom_cbl_lists l ON l.id = x.list_id AND l.mode = 'strict'
         AND l.user_id = (SELECT user_id FROM me)
    JOIN custom_cbl_entries later ON later.list_id = x.list_id AND later.skipped = false
         AND (later.position, later.id) > (x.position, x.id)
    JOIN issues i ON i.id = later.issue_id AND i.status = 'unread'
         AND i.merged_into_issue_id IS NULL
    WHERE x.issue_id = (SELECT issue_id FROM changed) AND x.skipped = false
      AND NOT EXISTS (
          SELECT 1 FROM custom_cbl_entries other
          JOIN issues oi ON oi.id = other.issue_id
          WHERE other.list_id = x.list_id AND other.skipped = false
            AND (other.position, other.id) < (later.position, later.id)
            AND other.id <> x.id
            AND oi.status <> 'read'
      )
    UNION
    SELECT i.thread_id
    FROM dependencies d
    JOIN issues i ON i.id = d.target_issue_id AND i.merged_into_issue_id IS NULL
    JOIN threads t ON t.id = i.thread_id AND t.user_id = (SELECT user_id FROM me)
    WHERE d.source_issue_id = (SELECT issue_id FROM changed)
      AND (d.origin = 'reader'
           OR (d.origin IS NULL AND (d.note IS NULL
               OR (d.note NOT LIKE 'cbl-order:%' AND d.note NOT LIKE 'canonical:rule:%'))))
    UNION
    -- Every gated entry of a list holding the changed issue is re-derived, so a
    -- save keeps restoring the gate flags of the lists it touched.
    SELECT i.thread_id
    FROM custom_cbl_entries x
    JOIN custom_cbl_lists l ON l.id = x.list_id AND l.user_id = (SELECT user_id FROM me)
    JOIN custom_cbl_entries g ON g.list_id = x.list_id AND g.skipped = false
         AND g.gate = 'after_previous'
    JOIN issues i ON i.id = g.issue_id AND i.merged_into_issue_id IS NULL
    WHERE x.issue_id = (SELECT issue_id FROM changed) AND x.skipped = false
),
affected_lists AS MATERIALIZED (
    SELECT DISTINCT e.list_id
    FROM custom_cbl_entries e
    JOIN issues i ON i.id = e.issue_id
    WHERE i.thread_id IN (SELECT id FROM affected_threads)
),
seed_issues AS MATERIALIZED (
    SELECT i.id AS issue_id FROM issues i
    WHERE i.thread_id IN (SELECT id FROM affected_threads)
      AND i.merged_into_issue_id IS NULL
),
-- Transitive incoming closure over the same enforced edges: every issue that
-- can (transitively) block a seed is present with its status, so no affected
-- frontier loses a blocker and the readiness order of the subgraph's own
-- issues is complete. UNION dedup terminates on any cyclic shape too; those
-- shapes fall back before the payload is used.
closure(issue_id) AS (
    SELECT issue_id FROM seed_issues
    UNION
    SELECT src.issue_id FROM closure c
    JOIN LATERAL (
        (SELECT i.id AS issue_id
         FROM issues i
         WHERE i.thread_id = (SELECT thread_id FROM issues w WHERE w.id = c.issue_id)
           AND i.merged_into_issue_id IS NULL
           AND (i.position, i.id) < (SELECT position, id FROM issues w WHERE w.id = c.issue_id)
         ORDER BY i.position DESC, i.id DESC
         LIMIT 1)
        UNION ALL
        (SELECT prev.issue_id
         FROM custom_cbl_entries x1
         JOIN custom_cbl_lists l ON l.id = x1.list_id AND l.user_id = (SELECT user_id FROM me)
         JOIN LATERAL (SELECT e2.issue_id FROM custom_cbl_entries e2
                       WHERE e2.list_id = x1.list_id AND e2.skipped = false
                         AND (e2.position, e2.id) < (x1.position, x1.id)
                       ORDER BY e2.position DESC, e2.id DESC
                       LIMIT 1) prev ON true
         WHERE x1.issue_id = c.issue_id AND x1.skipped = false)
        UNION ALL
        (SELECT d.source_issue_id
         FROM dependencies d
         WHERE d.target_issue_id = c.issue_id
           AND (d.origin = 'reader'
                OR (d.origin IS NULL AND (d.note IS NULL
                    OR (d.note NOT LIKE 'cbl-order:%' AND d.note NOT LIKE 'canonical:rule:%')))))
    ) src ON true
),
-- An affected list ships whole (#8382): each of its entries keeps its issue in
-- the payload, so a long strict list stays on the scoped path.
sub_entries AS MATERIALIZED (
    SELECT e.id, e.list_id, e.issue_id, e.gate, e.skipped, e.position
    FROM custom_cbl_entries e
    WHERE e.list_id IN (SELECT list_id FROM affected_lists)
),
kept_issues AS MATERIALIZED (
    SELECT k.id, k.thread_id, k.position, k.status,
           k.id - COALESCE(lag(k.id) OVER (PARTITION BY k.thread_id ORDER BY k.position, k.id), 0) AS step
    FROM (SELECT i.id, i.thread_id, i.position, i.status
          FROM issues i
          WHERE i.merged_into_issue_id IS NULL
            AND (i.thread_id IN (SELECT id FROM affected_threads)
                 OR i.id IN (SELECT issue_id FROM closure)
                 OR i.id IN (SELECT issue_id FROM sub_entries))) k
),
sub_threads AS MATERIALIZED (
    SELECT t.id, t.status, t.queue_position
    FROM threads t
    WHERE t.id IN (SELECT id FROM affected_threads)
       OR t.id IN (SELECT thread_id FROM kept_issues)
),
sub_lists AS MATERIALIZED (
    SELECT l.id, l.mode, l.name
    FROM custom_cbl_lists l
    WHERE l.id IN (SELECT list_id FROM affected_lists)
),
sub_prerequisites AS MATERIALIZED (
    SELECT d.id, d.source_issue_id, d.target_issue_id, d.origin
    FROM dependencies d
    WHERE (d.origin = 'reader'
           OR (d.origin IS NULL AND (d.note IS NULL
               OR (d.note NOT LIKE 'cbl-order:%' AND d.note NOT LIKE 'canonical:rule:%'))))
      AND d.source_issue_id IN (SELECT id FROM kept_issues)
      AND d.target_issue_id IN (SELECT id FROM kept_issues)
),
scoped_payload AS (
    SELECT jsonb_build_object(
        'snapshot', jsonb_build_object(
            'threads', COALESCE((SELECT jsonb_object_agg(s.status, s.records) FROM (
                SELECT status, string_agg(record, '|' ORDER BY id) AS records
                FROM (SELECT t.id, t.status,
                             concat_ws(',', t.id, t.queue_position,
                                 string_agg((k.step::bigint * 4 + CASE k.status
                                     WHEN 'unread' THEN 0 WHEN 'read' THEN 1 ELSE 2 END)::text,
                                     ',' ORDER BY k.position, k.id)) AS record
                      FROM sub_threads t
                      JOIN kept_issues k ON k.thread_id = t.id
                      GROUP BY t.id, t.status, t.queue_position) x
                GROUP BY status) s), '{{}}'::jsonb),
            'lists', COALESCE((SELECT jsonb_agg(jsonb_build_array(l.id, l.mode, COALESCE((
                    SELECT string_agg((e.step::bigint * 2 + e.skipped::int)::text, ','
                                      ORDER BY e.position, e.id)
                    FROM (SELECT e.id, e.list_id, e.issue_id, e.gate, e.skipped, e.position,
                                 e.issue_id - COALESCE(lag(e.issue_id) OVER (
                                     PARTITION BY e.list_id ORDER BY e.position, e.id), 0) AS step
                          FROM sub_entries e) e
                    WHERE e.list_id = l.id), '')) ORDER BY l.id)
             FROM sub_lists l), '[]'::jsonb),
            'gates', COALESCE((SELECT jsonb_agg(jsonb_build_array(list_id, issue_id, gate))
                FROM sub_entries WHERE gate <> 'none'), '[]'::jsonb),
            'dangling_entries', '[]'::jsonb,
            'prerequisites', COALESCE((SELECT string_agg(concat_ws(',', id, source_issue_id,
                    target_issue_id, (origin IS NOT NULL)::int), '|' ORDER BY id)
                FROM sub_prerequisites), ''),
            'evidence', '[]'::jsonb,
            'overlaps', '[]'::jsonb,
            'exclusions', '[]'::jsonb,
            'issue_volumes', '[]'::jsonb,
            'release_dates', '[]'::jsonb,
            'roll_tag_filter', NULL,
            'tag_hits', '[]'::jsonb,
            'snapshot_counts', jsonb_build_object(
                'threads', (SELECT count(*) FROM sub_threads),
                'issues', (SELECT count(*) FROM kept_issues),
                'lists', (SELECT count(*) FROM sub_lists),
                'entries', (SELECT count(*) FROM sub_entries),
                'prerequisites', (SELECT count(*) FROM sub_prerequisites),
                'evidence', 0, 'overlaps', 0, 'exclusions', 0, 'issue_volumes', 0,
                'roll_filter_issue_tag_hits', 0),
            'release_context', jsonb_build_object(
                'as_of_date', to_char((now() AT TIME ZONE 'America/Chicago')::date, 'YYYY-MM-DD'),
                'timezone', 'America/Chicago')
        ),
        'affected_flags', COALESCE((SELECT jsonb_agg(jsonb_build_array(t.id, t.is_blocked, t.status)
                ORDER BY t.id)
            FROM affected_threads a JOIN threads t ON t.id = a.id), '[]'::jsonb)
    ) AS payload
)
SELECT CASE WHEN (SELECT fallback FROM fallback_probe)
             OR (SELECT count(*) FROM affected_threads) > {thread_cap}
             OR (SELECT count(*) FROM kept_issues) > {issue_cap}
             OR (SELECT count(*) FROM sub_entries) > {entry_cap}
             OR (SELECT count(*) FROM sub_lists) > {list_cap}
        THEN NULL
        ELSE (SELECT payload::text FROM scoped_payload) END"#,
            thread_cap = SCOPED_THREAD_CAP,
            issue_cap = SCOPED_ISSUE_CAP,
            entry_cap = SCOPED_ENTRY_CAP,
            list_cap = SCOPED_LIST_CAP,
        )
    })
}
