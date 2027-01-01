//! One derived `threads.is_blocked` answer, from the canonical evaluator.
//!
//! A flat SQL prerequisite join is not equivalent to eligibility: collection
//! exclusions and Threads removed from the queue are contracted by
//! `excluded_bypass`, so `A -> removed -> B` still blocks B on A, while a
//! removed prerequisite with nothing upstream no longer blocks.

use crate::{
    auth::AuthenticatedUser,
    db, option_inputs,
    reading_constraints::ValidatedReadingInputs,
    request_phase::{evaluated, timed, Phase},
    ApiError,
};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use tokio_postgres::Transaction;

/// Owner issue ids that the blocking evaluator treats as excluded.
///
/// The durable collection exclusions in `inputs.excluded_issue_ids` stay the
/// only exclusions other readers of the shared inputs see (for example the
/// Reading List abandonment scope). A Thread removed from the queue is not a
/// source of reading order while it is out, so the blocking calculation adds
/// its unread issues and the one evaluator contracts them through
/// `excluded_bypass`. Restoring the Thread drops this derivation and the
/// original stored rules apply again (#7755).
pub(crate) fn blocking_excluded_issue_ids(inputs: &option_inputs::OptionInputs) -> BTreeSet<i32> {
    let removed_threads: HashSet<i32> = inputs
        .core
        .threads
        .iter()
        .filter(|thread| thread.status == "excluded")
        .map(|thread| thread.id)
        .collect();
    let mut excluded = inputs.excluded_issue_ids.clone();
    excluded.extend(
        inputs
            .core
            .issues
            .iter()
            .filter(|issue| issue.status != "read" && removed_threads.contains(&issue.thread_id))
            .map(|issue| issue.id),
    );
    excluded
}

/// Canonical blocked Thread ids for one owner, read inside the caller's
/// transaction. This is the frontier answer of the same evaluator the Queue,
/// Roll and Reading Boundary read paths use.
async fn canonical_blocked_thread_ids(
    tx: &Transaction<'_>,
    user_id: i32,
) -> Result<Vec<i32>, ApiError> {
    let validated = load_validated(tx, user_id).await?;
    let Some(validated) = validated else {
        return Ok(Vec::new());
    };
    evaluated(|| blocked_thread_ids(&validated))
}

/// Load and validate the blocking inputs, or `None` when the statement proved
/// that only natural series edges apply (see
/// [`load_blocking_inputs_in_transaction`]).
async fn load_validated(
    tx: &Transaction<'_>,
    user_id: i32,
) -> Result<Option<ValidatedReadingInputs>, ApiError> {
    let user = AuthenticatedUser::from_id(user_id);
    // Only the datasets that feed the blocked answer: no roll tags, release
    // gates, or per-issue provider-date lookup on every read-state write.
    let snapshot = load_blocking_inputs_in_transaction(tx, user);
    let inputs = timed(Phase::Snapshot, snapshot).await?;
    let Some(inputs) = inputs else {
        return Ok(None);
    };
    Ok(Some(evaluated(|| validate_blocking_inputs(inputs))?))
}

/// The same strict-then-contained validation every `is_blocked` refresh uses,
/// exposed for the rating path's scoped walk (#8382) so the scoped subgraph is
/// validated by the one canonical authority, never a second copy of the rules.
pub(crate) fn validate_blocking_inputs(
    inputs: option_inputs::OptionInputs,
) -> Result<ValidatedReadingInputs, ApiError> {
    let names: BTreeMap<i32, String> = inputs
        .lists
        .iter()
        .map(|list| (list.list_id, list.name.clone()))
        .collect();
    // A historical cycle must not make every read-state write fail; contain it
    // exactly as the Queue read path does and mark only its own Threads.
    match ValidatedReadingInputs::new(inputs.clone(), &names) {
        Ok(validated) => Ok(validated),
        Err(crate::reading_constraints::ValidationError::Cycle { .. }) => {
            ValidatedReadingInputs::contained(inputs, &names).map_err(|_| {
                ApiError::Internal("Reading constraint containment failed".to_string())
            })
        }
        Err(error) => Err(crate::reading_graph::cycle_conflict(error, &inputs)),
    }
}

