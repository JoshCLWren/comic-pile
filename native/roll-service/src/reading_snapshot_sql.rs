//! Owner-scoped Reading List snapshot SQL shared by every loader.
//!
//! Kept apart from the loader so the canonical statement stays readable and
//! the loader module does not grow past its ratcheted size.
use crate::reading_constraints::{
    GRAPH_BUDGET_EXCEEDED_MESSAGE, MAX_SNAPSHOT_ENTRIES, MAX_SNAPSHOT_EVIDENCE,
    MAX_SNAPSHOT_EXCLUSIONS, MAX_SNAPSHOT_ISSUES, MAX_SNAPSHOT_ISSUE_VOLUMES, MAX_SNAPSHOT_LISTS,
    MAX_SNAPSHOT_OVERLAPS, MAX_SNAPSHOT_PREREQUISITES, MAX_SNAPSHOT_ROWS, MAX_SNAPSHOT_TAG_HITS,
    MAX_SNAPSHOT_THREADS,
};
use serde::Deserialize;

pub(crate) const LEGACY_CBL_NOTE_PREFIX: &str = "cbl-order:";
pub(crate) const LEGACY_CANONICAL_NOTE_PREFIX: &str = "canonical:rule:";

/// For dependencies with no declared origin, the snapshot uses these exact
/// historical prefixes to keep inferred rows out of the executable graph.
pub(crate) fn inert_legacy_note(note: Option<&str>) -> bool {
    note.is_some_and(|note| {
        note.starts_with(LEGACY_CBL_NOTE_PREFIX) || note.starts_with(LEGACY_CANONICAL_NOTE_PREFIX)
    })
}

/// Raw `store_date` of the issue (aliased `i`) from its highest-confidence
/// confirmed ComicVine exact-issue mapping (#6660), mirroring the identity
/// precedence of `comicvine_issue`'s mapped CTE (`confidence DESC NULLS LAST,
/// ei.id`). The value is returned unvalidated: the Rust loaders resolve the
/// effective date with `issue_on_sale_date::effective_on_sale_date`, so only
/// a valid provider `store_date` day ever gates and missing/malformed values
/// stay legacy-unknown. `cover_date` is deliberately never read. The snapshot
/// CTEs below inline this exact expression (a `concat!` cannot splice a const
/// into the statement literal), and the core transaction loader formats this
/// const in, so both eligibility loaders resolve the same provider date; the
/// persisted tests assert the two loaders agree.
pub(crate) const CONFIRMED_PROVIDER_STORE_DATE_SQL: &str = r#"(SELECT COALESCE(
           NULLIF(ei.metadata_json::jsonb ->> 'store_date', ''),
           NULLIF(ei.metadata_json::jsonb -> 'raw_provider_payload' ->> 'store_date', ''))
         FROM issue_external_identity_mappings iem
         JOIN external_identities ei ON ei.id = iem.external_identity_id
         WHERE iem.issue_id = i.id AND iem.status = 'confirmed'
           AND ei.provider = 'comicvine' AND ei.entity_type = 'issue'
         ORDER BY iem.confidence DESC NULLS LAST, ei.id
         LIMIT 1)"#;

