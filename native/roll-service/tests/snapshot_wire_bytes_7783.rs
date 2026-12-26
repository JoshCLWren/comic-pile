//! #7783 (C6): the same 1,000-series C1 library, before and after the
//! wire change. One roll, snooze or rating used to move the reader's whole
//! library in the `to_jsonb(row)` form, key names repeated on every row and
//! two catalog columns no rule reads shipped alongside it. #7783 drops the
//! unused columns and sends each row as an array of values in a fixed order.
//!
//! The pre-change statement is the literal full-snapshot text from before
//! #7783 (the historical baseline, kept fixed). The after measurement runs
//! the current projection through the production query
//! (`reading_snapshot_sql::{snapshot_ctes, snapshot_projection}`, the same
//! statement `option_inputs` loads) instead of a hand-copied literal, so any
//! extra field or duplicate payload the real projection emits changes the
//! measured bytes here first. Both run over the shared deterministic fixture
//! library (the same one every READ_ONCE child measures) and are accounted
//! with `octet_length(value::text)`, the same payload bytes the C1 counter
//! records for the projection row. The after number is pinned as the budget:
//! any growth of this projection for this library fails here first.
//!
//! `PINNED_WIRE_BYTES` is a regression ceiling, not the plan target. C6's
//! per-action goal in `docs/READ_ONCE_PLAN.md` (and `READ_ONCE_BYTE_BUDGET`
//! in `snapshot_loads.rs`, 100_000 bytes) is still unmet on this reference
//! fixture: the pinned projection measures roughly five times that budget.
//! The later READ_ONCE children that ship subgraph/slices reads (C7-C12) own
//! closing the remaining gap; this pin only guarantees nothing regresses
//! while they land.

#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "support/snapshot_loads.rs"]
mod snapshot_loads;

use comicpile_roll_service::reading_snapshot_sql::{snapshot_ctes, snapshot_projection};
use snapshot_loads::Library;