/// The evaluator's blocked Thread set for one validated snapshot.
///
/// Every active Thread whose next unread frontier still has an unsatisfied
/// contracted edge is blocked, whether or not it currently holds a queue
/// position. A contained cyclic Thread is blocked even though it has no healthy
/// frontier. Shared by every `is_blocked` refresh so the stored flag cannot
/// disagree with eligibility.
pub(crate) fn blocked_thread_ids(validated: &ValidatedReadingInputs) -> Result<Vec<i32>, ApiError> {
    let blocked_targets: HashSet<i32> = validated
        .unsatisfied_edges()
        .map_err(|error| crate::reading_graph::cycle_conflict(error, validated.inputs()))?
        .into_iter()
        .map(|edge| edge.target_issue_id)
        .collect();
    let next_unread = validated.next_unread_by_thread();
    let mut blocked: Vec<i32> = validated
        .inputs()
        .core
        .threads
        .iter()
        .filter(|thread| thread.status == "active")
        .filter(|thread| {
            next_unread
                .get(&thread.id)
                .is_some_and(|issue| blocked_targets.contains(issue))
        })
        .map(|thread| thread.id)
        .collect();
    blocked.extend(validated.affected_thread_ids().iter().copied());
    Ok(blocked)
}

/// Narrow snapshot for recomputing the blocked answer (#7755, #7616).
///
/// Reads only the datasets the blocking evaluator consumes. Roll tag filters,
/// tag hits, release-day context and per-issue provider-date lookups are left
/// out, so a read-state write does not ship the whole library snapshot.
fn blocking_statement() -> &'static str {
    static SQL: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    SQL.get_or_init(|| {
        use crate::reading_constraints::{
            MAX_SNAPSHOT_ENTRIES, MAX_SNAPSHOT_EVIDENCE, MAX_SNAPSHOT_EXCLUSIONS,
            MAX_SNAPSHOT_ISSUES, MAX_SNAPSHOT_ISSUE_VOLUMES, MAX_SNAPSHOT_LISTS,
            MAX_SNAPSHOT_OVERLAPS, MAX_SNAPSHOT_PREREQUISITES, MAX_SNAPSHOT_THREADS,
        };
        let (threads_probe, issues_probe, lists_probe, entries_probe) = (
            MAX_SNAPSHOT_THREADS.saturating_add(1),
            MAX_SNAPSHOT_ISSUES.saturating_add(1),
            MAX_SNAPSHOT_LISTS.saturating_add(1),
            MAX_SNAPSHOT_ENTRIES.saturating_add(1),
        );
        let (prerequisites_probe, evidence_probe, overlaps_probe) = (
            MAX_SNAPSHOT_PREREQUISITES.saturating_add(1),
            MAX_SNAPSHOT_EVIDENCE.saturating_add(1),
            MAX_SNAPSHOT_OVERLAPS.saturating_add(1),
        );
        let (exclusions_probe, issue_volumes_probe) = (
            MAX_SNAPSHOT_EXCLUSIONS.saturating_add(1),
            MAX_SNAPSHOT_ISSUE_VOLUMES.saturating_add(1),
        );
        format!(
            r#"WITH me AS (SELECT $1::int AS user_id),
owned_threads AS MATERIALIZED (
    SELECT id, status, title, next_unread_issue_id, is_blocked, queue_position
    FROM threads WHERE user_id = (SELECT user_id FROM me)
    LIMIT {threads_probe}
),
owned_issues AS MATERIALIZED (
    SELECT i.id, i.thread_id, i.position, i.status, i.issue_number,
           NULL::text AS on_sale_date, NULL::text AS provider_on_sale_date
    FROM issues i JOIN owned_threads t ON t.id = i.thread_id
    WHERE i.merged_into_issue_id IS NULL
    LIMIT {issues_probe}
),
owned_lists AS (
    SELECT l.id, l.mode AS mode, COALESCE(d.name, l.name) AS name
    FROM custom_cbl_lists l
    LEFT JOIN global_cbl_definition_adoptions a
           ON a.custom_cbl_list_id = l.id AND a.user_id = (SELECT user_id FROM me)
    LEFT JOIN global_cbl_definitions d ON d.id = a.definition_id
    WHERE l.user_id = (SELECT user_id FROM me)
    LIMIT {lists_probe}
),
owned_entries AS (
    SELECT e.id, e.list_id, e.issue_id, e.gate, e.skipped, e.position
    FROM custom_cbl_entries e
    JOIN owned_lists l ON l.id = e.list_id
    LIMIT {entries_probe}
),
enforced_prerequisites AS (
    SELECT d.id, d.source_issue_id, d.target_issue_id,
           d.origin, d.classification, d.provenance
    FROM dependencies d
    WHERE (d.origin = 'reader'
           OR (d.origin IS NULL
               AND (d.note IS NULL
                    OR (d.note NOT LIKE 'cbl-order:%' AND d.note NOT LIKE 'canonical:rule:%'))))
      AND (d.source_issue_id IN (SELECT id FROM owned_issues)
        OR d.target_issue_id IN (SELECT id FROM owned_issues))
    LIMIT {prerequisites_probe}
),
volume_evidence AS (
    SELECT t.id AS thread_id, e.provider, e.external_id, e.entity_type
    FROM owned_threads t
    JOIN thread_external_series_mappings m ON m.thread_id = t.id
    JOIN external_identities e ON e.id = m.external_identity_id
    WHERE m.status = 'confirmed'
    UNION ALL
    SELECT t.id AS thread_id, e.provider, e.external_id, e.entity_type
    FROM owned_threads t
    JOIN threads th ON th.id = t.id
    JOIN catalog_series s ON s.id = th.catalog_series_id
    JOIN external_identities e ON e.id = s.canonical_external_identity_id
    LIMIT {evidence_probe}
),
overlap_rows AS (
    SELECT d.id, d.list_id, c.provider AS continuing_provider,
           c.external_id AS continuing_external_id,
           w.provider AS waiting_provider, w.external_id AS waiting_external_id
    FROM custom_cbl_overlap_decisions d
    JOIN external_identities c ON c.id = d.continuing_external_identity_id
    JOIN external_identities w ON w.id = d.waiting_external_identity_id
    JOIN owned_lists l ON l.id = d.list_id
    WHERE d.user_id = (SELECT user_id FROM me)
    LIMIT {overlaps_probe}
),
exclusion_rows AS (
    SELECT issue_id, thread_id, provider, external_volume_id
    FROM collection_exclusions WHERE user_id = (SELECT user_id FROM me)
    LIMIT {exclusions_probe}
),
issue_volume_rows AS (
    SELECT i.id AS issue_id, ei.provider, evidence.external_id
    FROM owned_issues i
    JOIN issue_external_identity_mappings ieim
      ON ieim.issue_id = i.id AND ieim.status = 'confirmed'
    JOIN external_identities ei ON ei.id = ieim.external_identity_id
    CROSS JOIN LATERAL (VALUES
        (CASE WHEN ei.entity_type = 'series' THEN ei.external_id ELSE NULL END),
        (COALESCE(NULLIF(ei.metadata_json->>'volume_id', ''),
                  NULLIF(ei.metadata_json->'volume'->>'id', '')))
    ) evidence(external_id)
    WHERE evidence.external_id IS NOT NULL
    UNION
    SELECT DISTINCT i.id AS issue_id, ei.provider, ei.external_id
    FROM owned_issues i
    JOIN thread_external_series_mappings tesm ON tesm.thread_id = i.thread_id AND tesm.status = 'confirmed'
    JOIN external_identities ei ON ei.id = tesm.external_identity_id
    WHERE ei.entity_type = 'series'
    UNION
    SELECT i.id AS issue_id, e.provider, e.external_id
    FROM owned_issues i
    JOIN issues ii ON ii.id = i.id
    JOIN catalog_issues ci ON ci.id = ii.catalog_issue_id
    JOIN catalog_series s ON s.id = ci.catalog_series_id
    JOIN external_identities e ON e.id = s.canonical_external_identity_id
    LIMIT {issue_volumes_probe}
),
blocking AS (
    SELECT jsonb_build_object(
        'threads', COALESCE((SELECT jsonb_agg(jsonb_build_array(t.id, t.status, t.title, t.next_unread_issue_id, t.is_blocked, t.queue_position) ORDER BY t.id)
                             FROM (SELECT * FROM owned_threads ORDER BY id) t), '[]'::jsonb),
        'issues', COALESCE((SELECT jsonb_agg(jsonb_build_array(i.id, i.thread_id, i.position, i.status, i.issue_number, i.on_sale_date, i.provider_on_sale_date) ORDER BY i.thread_id, i.position, i.id)
                            FROM (SELECT * FROM owned_issues ORDER BY thread_id, position, id) i), '[]'::jsonb),
        'lists', COALESCE((SELECT jsonb_agg(jsonb_build_array(l.id, l.mode, l.name) ORDER BY l.id)
                           FROM (SELECT * FROM owned_lists ORDER BY id) l), '[]'::jsonb),
        'entries', COALESCE((SELECT jsonb_agg(jsonb_build_array(e.id, e.list_id, e.issue_id, e.gate, e.skipped) ORDER BY e.list_id, e.position, e.id)
                             FROM (SELECT id, list_id, issue_id, gate, skipped, position FROM owned_entries ORDER BY list_id, position, id) e), '[]'::jsonb),
        'prerequisites', COALESCE((SELECT jsonb_agg(jsonb_build_array(p.id, p.source_issue_id, p.target_issue_id, p.origin, p.classification, p.provenance) ORDER BY p.id)
                                  FROM (SELECT * FROM enforced_prerequisites ORDER BY id) p), '[]'::jsonb),
        'evidence', COALESCE((SELECT jsonb_agg(jsonb_build_array(v.thread_id, v.provider, v.external_id, v.entity_type) ORDER BY v.thread_id, v.provider, v.external_id, v.entity_type)
                             FROM (SELECT * FROM volume_evidence ORDER BY thread_id, provider, external_id, entity_type) v), '[]'::jsonb),
        'overlaps', COALESCE((SELECT jsonb_agg(jsonb_build_array(o.list_id, o.continuing_provider, o.continuing_external_id, o.waiting_provider, o.waiting_external_id) ORDER BY o.id)
                             FROM (SELECT list_id, continuing_provider, continuing_external_id, waiting_provider, waiting_external_id, id FROM overlap_rows ORDER BY id) o), '[]'::jsonb),
        'exclusions', COALESCE((SELECT jsonb_agg(jsonb_build_array(x.issue_id, x.thread_id, x.provider, x.external_volume_id) ORDER BY x.issue_id, x.thread_id, x.provider, x.external_volume_id)
                               FROM (SELECT * FROM exclusion_rows ORDER BY issue_id, thread_id, provider, external_volume_id) x), '[]'::jsonb),
        'issue_volumes', COALESCE((SELECT jsonb_agg(jsonb_build_array(v.issue_id, v.provider, v.external_id) ORDER BY v.issue_id, v.provider, v.external_id)
                                  FROM (SELECT * FROM issue_volume_rows ORDER BY issue_id, provider, external_id) v), '[]'::jsonb)
    ) AS value
)
-- Keep the proof and fallback in one statement so they see the same rows.
-- Never infer independence from a truncated input or an orphan list entry.
SELECT CASE WHEN
    (SELECT count(*) FROM owned_threads) < {threads_probe}
    AND (SELECT count(*) FROM owned_issues) < {issues_probe}
    AND (SELECT count(*) FROM owned_lists) < {lists_probe}
    AND (SELECT count(*) FROM owned_entries) < {entries_probe}
    AND NOT EXISTS (SELECT FROM owned_lists WHERE mode <> 'loose')
    AND NOT EXISTS (SELECT FROM owned_entries e LEFT JOIN owned_issues i ON i.id = e.issue_id
                    WHERE e.gate <> 'none' OR i.id IS NULL)
    AND NOT EXISTS (SELECT FROM owned_issues WHERE status NOT IN ('read', 'unread'))
    AND NOT EXISTS (SELECT FROM enforced_prerequisites)
    AND NOT EXISTS (SELECT FROM exclusion_rows)
    AND NOT EXISTS (SELECT FROM overlap_rows)
    AND (SELECT count(*) FROM volume_evidence) < {evidence_probe}
    AND (SELECT count(*) FROM issue_volume_rows) < {issue_volumes_probe}
    THEN 'natural-order'
    ELSE (SELECT value::text FROM blocking)
END"#
        )
    })
}

