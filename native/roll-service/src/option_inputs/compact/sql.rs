//! Owner-scoped SQL for the compact Reading List snapshot (#7785).
//!
//! Same single-statement shape as [`crate::reading_snapshot_sql`]: the caller
//! declares the `me` CTE and embeds the `snapshot` CTE in its own `SELECT`.
//! Two exact reductions keep the result small:
//!
//! 1. **Trim.** A series that no Reading List, prerequisite or exclusion
//!    touches has only its own chain, so it can neither block nor be blocked
//!    by another series. Only its next unread issue is returned.
//! 2. **Compact.** Issues and entries are returned as ordered, delta-encoded
//!    integers for each series and list, not as a labelled object for each row.
//!
//! Every filter below errs towards returning more. The exact rules stay in
//! Rust, in the assembly and evaluator the full snapshot uses.
use crate::reading_constraints::{
    MAX_SNAPSHOT_ENTRIES, MAX_SNAPSHOT_EVIDENCE, MAX_SNAPSHOT_EXCLUSIONS, MAX_SNAPSHOT_ISSUES,
    MAX_SNAPSHOT_ISSUE_VOLUMES, MAX_SNAPSHOT_LISTS, MAX_SNAPSHOT_OVERLAPS,
    MAX_SNAPSHOT_PREREQUISITES, MAX_SNAPSHOT_TAG_HITS, MAX_SNAPSHOT_THREADS,
};
use crate::reading_snapshot_sql::{
    CONFIRMED_PROVIDER_STORE_DATE_SQL, LEGACY_CANONICAL_NOTE_PREFIX, LEGACY_CBL_NOTE_PREFIX,
};

/// A loose volume key: two identities that `normalize_volume` treats as equal
/// always share it, so filtering by it can only keep too much, never too
/// little. Rust still makes the exact comparison.
fn loose_volume_key(column: &str) -> String {
    format!(
        "ltrim(regexp_replace(regexp_replace({column}, '[^0-9A-Za-z-]', '', 'g'), '^4050-', ''), '0')"
    )
}

/// The compact snapshot CTEs, ending in `snapshot(value jsonb)`.
pub(crate) fn compact_snapshot_ctes() -> String {
    compact_ctes(&Scope::LIBRARY)
}

/// [`compact_snapshot_ctes`] narrowed to the series that can bear on issue
/// `$2` (#8383): its own series, and every series joined to it through any
/// chain of shared Reading Lists and prerequisites. No rule reaches outside
/// that connected set, so the evaluator answers as it does on the whole
/// library, and unrelated series add no bytes. The caps still count the whole
/// library. An issue the reader does not own selects nothing.
pub(super) fn compact_snapshot_ctes_around_issue() -> String {
    compact_ctes(&Scope::AROUND_ISSUE)
}

/// Which owned rows the snapshot returns.
struct Scope {
    /// Name prefix of the CTEs that read everything the reader owns.
    base: &'static str,
    /// Name of the CTE that reads every enforced prerequisite.
    prerequisites: &'static str,
    /// CTEs that narrow the base rows to the `owned_*` names used below.
    narrowing: &'static str,
    /// Extra filter on the reader's exclusions.
    exclusions: &'static str,
    /// One more `UNION SELECT` of issue ids for `linked_issues`.
    also_linked: &'static str,
}

impl Scope {
    const LIBRARY: Self = Self {
        base: "owned",
        prerequisites: "enforced_prerequisites",
        narrowing: "",
        exclusions: "",
        also_linked: "",
    };

    /// `graph_links` joins each series to the lists it appears in (negative
    /// ids) and to the series at the other end of its prerequisites, in both
    /// directions, so `scope` is the connected component of the rated series.
    const AROUND_ISSUE: Self = Self {
        base: "library",
        prerequisites: "library_prerequisites",
        narrowing: r#"graph_edges AS MATERIALIZED (
    SELECT i.thread_id AS a, -e.list_id AS b
    FROM library_entries e JOIN library_issues i ON i.id = e.issue_id
    UNION
    SELECT s.thread_id, t.thread_id
    FROM library_prerequisites d
    JOIN library_issues s ON s.id = d.source_issue_id
    JOIN library_issues t ON t.id = d.target_issue_id
),
graph_links AS MATERIALIZED (
    SELECT a, b FROM graph_edges UNION ALL SELECT b, a FROM graph_edges
),
scope(node) AS (
    SELECT thread_id FROM library_issues WHERE id = $2
    UNION
    SELECT l.b FROM scope s JOIN graph_links l ON l.a = s.node
),
owned_threads AS MATERIALIZED (
    SELECT * FROM library_threads WHERE id IN (SELECT node FROM scope)
),
owned_issues AS MATERIALIZED (
    SELECT * FROM library_issues WHERE thread_id IN (SELECT node FROM scope)
),
owned_lists AS MATERIALIZED (
    SELECT * FROM library_lists WHERE -id IN (SELECT node FROM scope)
),
owned_entries AS MATERIALIZED (
    SELECT * FROM library_entries WHERE list_id IN (SELECT id FROM owned_lists)
),
enforced_prerequisites AS MATERIALIZED (
    SELECT * FROM library_prerequisites
    WHERE source_issue_id IN (SELECT id FROM owned_issues)
       OR target_issue_id IN (SELECT id FROM owned_issues)
),
"#,
        exclusions: r#"
      AND (external_volume_id IS NOT NULL
           OR issue_id IN (SELECT id FROM owned_issues)
           OR thread_id IN (SELECT id FROM owned_threads))"#,
        also_linked: "UNION SELECT $2::int",
    };
}