// Collect independent, owner-scoped datasets without multiplying list entries by
// issues or prerequisites: one PostgreSQL statement, not nine round trips, with
// eligibility still exclusively in the Rust Reading List evaluator.
// BOUNDED: every aggregated source CTE below is itself gated by a `LIMIT` at
// the canonical snapshot cap + 1 (see `snapshot_ctes`), so materialization and the
// DB-side `count(*)` totals in `snapshot_projection` are bounded probes; the
// loader rejects an over-budget snapshot instead of ever materializing the
// full graph unboundedly.
// The statement is split into its CTE body and JSON projection so the same
// constraints can use different owner-id sources: every owned row filters by the
// single `me` CTE the caller declares (verified owner id, or folded authentication
// for the single-statement resource loader).
pub(crate) fn snapshot_ctes() -> String {
    // Each capped CTE keeps an arbitrary cap + 1 rows: the cap exists to stop
    // the scan early, and an over-cap snapshot is rejected from its count, so
    // the retained subset is never evaluated. The projection below still
    // orders the (then complete) output.
    format!(
        r#"owned_threads AS MATERIALIZED (
    SELECT id, status, title, next_unread_issue_id, is_blocked,
           queue_position
    FROM threads WHERE user_id = (SELECT user_id FROM me)
    LIMIT {threads_probe}
),
owned_issues AS MATERIALIZED (
    SELECT i.id, i.thread_id, i.position, i.status, i.issue_number,
           to_char(i.on_sale_date, 'YYYY-MM-DD') AS on_sale_date,
           -- #6660: inline copy of CONFIRMED_PROVIDER_STORE_DATE_SQL (see its
           -- doc comment), keep the two expressions identical.
           (SELECT COALESCE(
              NULLIF(ei.metadata_json::jsonb ->> 'store_date', ''),
              NULLIF(ei.metadata_json::jsonb -> 'raw_provider_payload' ->> 'store_date', ''))
            FROM issue_external_identity_mappings iem
            JOIN external_identities ei ON ei.id = iem.external_identity_id
            WHERE iem.issue_id = i.id AND iem.status = 'confirmed'
              AND ei.provider = 'comicvine' AND ei.entity_type = 'issue'
            ORDER BY iem.confidence DESC NULLS LAST, ei.id
            LIMIT 1) AS provider_on_sale_date
    FROM issues i JOIN owned_threads t ON t.id = i.thread_id
    WHERE i.merged_into_issue_id IS NULL
    LIMIT {issues_probe}
),
-- The owned list supplies the executable mode and entries. The shared name
-- is only a display label, never an input to order evaluation.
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
                    OR (d.note NOT LIKE '{LEGACY_CBL_NOTE_PREFIX}%'
                        AND d.note NOT LIKE '{LEGACY_CANONICAL_NOTE_PREFIX}%'))))
      -- #7887: one indexed lookup per edge end. The former
      -- `EXISTS (source) OR EXISTS (target)` form had no index path and
      -- scanned every dependency row.
      AND d.id IN (
          SELECT ds.id FROM owned_issues i
          JOIN dependencies ds ON ds.source_issue_id = i.id
          UNION
          SELECT dt.id FROM owned_issues i
          JOIN dependencies dt ON dt.target_issue_id = i.id
      )
    LIMIT {prerequisites_probe}
),
volume_evidence AS (
    SELECT t.id AS thread_id, e.provider, e.external_id, e.entity_type
    FROM owned_threads t
    JOIN thread_external_series_mappings m ON m.thread_id = t.id
    JOIN external_identities e ON e.id = m.external_identity_id
    WHERE m.status = 'confirmed'
    UNION ALL
    -- Read-only catalog fallback: a confirmed mapping is the authority, but a
    -- thread whose canonical series identity exists only in catalog_series must
    -- keep its existing volume evidence until the #3221/#3231 census proves no
    -- such reader rows remain. Bounded by owned_threads and owner scope, with no title inference.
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
    -- One confirmed-mapping scan yields both the series identity and the
    -- metadata volume evidence, and UNION keeps set semantics with the fallbacks.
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
    -- Read-only catalog fallback for catalog-only links: an issue that has no
    -- confirmed issue/thread mapping still carries canonical volume evidence
    -- through catalog_issues -> catalog_series -> canonical external identity.
    -- Retained until the #3221/#3231 census/rehearsal proves none remain. The
    -- UNION deduplicates identical evidence already derived from mappings.
    SELECT i.id AS issue_id, e.provider, e.external_id
    FROM owned_issues i
    JOIN issues ii ON ii.id = i.id
    JOIN catalog_issues ci ON ci.id = ii.catalog_issue_id
    JOIN catalog_series s ON s.id = ci.catalog_series_id
    JOIN external_identities e ON e.id = s.canonical_external_identity_id
    LIMIT {issue_volumes_probe}
),
-- #7896: read tag ids from the join storage, in canonical ascending order,
-- and assignment targets from the exclusive arc columns. The legacy arrays
-- and target columns stay written for rollback but are never read here.
roll_tag_filter_row AS (
    SELECT f.include_mode,
           ARRAY(SELECT t.tag_id FROM roll_tag_filter_tags t
                 WHERE t.user_id = f.user_id AND t.mode = 'include'
                 ORDER BY t.tag_id) AS include_ids,
           ARRAY(SELECT t.tag_id FROM roll_tag_filter_tags t
                 WHERE t.user_id = f.user_id AND t.mode = 'exclude'
                 ORDER BY t.tag_id) AS exclude_ids
    FROM roll_tag_filters f
    WHERE f.user_id = (SELECT user_id FROM me)
),
roll_filter_tag_ids AS (
    SELECT DISTINCT tag_id
    FROM roll_tag_filter_tags
    WHERE user_id = (SELECT user_id FROM me)
),
visible_roll_filter_tag_ids AS (
    SELECT t.id AS tag_id
    FROM tags t
    JOIN roll_filter_tag_ids f ON f.tag_id = t.id
    WHERE t.scope = 'global' OR t.owner_user_id = (SELECT user_id FROM me)
),
roll_filter_issue_tag_hits AS (
    SELECT ta.issue_id, ta.tag_id
    FROM tag_assignments_arc ta
    JOIN owned_issues oi ON oi.id = ta.issue_id
    JOIN visible_roll_filter_tag_ids vf ON vf.tag_id = ta.tag_id
    WHERE ta.issue_id IS NOT NULL
    UNION
    SELECT oi.id AS issue_id, ta.tag_id
    FROM tag_assignments_arc ta
    JOIN owned_threads ot ON ot.id = ta.thread_id
    JOIN owned_issues oi ON oi.thread_id = ot.id
    JOIN visible_roll_filter_tag_ids vf ON vf.tag_id = ta.tag_id
    WHERE ta.thread_id IS NOT NULL
    UNION
    SELECT e.issue_id, ta.tag_id
    FROM tag_assignments_arc ta
    JOIN custom_cbl_lists l ON l.id = ta.custom_cbl_list_id AND l.user_id = (SELECT user_id FROM me)
    JOIN custom_cbl_entries e ON e.list_id = l.id
    JOIN owned_issues oi ON oi.id = e.issue_id
    JOIN visible_roll_filter_tag_ids vf ON vf.tag_id = ta.tag_id
    WHERE ta.custom_cbl_list_id IS NOT NULL
    LIMIT {tag_hits_probe}
),
-- Deterministic release-day clock: date-only comparison in the documented
-- release timezone. America/Chicago is the existing default (owner example),
-- never a UTC-midnight unlock. Callers/tests can override as_of_date on the
-- assembled inputs for deterministic evaluation.
release_context AS (
    SELECT to_char((now() AT TIME ZONE 'America/Chicago')::date, 'YYYY-MM-DD') AS as_of_date,
           'America/Chicago'::text AS timezone
)"#,
        // One row past each cap: the CTE input itself is gated, so the
        // materialized owner graph and the counts over it are bounded by the
        // probe, never by the reader's full library. A count of cap + 1 is
        // enough for the loader to reject as over budget.
        threads_probe = MAX_SNAPSHOT_THREADS.saturating_add(1),
        issues_probe = MAX_SNAPSHOT_ISSUES.saturating_add(1),
        lists_probe = MAX_SNAPSHOT_LISTS.saturating_add(1),
        entries_probe = MAX_SNAPSHOT_ENTRIES.saturating_add(1),
        prerequisites_probe = MAX_SNAPSHOT_PREREQUISITES.saturating_add(1),
        evidence_probe = MAX_SNAPSHOT_EVIDENCE.saturating_add(1),
        overlaps_probe = MAX_SNAPSHOT_OVERLAPS.saturating_add(1),
        exclusions_probe = MAX_SNAPSHOT_EXCLUSIONS.saturating_add(1),
        issue_volumes_probe = MAX_SNAPSHOT_ISSUE_VOLUMES.saturating_add(1),
        tag_hits_probe = MAX_SNAPSHOT_TAG_HITS.saturating_add(1),
    )
}