/// Load only the blocking inputs inside an existing write transaction.
///
/// `None` means the statement proved only natural series edges apply: no
/// strict or gated list entries, prerequisites, exclusions or overlaps, and
/// no truncated input. Every predecessor of the first unread issue is then
/// read, so there are no cycles and no blocked frontiers. The caller still
/// clears stale flags in the same transaction.
pub(crate) async fn load_blocking_inputs_in_transaction(
    transaction: &Transaction<'_>,
    user: AuthenticatedUser,
) -> Result<Option<option_inputs::OptionInputs>, ApiError> {
    let row = transaction
        .query_one(blocking_statement(), &[&user.id()])
        .await
        .map_err(db::query_error)?;
    let encoded = db::snapshot_cost::read_projection(&row)?;
    if encoded == "natural-order" {
        return Ok(None);
    }
    let snapshot: option_inputs::SnapshotRows =
        serde_json::from_str(&encoded).map_err(|error| {
            tracing::error!(%error, "Invalid blocking snapshot response");
            ApiError::Internal("Invalid reading snapshot".to_string())
        })?;
    Ok(Some(option_inputs::assemble_snapshot(snapshot)?))
}

/// Placement loaded the graph after the issue write, but before its thread's
/// tracking update. Project the exact fields returned by that UPDATE before
/// applying the same strict-then-contained blocking validation as a fresh read.
/// Queue positions can also move; neither validation nor blockers use them.
pub(crate) fn placement_blockers(
    mut inputs: option_inputs::OptionInputs,
    thread_id: i32,
    updated: &tokio_postgres::Row,
) -> Result<ValidatedReadingInputs, ApiError> {
    if let Some(thread) = inputs.core.threads.iter_mut().find(|t| t.id == thread_id) {
        thread.status = updated.try_get(0).map_err(db::query_error)?;
    }
    if let Some(stored) = inputs
        .core
        .stored
        .iter_mut()
        .find(|t| t.thread_id == thread_id)
    {
        stored.next_issue_id = updated.try_get(1).map_err(db::query_error)?;
    }
    validate_blocking_inputs(inputs)
}