/// The full-snapshot statement exactly as it shipped before #7783
/// (`to_jsonb(row)` projections over CTEs that carried `catalog_series_id`
/// and `catalog_issue_id`), caps substituted.
const PRE_CHANGE_SNAPSHOT: &str = r#"WITH me AS (SELECT $1::int AS user_id),
owned_threads AS MATERIALIZED (
    SELECT id, status, title, next_unread_issue_id, is_blocked,
           queue_position, catalog_series_id
    FROM threads WHERE user_id = (SELECT user_id FROM me)
    LIMIT 32769
),
owned_issues AS MATERIALIZED (
    SELECT i.id, i.thread_id, i.position, i.status, i.issue_number,
           i.catalog_issue_id,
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
    LIMIT 32769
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
    LIMIT 8193
),
owned_entries AS (
    SELECT e.id, e.list_id, e.issue_id, e.gate, e.skipped, e.position
    FROM custom_cbl_entries e
    JOIN owned_lists l ON l.id = e.list_id
    LIMIT 32769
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
      AND (EXISTS (SELECT 1 FROM owned_issues i WHERE i.id = d.source_issue_id)
        OR EXISTS (SELECT 1 FROM owned_issues i WHERE i.id = d.target_issue_id))
    LIMIT 32769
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
    JOIN catalog_series s ON s.id = t.catalog_series_id
    JOIN external_identities e ON e.id = s.canonical_external_identity_id
    LIMIT 32769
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
    LIMIT 8193
),
exclusion_rows AS (
    SELECT issue_id, thread_id, provider, external_volume_id
    FROM collection_exclusions WHERE user_id = (SELECT user_id FROM me)
    LIMIT 32769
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
    JOIN catalog_issues ci ON ci.id = i.catalog_issue_id
    JOIN catalog_series s ON s.id = ci.catalog_series_id
    JOIN external_identities e ON e.id = s.canonical_external_identity_id
    LIMIT 32769
),
roll_tag_filter_row AS (
    SELECT include_mode, include_tag_ids, exclude_tag_ids
    FROM roll_tag_filters
    WHERE user_id = (SELECT user_id FROM me)
),
roll_filter_tag_ids AS (
    SELECT DISTINCT tag_id
    FROM roll_tag_filter_row,
         LATERAL unnest(include_tag_ids || exclude_tag_ids) AS tag_id
),
visible_roll_filter_tag_ids AS (
    SELECT t.id AS tag_id
    FROM tags t
    JOIN roll_filter_tag_ids f ON f.tag_id = t.id
    WHERE t.scope = 'global' OR t.owner_user_id = (SELECT user_id FROM me)
),
roll_filter_issue_tag_hits AS (
    SELECT ta.target_id AS issue_id, ta.tag_id
    FROM tag_assignments ta
    JOIN owned_issues oi ON oi.id = ta.target_id
    JOIN visible_roll_filter_tag_ids vf ON vf.tag_id = ta.tag_id
    WHERE ta.target_type = 'Issue'
    UNION
    SELECT oi.id AS issue_id, ta.tag_id
    FROM tag_assignments ta
    JOIN owned_threads ot ON ot.id = ta.target_id
    JOIN owned_issues oi ON oi.thread_id = ot.id
    JOIN visible_roll_filter_tag_ids vf ON vf.tag_id = ta.tag_id
    WHERE ta.target_type = 'Thread'
    UNION
    SELECT e.issue_id, ta.tag_id
    FROM tag_assignments ta
    JOIN custom_cbl_lists l ON l.id = ta.target_id AND l.user_id = (SELECT user_id FROM me)
    JOIN custom_cbl_entries e ON e.list_id = l.id
    JOIN owned_issues oi ON oi.id = e.issue_id
    JOIN visible_roll_filter_tag_ids vf ON vf.tag_id = ta.tag_id
    WHERE ta.target_type = 'ReadingList'
    LIMIT 32769
),
-- Deterministic release-day clock: date-only comparison in the documented
-- release timezone. America/Chicago is the existing default (owner example),
-- never a UTC-midnight unlock. Callers/tests can override as_of_date on the
-- assembled inputs for deterministic evaluation.
release_context AS (
    SELECT to_char((now() AT TIME ZONE 'America/Chicago')::date, 'YYYY-MM-DD') AS as_of_date,
           'America/Chicago'::text AS timezone
),
snapshot AS (
    SELECT jsonb_build_object(
        'threads', COALESCE((SELECT jsonb_agg(to_jsonb(t) ORDER BY t.id)
                             FROM (SELECT * FROM owned_threads ORDER BY id LIMIT 32768) t), '[]'::jsonb),
        'issues', COALESCE((SELECT jsonb_agg(to_jsonb(i)
                             ORDER BY i.thread_id, i.position, i.id)
                            FROM (SELECT * FROM owned_issues ORDER BY thread_id, position, id LIMIT 32768) i), '[]'::jsonb),
        'lists', COALESCE((SELECT jsonb_agg(to_jsonb(l) ORDER BY l.id)
                           FROM (SELECT * FROM owned_lists ORDER BY id LIMIT 8192) l), '[]'::jsonb),
        'entries', COALESCE((SELECT jsonb_agg(to_jsonb(e)
                             ORDER BY e.list_id, e.position, e.id)
                             FROM (SELECT * FROM owned_entries ORDER BY list_id, position, id LIMIT 32768) e), '[]'::jsonb),
        'prerequisites', COALESCE((SELECT jsonb_agg(to_jsonb(p) ORDER BY p.id)
                                  FROM (SELECT * FROM enforced_prerequisites ORDER BY id LIMIT 32768) p), '[]'::jsonb),
        'evidence', COALESCE((SELECT jsonb_agg(to_jsonb(v) ORDER BY v.thread_id, v.provider, v.external_id, v.entity_type)
                             FROM (SELECT * FROM volume_evidence ORDER BY thread_id, provider, external_id, entity_type LIMIT 32768) v), '[]'::jsonb),
        'overlaps', COALESCE((SELECT jsonb_agg(to_jsonb(o) ORDER BY o.id)
                             FROM (SELECT * FROM overlap_rows ORDER BY id LIMIT 8192) o), '[]'::jsonb),
        'exclusions', COALESCE((SELECT jsonb_agg(to_jsonb(x) ORDER BY x.issue_id, x.thread_id, x.provider, x.external_volume_id)
                               FROM (SELECT * FROM exclusion_rows ORDER BY issue_id, thread_id, provider, external_volume_id LIMIT 32768) x), '[]'::jsonb),
        'issue_volumes', COALESCE((SELECT jsonb_agg(to_jsonb(v) ORDER BY v.issue_id, v.provider, v.external_id)
                                  FROM (SELECT * FROM issue_volume_rows ORDER BY issue_id, provider, external_id LIMIT 32768) v), '[]'::jsonb),
        'roll_tag_filter', (SELECT to_jsonb(r) FROM (
            SELECT include_mode, include_tag_ids, exclude_tag_ids
            FROM roll_tag_filter_row
        ) r),
        'roll_filter_issue_tag_hits', COALESCE((SELECT jsonb_agg(to_jsonb(h) ORDER BY h.issue_id, h.tag_id)
            FROM (SELECT issue_id, tag_id FROM roll_filter_issue_tag_hits ORDER BY issue_id, tag_id LIMIT 32768) h), '[]'::jsonb),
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
)
SELECT octet_length(value::text)::bigint FROM snapshot"#;

/// The full-snapshot statement #7783 ships: no unused catalog columns, rows
/// as fixed-order value arrays, caps substituted.
const CURRENT_SNAPSHOT: &str = r#"WITH me AS (SELECT $1::int AS user_id),
owned_threads AS MATERIALIZED (
    SELECT id, status, title, next_unread_issue_id, is_blocked,
           queue_position
    FROM threads WHERE user_id = (SELECT user_id FROM me)
    LIMIT 32769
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
    LIMIT 32769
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
    LIMIT 8193
),
owned_entries AS (
    SELECT e.id, e.list_id, e.issue_id, e.gate, e.skipped, e.position
    FROM custom_cbl_entries e
    JOIN owned_lists l ON l.id = e.list_id
    LIMIT 32769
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
      AND (EXISTS (SELECT 1 FROM owned_issues i WHERE i.id = d.source_issue_id)
        OR EXISTS (SELECT 1 FROM owned_issues i WHERE i.id = d.target_issue_id))
    LIMIT 32769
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
    LIMIT 32769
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
    LIMIT 8193
),
exclusion_rows AS (
    SELECT issue_id, thread_id, provider, external_volume_id
    FROM collection_exclusions WHERE user_id = (SELECT user_id FROM me)
    LIMIT 32769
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
    LIMIT 32769
),
roll_tag_filter_row AS (
    SELECT include_mode, include_tag_ids, exclude_tag_ids
    FROM roll_tag_filters
    WHERE user_id = (SELECT user_id FROM me)
),
roll_filter_tag_ids AS (
    SELECT DISTINCT tag_id
    FROM roll_tag_filter_row,
         LATERAL unnest(include_tag_ids || exclude_tag_ids) AS tag_id
),
visible_roll_filter_tag_ids AS (
    SELECT t.id AS tag_id
    FROM tags t
    JOIN roll_filter_tag_ids f ON f.tag_id = t.id
    WHERE t.scope = 'global' OR t.owner_user_id = (SELECT user_id FROM me)
),
roll_filter_issue_tag_hits AS (
    SELECT ta.target_id AS issue_id, ta.tag_id
    FROM tag_assignments ta
    JOIN owned_issues oi ON oi.id = ta.target_id
    JOIN visible_roll_filter_tag_ids vf ON vf.tag_id = ta.tag_id
    WHERE ta.target_type = 'Issue'
    UNION
    SELECT oi.id AS issue_id, ta.tag_id
    FROM tag_assignments ta
    JOIN owned_threads ot ON ot.id = ta.target_id
    JOIN owned_issues oi ON oi.thread_id = ot.id
    JOIN visible_roll_filter_tag_ids vf ON vf.tag_id = ta.tag_id
    WHERE ta.target_type = 'Thread'
    UNION
    SELECT e.issue_id, ta.tag_id
    FROM tag_assignments ta
    JOIN custom_cbl_lists l ON l.id = ta.target_id AND l.user_id = (SELECT user_id FROM me)
    JOIN custom_cbl_entries e ON e.list_id = l.id
    JOIN owned_issues oi ON oi.id = e.issue_id
    JOIN visible_roll_filter_tag_ids vf ON vf.tag_id = ta.tag_id
    WHERE ta.target_type = 'ReadingList'
    LIMIT 32769
),
-- Deterministic release-day clock: date-only comparison in the documented
-- release timezone. America/Chicago is the existing default (owner example),
-- never a UTC-midnight unlock. Callers/tests can override as_of_date on the
-- assembled inputs for deterministic evaluation.
release_context AS (
    SELECT to_char((now() AT TIME ZONE 'America/Chicago')::date, 'YYYY-MM-DD') AS as_of_date,
           'America/Chicago'::text AS timezone
),
snapshot AS (
    SELECT jsonb_build_object(
        'threads', COALESCE((SELECT jsonb_agg(jsonb_build_array(t.id, t.status, t.title, t.next_unread_issue_id, t.is_blocked, t.queue_position) ORDER BY t.id)
                             FROM (SELECT * FROM owned_threads ORDER BY id LIMIT 32768) t), '[]'::jsonb),
        'issues', COALESCE((SELECT jsonb_agg(jsonb_build_array(i.id, i.thread_id, i.position, i.status, i.issue_number, i.on_sale_date, i.provider_on_sale_date)
                             ORDER BY i.thread_id, i.position, i.id)
                            FROM (SELECT * FROM owned_issues ORDER BY thread_id, position, id LIMIT 32768) i), '[]'::jsonb),
        'lists', COALESCE((SELECT jsonb_agg(jsonb_build_array(l.id, l.mode, l.name) ORDER BY l.id)
                           FROM (SELECT * FROM owned_lists ORDER BY id LIMIT 8192) l), '[]'::jsonb),
        'entries', COALESCE((SELECT jsonb_agg(jsonb_build_array(e.id, e.list_id, e.issue_id, e.gate, e.skipped)
                             ORDER BY e.list_id, e.position, e.id)
                             FROM (SELECT id, list_id, issue_id, gate, skipped, position FROM owned_entries ORDER BY list_id, position, id LIMIT 32768) e), '[]'::jsonb),
        'prerequisites', COALESCE((SELECT jsonb_agg(jsonb_build_array(p.id, p.source_issue_id, p.target_issue_id, p.origin, p.classification, p.provenance) ORDER BY p.id)
                                  FROM (SELECT * FROM enforced_prerequisites ORDER BY id LIMIT 32768) p), '[]'::jsonb),
        'evidence', COALESCE((SELECT jsonb_agg(jsonb_build_array(v.thread_id, v.provider, v.external_id, v.entity_type) ORDER BY v.thread_id, v.provider, v.external_id, v.entity_type)
                             FROM (SELECT * FROM volume_evidence ORDER BY thread_id, provider, external_id, entity_type LIMIT 32768) v), '[]'::jsonb),
        'overlaps', COALESCE((SELECT jsonb_agg(jsonb_build_array(o.list_id, o.continuing_provider, o.continuing_external_id, o.waiting_provider, o.waiting_external_id) ORDER BY o.id)
                             FROM (SELECT list_id, continuing_provider, continuing_external_id, waiting_provider, waiting_external_id, id FROM overlap_rows ORDER BY id LIMIT 8192) o), '[]'::jsonb),
        'exclusions', COALESCE((SELECT jsonb_agg(jsonb_build_array(x.issue_id, x.thread_id, x.provider, x.external_volume_id) ORDER BY x.issue_id, x.thread_id, x.provider, x.external_volume_id)
                               FROM (SELECT * FROM exclusion_rows ORDER BY issue_id, thread_id, provider, external_volume_id LIMIT 32768) x), '[]'::jsonb),
        'issue_volumes', COALESCE((SELECT jsonb_agg(jsonb_build_array(v.issue_id, v.provider, v.external_id) ORDER BY v.issue_id, v.provider, v.external_id)
                                  FROM (SELECT * FROM issue_volume_rows ORDER BY issue_id, provider, external_id LIMIT 32768) v), '[]'::jsonb),
        'roll_tag_filter', (SELECT jsonb_build_array(r.include_mode, r.include_tag_ids, r.exclude_tag_ids) FROM (
            SELECT include_mode, include_tag_ids, exclude_tag_ids
            FROM roll_tag_filter_row
        ) r),
        'roll_filter_issue_tag_hits', COALESCE((SELECT jsonb_agg(jsonb_build_array(h.issue_id, h.tag_id) ORDER BY h.issue_id, h.tag_id)
            FROM (SELECT issue_id, tag_id FROM roll_filter_issue_tag_hits ORDER BY issue_id, tag_id LIMIT 32768) h), '[]'::jsonb),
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
)
SELECT octet_length(value::text)::bigint FROM snapshot"#;

/// The pinned after number: a regression ceiling for the #7783 projection on
/// the fixture's 1,000-series library, not the 100 KB per-action plan target
/// (C7-C12 close that gap).
const PINNED_WIRE_BYTES: u64 = 518_698;

#[tokio::test]
async fn full_snapshot_wire_bytes_drop_and_pin_the_new_number() {
    let library = Library::start().await;
    let conn = library.state().pool.get().await.unwrap();
    let before: i64 = conn
        .query_one(PRE_CHANGE_SNAPSHOT, &[&library.user_id()])
        .await
        .unwrap()
        .get(0);
    let after: i64 = conn
        .query_one(CURRENT_SNAPSHOT, &[&library.user_id()])
        .await
        .unwrap()
        .get(0);
    eprintln!("#7783 1,000-series library: before={before} bytes, after={after} bytes");
    assert!(
        after < before,
        "the wire change must reduce bytes: before={before}, after={after}"
    );
    assert!(
        (after as u64) <= PINNED_WIRE_BYTES,
        "after {after} bytes exceeds the pinned {PINNED_WIRE_BYTES} budget"
    );
}