/// DB-side per-collection totals carried inside the snapshot JSON. The
/// loader compares them (checked arithmetic) against the same canonical
/// caps the SQL `LIMIT`s enforce, so a truncated aggregation is a named
/// contract rejection, never a silently partial snapshot.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub(crate) struct SnapshotCounts {
    #[serde(default)]
    pub threads: i64,
    #[serde(default)]
    pub issues: i64,
    #[serde(default)]
    pub lists: i64,
    #[serde(default)]
    pub entries: i64,
    #[serde(default)]
    pub prerequisites: i64,
    #[serde(default)]
    pub evidence: i64,
    #[serde(default)]
    pub overlaps: i64,
    #[serde(default)]
    pub exclusions: i64,
    #[serde(default)]
    pub issue_volumes: i64,
    #[serde(default)]
    pub roll_filter_issue_tag_hits: i64,
}
impl SnapshotCounts {
    fn values(&self) -> [i64; 10] {
        [
            self.threads,
            self.issues,
            self.lists,
            self.entries,
            self.prerequisites,
            self.evidence,
            self.overlaps,
            self.exclusions,
            self.issue_volumes,
            self.roll_filter_issue_tag_hits,
        ]
    }
    /// Checked total row count; `None` on a negative or overflowing count.
    pub(crate) fn total(&self) -> Option<usize> {
        let mut total = 0usize;
        for value in self.values() {
            total = total.checked_add(usize::try_from(value).ok()?)?;
        }
        Some(total)
    }
}
/// Outcome of checking DB-side snapshot counts against the canonical caps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SnapshotCountCheck {
    Ok,
    OverBudget,
    Invalid,
}
pub(crate) fn check_snapshot_counts(counts: &SnapshotCounts) -> SnapshotCountCheck {
    let caps = [
        MAX_SNAPSHOT_THREADS as i64,
        MAX_SNAPSHOT_ISSUES as i64,
        MAX_SNAPSHOT_LISTS as i64,
        MAX_SNAPSHOT_ENTRIES as i64,
        MAX_SNAPSHOT_PREREQUISITES as i64,
        MAX_SNAPSHOT_EVIDENCE as i64,
        MAX_SNAPSHOT_OVERLAPS as i64,
        MAX_SNAPSHOT_EXCLUSIONS as i64,
        MAX_SNAPSHOT_ISSUE_VOLUMES as i64,
        MAX_SNAPSHOT_TAG_HITS as i64,
    ];
    for (value, cap) in counts.values().iter().zip(caps.iter()) {
        if *value < 0 {
            return SnapshotCountCheck::Invalid;
        }
        if value > cap {
            return SnapshotCountCheck::OverBudget;
        }
    }
    match counts.total() {
        Some(total) if total <= MAX_SNAPSHOT_ROWS => SnapshotCountCheck::Ok,
        Some(_) => SnapshotCountCheck::OverBudget,
        None => SnapshotCountCheck::Invalid,
    }
}
/// Loader-facing error for a failed snapshot budget check: over-budget is
/// a named contract rejection (422), malformed counts stay internal.
pub(crate) fn snapshot_budget_api_error(check: SnapshotCountCheck) -> crate::ApiError {
    match check {
        SnapshotCountCheck::OverBudget => {
            crate::ApiError::Unprocessable(GRAPH_BUDGET_EXCEEDED_MESSAGE.to_string())
        }
        _ => crate::ApiError::Internal("Invalid reading snapshot".to_string()),
    }
}