/// Write the evaluator's blocked answer to the persisted derived
/// `threads.is_blocked` flag for one owner.
///
/// `is_blocked` is denormalized issue-read state, so every writer that changes
/// read state or queue membership refreshes it in the same transaction. Rows
/// that are not active are never blocked, so a removed or completed Thread
/// cannot keep a stale true flag.
pub(crate) async fn refresh_blocked_from(
    tx: &Transaction<'_>,
    user_id: i32,
    validated: &ValidatedReadingInputs,
) -> Result<(), ApiError> {
    let _ = refresh_blocked_from_tracking(tx, user_id, validated).await?;
    Ok(())
}

/// [`refresh_blocked_from`] returning the flipped rows for an undo delta
/// (#8382). Callers that do not record the delta keep [`refresh_blocked_from`].
pub(crate) async fn refresh_blocked_from_tracking(
    tx: &Transaction<'_>,
    user_id: i32,
    validated: &ValidatedReadingInputs,
) -> Result<Vec<BlockedFlagFlip>, ApiError> {
    let blocked = evaluated(|| blocked_thread_ids(validated))?;
    write_blocked_threads_tracking(tx, user_id, &blocked).await
}

async fn write_blocked_threads(
    tx: &Transaction<'_>,
    user_id: i32,
    blocked: &[i32],
) -> Result<(), ApiError> {
    let _ = write_blocked_threads_tracking(tx, user_id, blocked).await?;
    Ok(())
}

