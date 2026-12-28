//! #7783 (C6): the same 1,000-series C1 library, before and after the
//! wire change. One roll, snooze or rating used to move the reader's whole
//! library in the `to_jsonb(row)` form, key names repeated on every row and
//! two catalog columns no rule reads shipped alongside it. #7783 drops the
//! unused columns and sends each row as an array of values in a fixed order.
//!
//! The pre-change statement is the literal full-snapshot text from before
//! #7783 (the historical baseline, kept fixed). The after measurement runs
//! the production loader `option_inputs::load_option_diagnostics` inside the
//! C1 counter `db::snapshot_cost::measure`, so it accounts for the loader's
//! own statement and the exact payload bytes the counter records -- no
//! hand-copied SQL and no widened production API. The reader identity is
//! extracted from the shared fixture's authenticated request through
//! `FromRequestParts`, the same path a real route uses. Both sides run over
//! the shared deterministic fixture library (the same one every READ_ONCE
//! child measures).
//!
//! The after number is pinned as a regression budget, guarded by
//! single-projection, non-empty and whole-library row-count sanity, so a
//! degenerate, empty or truncated projection cannot slip past the byte
//! asserts: any growth of this projection for this library fails here first.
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

use axum::extract::FromRequestParts;
use comicpile_roll_service::{auth::AuthenticatedUser, db::snapshot_cost, option_inputs};
use snapshot_loads::{Library, ISSUES_PER_SERIES, SERIES};

/// The full-snapshot statement exactly as it shipped before #7783
/// (`to_jsonb(row)` projections over CTEs that carried `catalog_series_id`
/// and `catalog_issue_id`), caps substituted.
///
/// One change since: the tag hit branches read `tag_assignments_arc`,
/// because #7900 dropped the legacy table. They return the same rows.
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
    SELECT f.include_mode,
        ARRAY(SELECT tag_id FROM roll_tag_filter_tags
              WHERE user_id = f.user_id AND mode = 'include' ORDER BY tag_id) AS include_tag_ids,
        ARRAY(SELECT tag_id FROM roll_tag_filter_tags
              WHERE user_id = f.user_id AND mode = 'exclude' ORDER BY tag_id) AS exclude_tag_ids
    FROM roll_tag_filters f
    WHERE f.user_id = (SELECT user_id FROM me)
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

/// The pinned after number: a regression ceiling for the #7783 projection on
/// the fixture's 1,000-series library, not the 100 KB per-action plan target
/// (C7-C12 close that gap). Measured through the production loader
/// `option_inputs::load_option_diagnostics` under the C1 counter, not a
/// hand-copied statement.
const PINNED_WIRE_BYTES: u64 = 518_698;

#[tokio::test]
async fn full_snapshot_wire_bytes_drop_and_pin_the_new_number() {
    let library = Library::start().await;

    // Historical baseline: the literal full-snapshot text from before #7783,
    // measured with the same `octet_length(value::text)` payload accounting
    // the C1 counter uses for the projection row.
    let conn = library.state().pool.get().await.unwrap();
    let before: i64 = conn
        .query_one(PRE_CHANGE_SNAPSHOT, &[&library.user_id()])
        .await
        .unwrap()
        .get(0);
    drop(conn);

    // The reader identity a real route extracts from the authenticated
    // request, then the production loader itself under the C1 counter. This
    // measures the loader's own statement and the exact payload bytes it
    // returns; it neither hand-assembles SQL nor widens any production API.
    let request = library.request("GET", "/api/v2/auth/me", None);
    let (mut parts, _body) = request.into_parts();
    let user = AuthenticatedUser::from_request_parts(&mut parts, library.state())
        .await
        .expect("the seeded fixture reader authenticates");
    let (loaded, cost) = snapshot_cost::measure(option_inputs::load_option_diagnostics(
        library.state(),
        user,
    ))
    .await;
    let inputs = loaded.expect("the fixture library loads through the production loader");
    let after = cost.result_bytes;

    eprintln!("#7783 1,000-series library: before={before} bytes, after={after} bytes");

    // Sanity: exactly one projection statement, a non-empty payload, and the
    // whole fixture library decoded. A degenerate, empty or truncated
    // projection fails here instead of sliding past the byte asserts below.
    assert_eq!(
        cost.queries, 1,
        "the loader must issue exactly one projection statement"
    );
    assert!(
        after > 0,
        "the measured projection payload must be non-empty"
    );
    assert_eq!(
        inputs.core.threads.len(),
        SERIES as usize,
        "every fixture series must be decoded"
    );
    assert_eq!(
        inputs.core.issues.len(),
        (SERIES * ISSUES_PER_SERIES) as usize,
        "every fixture issue must be decoded"
    );
    assert_eq!(
        inputs.lists.len(),
        1,
        "the fixture reading list must be decoded"
    );
    let entries: usize = inputs.lists.iter().map(|list| list.entries.len()).sum();
    assert_eq!(
        entries, SERIES as usize,
        "every fixture list entry must be decoded"
    );

    assert!(
        (after as i64) < before,
        "the wire change must reduce bytes: before={before}, after={after}"
    );
    assert!(
        after <= PINNED_WIRE_BYTES,
        "after {after} bytes exceeds the pinned {PINNED_WIRE_BYTES} budget"
    );
}