/// The snapshot JSON projection over [`snapshot_ctes`].
///
/// The projection is a CTE rather than the statement's final `SELECT` so one
/// caller can embed the snapshot inside a larger single-statement response
/// instead of issuing a second statement for the same owner-scoped data.
/// Every aggregation is fed by an `ORDER BY … LIMIT <cap>` subquery at the
/// canonical snapshot constant, so the full graph is never materialized
/// unbounded in PostgreSQL before the Rust recovery budgets apply; the
/// `snapshot_counts` totals name any truncation for the loader to reject.
pub(crate) fn snapshot_projection() -> String {
    format!(
        r#"snapshot AS (
    SELECT jsonb_build_object(
        'threads', COALESCE((SELECT jsonb_agg(jsonb_build_array(t.id, t.status, t.title, t.next_unread_issue_id, t.is_blocked, t.queue_position) ORDER BY t.id)
                             FROM (SELECT * FROM owned_threads ORDER BY id LIMIT {threads_cap}) t), '[]'::jsonb),
        'issues', COALESCE((SELECT jsonb_agg(jsonb_build_array(i.id, i.thread_id, i.position, i.status, i.issue_number, i.on_sale_date, i.provider_on_sale_date)
                             ORDER BY i.thread_id, i.position, i.id)
                            FROM (SELECT * FROM owned_issues ORDER BY thread_id, position, id LIMIT {issues_cap}) i), '[]'::jsonb),
        'lists', COALESCE((SELECT jsonb_agg(jsonb_build_array(l.id, l.mode, l.name) ORDER BY l.id)
                           FROM (SELECT * FROM owned_lists ORDER BY id LIMIT {lists_cap}) l), '[]'::jsonb),
        'entries', COALESCE((SELECT jsonb_agg(jsonb_build_array(e.id, e.list_id, e.issue_id, e.gate, e.skipped)
                             ORDER BY e.list_id, e.position, e.id)
                             FROM (SELECT id, list_id, issue_id, gate, skipped, position FROM owned_entries ORDER BY list_id, position, id LIMIT {entries_cap}) e), '[]'::jsonb),
        'prerequisites', COALESCE((SELECT jsonb_agg(jsonb_build_array(p.id, p.source_issue_id, p.target_issue_id, p.origin, p.classification, p.provenance) ORDER BY p.id)
                                  FROM (SELECT * FROM enforced_prerequisites ORDER BY id LIMIT {prerequisites_cap}) p), '[]'::jsonb),
        'evidence', COALESCE((SELECT jsonb_agg(jsonb_build_array(v.thread_id, v.provider, v.external_id, v.entity_type) ORDER BY v.thread_id, v.provider, v.external_id, v.entity_type)
                             FROM (SELECT * FROM volume_evidence ORDER BY thread_id, provider, external_id, entity_type LIMIT {evidence_cap}) v), '[]'::jsonb),
        'overlaps', COALESCE((SELECT jsonb_agg(jsonb_build_array(o.list_id, o.continuing_provider, o.continuing_external_id, o.waiting_provider, o.waiting_external_id) ORDER BY o.id)
                             FROM (SELECT list_id, continuing_provider, continuing_external_id, waiting_provider, waiting_external_id, id FROM overlap_rows ORDER BY id LIMIT {overlaps_cap}) o), '[]'::jsonb),
        'exclusions', COALESCE((SELECT jsonb_agg(jsonb_build_array(x.issue_id, x.thread_id, x.provider, x.external_volume_id) ORDER BY x.issue_id, x.thread_id, x.provider, x.external_volume_id)
                               FROM (SELECT * FROM exclusion_rows ORDER BY issue_id, thread_id, provider, external_volume_id LIMIT {exclusions_cap}) x), '[]'::jsonb),
        'issue_volumes', COALESCE((SELECT jsonb_agg(jsonb_build_array(v.issue_id, v.provider, v.external_id) ORDER BY v.issue_id, v.provider, v.external_id)
                                  FROM (SELECT * FROM issue_volume_rows ORDER BY issue_id, provider, external_id LIMIT {issue_volumes_cap}) v), '[]'::jsonb),
        'roll_tag_filter', (SELECT jsonb_build_array(r.include_mode, r.include_ids, r.exclude_ids) FROM (
            SELECT include_mode, include_ids, exclude_ids
            FROM roll_tag_filter_row
        ) r),
        'roll_filter_issue_tag_hits', COALESCE((SELECT jsonb_agg(jsonb_build_array(h.issue_id, h.tag_id) ORDER BY h.issue_id, h.tag_id)
            FROM (SELECT issue_id, tag_id FROM roll_filter_issue_tag_hits ORDER BY issue_id, tag_id LIMIT {tag_hits_cap}) h), '[]'::jsonb),
        'snapshot_counts', jsonb_build_object(
            'threads', (SELECT count(*) FROM owned_threads),
            'issues', (SELECT count(*) FROM owned_issues),
            'lists', (SELECT count(*) FROM owned_lists),
            'entries', (SELECT count(*) FROM owned_entries),
            'prerequisites', (SELECT count(*) FROM enforced_prerequisites),
            'evidence', (SELECT count(*) FROM volume_evidence),
            'overlaps', (SELECT count(*) FROM overlap_rows),
            'exclusions', (SELECT count(*) FROM exclusion_rows),
            'issue_volumes', (SELECT count(*) FROM issue_volume_rows),
            'roll_filter_issue_tag_hits', (SELECT count(*) FROM roll_filter_issue_tag_hits)
        ),
        'release_context', (SELECT to_jsonb(r) FROM release_context r)
    ) AS value
)"#,
        threads_cap = MAX_SNAPSHOT_THREADS,
        issues_cap = MAX_SNAPSHOT_ISSUES,
        lists_cap = MAX_SNAPSHOT_LISTS,
        entries_cap = MAX_SNAPSHOT_ENTRIES,
        prerequisites_cap = MAX_SNAPSHOT_PREREQUISITES,
        evidence_cap = MAX_SNAPSHOT_EVIDENCE,
        overlaps_cap = MAX_SNAPSHOT_OVERLAPS,
        exclusions_cap = MAX_SNAPSHOT_EXCLUSIONS,
        issue_volumes_cap = MAX_SNAPSHOT_ISSUE_VOLUMES,
        tag_hits_cap = MAX_SNAPSHOT_TAG_HITS,
    )
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod arc_read_tests;

#[cfg(test)]
mod provider_release_gate_tests;
#[cfg(test)]
mod release_gate_tests;
#[cfg(test)]
mod index_path_tests;