/// One flipped `is_blocked` row: thread id and the stored pre-action value.
/// The write only touches rows whose flag differs from the canonical answer,
/// so the pre value is exactly the negation of the returned post value; it is
/// resolved here so a rating undo delta never re-reads the whole queue.
pub(crate) type BlockedFlagFlip = (i32, bool);

/// Like [`write_blocked_threads`], but returns every row whose derived flag
/// actually changed, with its stored pre-action value (#8382).
async fn write_blocked_threads_tracking(
    tx: &Transaction<'_>,
    user_id: i32,
    blocked: &[i32],
) -> Result<Vec<BlockedFlagFlip>, ApiError> {
    let mut blocked = blocked.to_vec();
    blocked.sort_unstable();
    blocked.dedup();
    // `id = ANY($2)` is false for an empty array, so this blocks exactly the
    // canonical set and clears every other stale flag in one owner-scoped write.
    let rows = tx
        .query(
            "UPDATE threads t
             SET is_blocked = (t.status = 'active' AND t.id = ANY($2::int[]))
             WHERE t.user_id = $1
               AND t.is_blocked IS DISTINCT FROM (t.status = 'active' AND t.id = ANY($2::int[]))
             RETURNING t.id, t.is_blocked",
            &[&user_id, &blocked],
        )
        .await
        .map_err(db::query_error)?;
    Ok(rows
        .iter()
        .map(|row| {
            let post: bool = row.get(1);
            (row.get(0), !post)
        })
        .collect())
}