fn compact_ctes(scope: &Scope) -> String {
    format!(
        r#"release_day AS (
    SELECT (now() AT TIME ZONE 'America/Chicago')::date AS today
),
{base}_threads AS MATERIALIZED (
    SELECT id, status, queue_position
    FROM threads WHERE user_id = (SELECT user_id FROM me)
    LIMIT {threads_probe}
),
{base}_issues AS MATERIALIZED (
    SELECT i.id, i.thread_id, i.position, i.status, i.on_sale_date
    FROM issues i JOIN {base}_threads t ON t.id = i.thread_id
    WHERE i.merged_into_issue_id IS NULL
    LIMIT {issues_probe}
),
{base}_lists AS MATERIALIZED (
    SELECT id, mode FROM custom_cbl_lists
    WHERE user_id = (SELECT user_id FROM me)
    LIMIT {lists_probe}
),
{base}_entries AS MATERIALIZED (
    SELECT e.id, e.list_id, e.issue_id, e.gate, e.skipped, e.position
    FROM custom_cbl_entries e JOIN {base}_lists l ON l.id = e.list_id
    LIMIT {entries_probe}
),
{prerequisites} AS MATERIALIZED (
    SELECT d.id, d.source_issue_id, d.target_issue_id, d.origin
    FROM dependencies d
    WHERE (d.origin = 'reader'
           OR (d.origin IS NULL
               AND (d.note IS NULL
                    OR (d.note NOT LIKE '{LEGACY_CBL_NOTE_PREFIX}%'
                        AND d.note NOT LIKE '{LEGACY_CANONICAL_NOTE_PREFIX}%'))))
      -- #7887: one indexed lookup per edge end, never a scan of every reader's rows.
      AND d.id IN (
          SELECT ds.id FROM {base}_issues i
          JOIN dependencies ds ON ds.source_issue_id = i.id
          UNION
          SELECT dt.id FROM {base}_issues i
          JOIN dependencies dt ON dt.target_issue_id = i.id
      )
    LIMIT {prerequisites_probe}
),
{narrowing}overlap_rows AS MATERIALIZED (
    SELECT d.list_id, c.provider AS continuing_provider,
           c.external_id AS continuing_external_id,
           w.provider AS waiting_provider, w.external_id AS waiting_external_id
    FROM custom_cbl_overlap_decisions d
    JOIN external_identities c ON c.id = d.continuing_external_identity_id
    JOIN external_identities w ON w.id = d.waiting_external_identity_id
    JOIN owned_lists l ON l.id = d.list_id
    WHERE d.user_id = (SELECT user_id FROM me)
    LIMIT {overlaps_probe}
),
exclusion_rows AS MATERIALIZED (
    SELECT issue_id, thread_id, provider, external_volume_id
    FROM collection_exclusions WHERE user_id = (SELECT user_id FROM me){exclusions}
    LIMIT {exclusions_probe}
),
excluded_volume_keys AS MATERIALIZED (
    SELECT DISTINCT {excluded_key} AS volume_key
    FROM exclusion_rows WHERE external_volume_id IS NOT NULL
),
volume_evidence AS MATERIALIZED (
    SELECT v.*, {evidence_key} IN (SELECT volume_key FROM excluded_volume_keys) AS may_exclude
    FROM (
        SELECT t.id AS thread_id, e.provider, e.external_id, e.entity_type
        FROM owned_threads t
        JOIN thread_external_series_mappings m
          ON m.thread_id = t.id AND m.status = 'confirmed'
        JOIN external_identities e ON e.id = m.external_identity_id
        UNION ALL
        SELECT t.id AS thread_id, e.provider, e.external_id, e.entity_type
        FROM owned_threads t
        JOIN threads th ON th.id = t.id
        JOIN catalog_series s ON s.id = th.catalog_series_id
        JOIN external_identities e ON e.id = s.canonical_external_identity_id
    ) v
    LIMIT {evidence_probe}
),
-- Issue evidence matters only when it can match an exclusion. Series mappings
-- are absent here because `volume_evidence` already excludes the whole thread.
issue_volume_rows AS MATERIALIZED (
    SELECT v.issue_id, v.provider, v.external_id
    FROM (
        SELECT i.id AS issue_id, ei.provider, evidence.external_id
        FROM owned_issues i
        JOIN issue_external_identity_mappings m
          ON m.issue_id = i.id AND m.status = 'confirmed'
        JOIN external_identities ei ON ei.id = m.external_identity_id
        -- #7578: same typed volume read as the full snapshot.
        LEFT JOIN comicvine_issues cvi ON cvi.external_identity_id = ei.id
        CROSS JOIN LATERAL (VALUES
            (CASE WHEN ei.entity_type = 'series' THEN ei.external_id ELSE NULL END),
            (cvi.volume_comicvine_id::text)
        ) evidence(external_id)
        WHERE EXISTS (SELECT 1 FROM excluded_volume_keys)
        UNION
        SELECT i.id AS issue_id, e.provider, e.external_id
        FROM owned_issues i
        JOIN issues ii ON ii.id = i.id
        JOIN catalog_issues ci ON ci.id = ii.catalog_issue_id
        JOIN catalog_series s ON s.id = ci.catalog_series_id
        JOIN external_identities e ON e.id = s.canonical_external_identity_id
        WHERE EXISTS (SELECT 1 FROM excluded_volume_keys)
    ) v
    WHERE {evidence_key} IN (SELECT volume_key FROM excluded_volume_keys)
    LIMIT {issue_volumes_probe}
),
linked_issues AS (
    SELECT issue_id FROM owned_entries
    UNION SELECT source_issue_id FROM enforced_prerequisites
    UNION SELECT target_issue_id FROM enforced_prerequisites
    UNION SELECT issue_id FROM exclusion_rows WHERE issue_id IS NOT NULL
    UNION SELECT issue_id FROM issue_volume_rows
    {also_linked}
),
-- An issue that is neither read nor unread blocks its series without being
-- its next issue, so that series keeps its whole chain too.
linked_threads AS MATERIALIZED (
    SELECT i.thread_id FROM owned_issues i JOIN linked_issues l ON l.issue_id = i.id
    UNION SELECT thread_id FROM exclusion_rows WHERE thread_id IS NOT NULL
    UNION SELECT thread_id FROM volume_evidence WHERE may_exclude
    UNION SELECT thread_id FROM owned_issues WHERE status NOT IN ('read', 'unread')
),
kept_issues AS MATERIALIZED (
    SELECT r.id, r.thread_id, r.position, r.status, r.on_sale_date,
           r.id - COALESCE(lag(r.id) OVER (
               PARTITION BY r.thread_id ORDER BY r.position, r.id), 0) AS step
    FROM (
        SELECT i.*, l.thread_id IS NOT NULL AS linked,
               row_number() OVER (PARTITION BY i.thread_id, i.status
                                  ORDER BY i.position, i.id) AS status_rank
        FROM owned_issues i LEFT JOIN linked_threads l ON l.thread_id = i.thread_id
    ) r
    WHERE r.linked OR (r.status = 'unread' AND r.status_rank = 1)
),
-- One thread always survives, so an empty pool can tell "no series" from
-- "every series is read".
thread_records AS (
    SELECT t.id, t.status,
           concat_ws(',', t.id, t.queue_position,
               string_agg((k.step::bigint * 4 + CASE k.status
                   WHEN 'unread' THEN 0 WHEN 'read' THEN 1 ELSE 2 END)::text,
                   ',' ORDER BY k.position, k.id)) AS record
    FROM owned_threads t LEFT JOIN kept_issues k ON k.thread_id = t.id
    WHERE k.id IS NOT NULL OR t.id = (SELECT min(id) FROM owned_threads)
    GROUP BY t.id, t.status, t.queue_position
),
entry_steps AS (
    SELECT e.*, e.issue_id - COALESCE(lag(e.issue_id) OVER (
               PARTITION BY e.list_id ORDER BY e.position, e.id), 0) AS step
    FROM owned_entries e
),
release_dates AS (
    SELECT k.id, k.reader_date, k.provider_date
    FROM (
        SELECT i.id, to_char(i.on_sale_date, 'YYYY-MM-DD') AS reader_date,
               CASE WHEN i.on_sale_date IS NULL
                    THEN {CONFIRMED_PROVIDER_STORE_DATE_SQL} END AS provider_date
        FROM kept_issues i
        WHERE i.status = 'unread'
          AND (i.on_sale_date IS NULL OR i.on_sale_date > (SELECT today FROM release_day))
    ) k
    -- Only a future date gates an issue. A provider value is dropped only when
    -- it starts with a day that is past in every time zone.
    WHERE k.reader_date IS NOT NULL
       OR (k.provider_date IS NOT NULL
           AND NOT (btrim(k.provider_date) ~ '^[0-9]{{4}}-[0-9]{{2}}-[0-9]{{2}}'
                    AND left(btrim(k.provider_date), 10)
                        < to_char((SELECT today FROM release_day) - 1, 'YYYY-MM-DD')))
),
-- #7896: read filter tag ids from the join table and assignment targets from
-- the exclusive arc, projecting the same synthetic target_type/target_id wire
-- values the Rust assembly expects.
roll_tag_filter_row AS MATERIALIZED (
    SELECT f.include_mode,
           ARRAY(SELECT t.tag_id FROM roll_tag_filter_tags t
                 WHERE t.user_id = f.user_id AND t.mode = 'include'
                 ORDER BY t.tag_id) AS include_ids,
           ARRAY(SELECT t.tag_id FROM roll_tag_filter_tags t
                 WHERE t.user_id = f.user_id AND t.mode = 'exclude'
                 ORDER BY t.tag_id) AS exclude_ids
    FROM roll_tag_filters f WHERE f.user_id = (SELECT user_id FROM me)
),
visible_filter_tags AS MATERIALIZED (
    SELECT t.id AS tag_id FROM tags t
    WHERE t.id IN (SELECT tag_id FROM roll_tag_filter_tags
                   WHERE user_id = (SELECT user_id FROM me))
      AND (t.scope = 'global' OR t.owner_user_id = (SELECT user_id FROM me))
),
filter_assignments AS MATERIALIZED (
    SELECT 'Issue'::text AS target_type, ta.issue_id AS target_id, ta.tag_id
    FROM tag_assignments_arc ta
    JOIN visible_filter_tags v ON v.tag_id = ta.tag_id
    WHERE ta.issue_id IS NOT NULL
    UNION ALL
    SELECT 'Thread'::text, ta.thread_id, ta.tag_id
    FROM tag_assignments_arc ta
    JOIN visible_filter_tags v ON v.tag_id = ta.tag_id
    WHERE ta.thread_id IS NOT NULL
    UNION ALL
    SELECT 'ReadingList'::text, ta.custom_cbl_list_id, ta.tag_id
    FROM tag_assignments_arc ta
    JOIN visible_filter_tags v ON v.tag_id = ta.tag_id
    WHERE ta.custom_cbl_list_id IS NOT NULL
),
-- Counted for each issue, as in the full snapshot, so both refuse the same reads.
issue_tag_hits AS MATERIALIZED (
    SELECT i.id AS issue_id, ta.tag_id
    FROM filter_assignments ta JOIN owned_issues i ON i.id = ta.target_id
    WHERE ta.target_type = 'Issue'
    UNION
    SELECT i.id, ta.tag_id
    FROM filter_assignments ta JOIN owned_issues i ON i.thread_id = ta.target_id
    WHERE ta.target_type = 'Thread'
    UNION
    SELECT i.id, ta.tag_id
    FROM filter_assignments ta
    JOIN owned_entries e ON e.list_id = ta.target_id
    JOIN owned_issues i ON i.id = e.issue_id
    WHERE ta.target_type = 'ReadingList'
    LIMIT {tag_hits_probe}
),
-- Returned for each tagged issue, series or list. Rust expands them to issues.
-- A read over the cap returns none: its count already refuses it.
tag_hits AS (
    SELECT ta.target_type, ta.target_id, ta.tag_id
    FROM filter_assignments ta
    WHERE (SELECT count(*) FROM issue_tag_hits) < {tag_hits_probe}
      AND ((ta.target_type = 'Issue'
           AND ta.target_id IN (SELECT id FROM kept_issues WHERE status = 'unread'))
       OR (ta.target_type = 'Thread' AND ta.target_id IN (SELECT thread_id FROM kept_issues))
       OR (ta.target_type = 'ReadingList' AND ta.target_id IN (SELECT id FROM owned_lists)))
),
snapshot AS (
    SELECT jsonb_build_object(
        'threads', COALESCE((SELECT jsonb_object_agg(s.status, s.records) FROM (
            SELECT status, string_agg(record, '|' ORDER BY id) AS records
            FROM thread_records GROUP BY status) s), '{{}}'::jsonb),
        'lists', COALESCE((SELECT jsonb_agg(jsonb_build_array(l.id, l.mode, COALESCE((
                SELECT string_agg((e.step::bigint * 2 + e.skipped::int)::text, ','
                                  ORDER BY e.position, e.id)
                FROM entry_steps e WHERE e.list_id = l.id), '')) ORDER BY l.id)
            FROM owned_lists l), '[]'::jsonb),
        'gates', COALESCE((SELECT jsonb_agg(jsonb_build_array(list_id, issue_id, gate))
            FROM owned_entries WHERE gate <> 'none'), '[]'::jsonb),
        'dangling_entries', COALESCE((SELECT jsonb_agg(
                jsonb_build_array(e.list_id, e.issue_id, e.id))
            FROM owned_entries e
            WHERE NOT EXISTS (SELECT 1 FROM owned_issues i WHERE i.id = e.issue_id)),
            '[]'::jsonb),
        'prerequisites', COALESCE((SELECT string_agg(concat_ws(',', id, source_issue_id,
                target_issue_id, (origin IS NOT NULL)::int), '|' ORDER BY id)
            FROM enforced_prerequisites), ''),
        'evidence', COALESCE((SELECT jsonb_agg(jsonb_build_array(
                v.thread_id, v.provider, v.external_id, v.entity_type))
            FROM volume_evidence v
            WHERE v.may_exclude OR v.thread_id IN (
                SELECT i.thread_id FROM overlap_rows o
                JOIN owned_entries e ON e.list_id = o.list_id
                JOIN owned_issues i ON i.id = e.issue_id)), '[]'::jsonb),
        'overlaps', COALESCE((SELECT jsonb_agg(jsonb_build_array(o.list_id, o.continuing_provider, o.continuing_external_id, o.waiting_provider, o.waiting_external_id)) FROM overlap_rows o), '[]'::jsonb),
        'exclusions', COALESCE((SELECT jsonb_agg(jsonb_build_array(x.issue_id, x.thread_id, x.provider, x.external_volume_id)) FROM exclusion_rows x),
            '[]'::jsonb),
        'issue_volumes', COALESCE((SELECT jsonb_agg(jsonb_build_array(
                issue_id, provider, external_id)) FROM issue_volume_rows), '[]'::jsonb),
        'release_dates', COALESCE((SELECT jsonb_agg(jsonb_build_array(
                id, reader_date, provider_date)) FROM release_dates), '[]'::jsonb),
        'roll_tag_filter', (SELECT jsonb_build_array(f.include_mode, f.include_ids, f.exclude_ids) FROM roll_tag_filter_row f),
        'tag_hits', COALESCE((SELECT jsonb_agg(jsonb_build_array(
                target_type, target_id, tag_id)) FROM tag_hits), '[]'::jsonb),
        'snapshot_counts', jsonb_build_object(
            'threads', (SELECT count(*) FROM {base}_threads),
            'issues', (SELECT count(*) FROM {base}_issues),
            'lists', (SELECT count(*) FROM {base}_lists),
            'entries', (SELECT count(*) FROM {base}_entries),
            'prerequisites', (SELECT count(*) FROM {prerequisites}),
            'evidence', (SELECT count(*) FROM volume_evidence),
            'overlaps', (SELECT count(*) FROM overlap_rows),
            'exclusions', (SELECT count(*) FROM exclusion_rows),
            'issue_volumes', (SELECT count(*) FROM issue_volume_rows),
            'roll_filter_issue_tag_hits', (SELECT count(*) FROM issue_tag_hits)
        ),
        'release_context', (SELECT jsonb_build_object(
            'as_of_date', to_char(today, 'YYYY-MM-DD'),
            'timezone', 'America/Chicago') FROM release_day)
    ) AS value
)"#,
        base = scope.base,
        prerequisites = scope.prerequisites,
        narrowing = scope.narrowing,
        exclusions = scope.exclusions,
        also_linked = scope.also_linked,
        excluded_key = loose_volume_key("external_volume_id"),
        evidence_key = loose_volume_key("v.external_id"),
        // One row past each cap, as in the full snapshot: a count of cap + 1
        // rejects the read instead of evaluating a truncated graph.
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