/// Refresh the persisted derived `threads.is_blocked` flag for one owner.
///
/// Loads the blocking snapshot once, contains any historical cycle, and
/// writes the evaluator's answer. Callers that already hold a validated
/// snapshot use [`refresh_blocked_from`] instead.
pub(crate) async fn refresh_blocked_threads(
    tx: &Transaction<'_>,
    user_id: i32,
) -> Result<(), ApiError> {
    let _ = refresh_blocked_threads_tracking(tx, user_id).await?;
    Ok(())
}

/// [`refresh_blocked_threads`] returning the flipped rows for an undo delta
/// (#8382). The rating path uses it when its scoped walk falls back to the
/// canonical whole-graph blocking statement.
pub(crate) async fn refresh_blocked_threads_tracking(
    tx: &Transaction<'_>,
    user_id: i32,
) -> Result<Vec<BlockedFlagFlip>, ApiError> {
    let blocked = canonical_blocked_thread_ids(tx, user_id).await?;
    write_blocked_threads_tracking(tx, user_id, &blocked).await
}

/// Refresh the flags and return the eligible Thread ids from the same load.
///
/// For writers whose response also needs eligibility. It reads the full
/// snapshot, because eligibility depends on release dates and the blocked
/// answer alone does not.
pub(crate) async fn refresh_blocked_and_eligible(
    tx: &Transaction<'_>,
    user: AuthenticatedUser,
) -> Result<HashSet<i32>, ApiError> {
    let validated = option_inputs::load_validated_contained_in_transaction(tx, user).await?;
    refresh_blocked_from(tx, user.id(), &validated).await?;
    crate::queue::evaluated_eligible_ids(&validated)
}
