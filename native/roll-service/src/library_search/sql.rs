//! Single-statement SQL for the read-only library search resource.
//!
//! Both statements expand the viewer's owned library, at most one confirmed
//! ComicVine identity per issue, the credit arrays inside that identity's
//! metadata, and the effective tag inheritance set in one statement. There is
//! no per-issue round trip and no provider call.

use std::sync::LazyLock;

// `$1` is the viewer id. The owner join is the only route to another reader's
// rows, so every projection is owner-scoped by construction. The window
// function replaces the per-issue LATERAL join with a single pass over the
// confirmed mappings, dramatically improving performance on large libraries.
const OWNED_CTE: &str = r#"
WITH owned AS (
  SELECT i.id, i.thread_id, t.title AS thread_title, t.queue_position,
         t.status AS thread_status,
         COALESCE(confirmed.metadata, '{}'::jsonb) AS metadata
  FROM issues i
  JOIN threads t ON t.id = i.thread_id AND t.user_id = $1
  LEFT JOIN (
    SELECT iem.issue_id, ei.metadata_json::jsonb AS metadata,
           ROW_NUMBER() OVER (PARTITION BY iem.issue_id ORDER BY iem.confidence DESC NULLS LAST, ei.id) AS rn
    FROM issue_external_identity_mappings iem
    JOIN external_identities ei ON ei.id = iem.external_identity_id
      AND ei.provider = 'comicvine' AND ei.entity_type = 'issue'
    WHERE iem.status = 'confirmed'
  ) confirmed ON confirmed.issue_id = i.id AND confirmed.rn = 1
),
"#;

// Facet references are read from both current and legacy credit keys. Only
// numeric provider ids become identities, so a malformed metadata row is
// ignored rather than producing a duplicate or panicking.
const FACET_REFS_CTE: &str = r#"
facet_refs AS (
  SELECT DISTINCT o.id AS issue_id, spec.kind,
         ref.value->>'id' AS value,
         COALESCE(NULLIF(ref.value->>'name', ''), NULLIF(ref.value->>'title', ''), '') AS name
  FROM owned o
  CROSS JOIN LATERAL (VALUES
      ('character'::text, COALESCE(o.metadata->'character_credits', o.metadata->'characters')),
      ('team'::text, COALESCE(o.metadata->'team_credits', o.metadata->'teams')),
      ('creator'::text, COALESCE(o.metadata->'person_credits', o.metadata->'creator_credits')),
      ('story_arc'::text, COALESCE(o.metadata->'story_arc_credits', o.metadata->'story_arcs'))
  ) AS spec(kind, arr)
  CROSS JOIN LATERAL jsonb_array_elements(
      CASE WHEN jsonb_typeof(spec.arr) = 'array' THEN spec.arr ELSE '[]'::jsonb END
  ) AS ref(value)
  WHERE (ref.value->>'id') ~ '^[0-9]{1,18}$'
),
"#;

// Effective tags: direct Issue/Thread assignments plus tags inherited from
// viewer-owned plans (retained snapshot or authoritative linked list). Global
// tags and the viewer's private tags are both visible; another reader's
// private tag never is. UNION ALL avoids the OR-join that defeats index usage.
const TAG_SOURCE_CTE: &str = r#"
tag_source AS (
  SELECT DISTINCT o.id AS issue_id, ta.tag_id
  FROM owned o
  JOIN tag_assignments ta ON ta.target_type = 'Issue' AND ta.target_id = o.id
  JOIN tags tg ON tg.id = ta.tag_id AND (tg.scope = 'global' OR tg.owner_user_id = $1)
  UNION
  SELECT DISTINCT o.id AS issue_id, ta.tag_id
  FROM owned o
  JOIN tag_assignments ta ON ta.target_type = 'Thread' AND ta.target_id = o.thread_id
  JOIN tags tg ON tg.id = ta.tag_id AND (tg.scope = 'global' OR tg.owner_user_id = $1)
  UNION
  SELECT DISTINCT o.id AS issue_id, ta.tag_id
  FROM owned o
  JOIN tag_assignments ta ON ta.target_type = 'ContinuityPlan'
  JOIN continuity_plans cp ON cp.id = ta.target_id AND cp.user_id = $1
  JOIN tags tg ON tg.id = ta.tag_id AND (tg.scope = 'global' OR tg.owner_user_id = $1)
  WHERE EXISTS (
    SELECT 1 FROM reading_plan_issues rp
    WHERE rp.plan_id = cp.id AND rp.issue_id = o.id
  )
  UNION
  SELECT DISTINCT o.id AS issue_id, ta.tag_id
  FROM owned o
  JOIN tag_assignments ta ON ta.target_type = 'ContinuityPlan'
  JOIN continuity_plans cp ON cp.id = ta.target_id AND cp.user_id = $1
  JOIN reading_plan_sources s ON s.plan_id = cp.id
  JOIN custom_cbl_lists l ON l.id = s.custom_cbl_list_id AND l.user_id = cp.user_id
  JOIN custom_cbl_entries e ON e.list_id = l.id AND e.issue_id = o.id
  JOIN tags tg ON tg.id = ta.tag_id AND (tg.scope = 'global' OR tg.owner_user_id = $1)
),
"#;

pub(super) static FACETS_SQL: LazyLock<String> = LazyLock::new(|| {
    format!(
        "{OWNED_CTE}{FACET_REFS_CTE}{TAG_SOURCE_CTE}{}",
        r#"
all_refs AS (
  SELECT issue_id, kind, value, name FROM facet_refs
  UNION ALL
  SELECT ts.issue_id, 'tag'::text AS kind, tg.id::text AS value, tg.name AS name
  FROM tag_source ts JOIN tags tg ON tg.id = ts.tag_id
),
filtered AS (
  SELECT issue_id, kind, value, name FROM all_refs
  WHERE ($2::text IS NULL OR name ILIKE $2 ESCAPE '\')
),
aggregated AS (
  SELECT kind, value, MAX(name) AS name, COUNT(DISTINCT issue_id)::int AS count
  FROM filtered GROUP BY kind, value
),
ranked AS (
  SELECT kind, value, name, count,
         ROW_NUMBER() OVER (PARTITION BY kind ORDER BY count DESC, name) AS rn
  FROM aggregated
)
SELECT kind, value, name, count FROM ranked WHERE rn <= $3
ORDER BY kind, count DESC, name
"#
    )
});

pub(super) static SEARCH_SQL: LazyLock<String> = LazyLock::new(|| {
    format!(
        "{OWNED_CTE}{FACET_REFS_CTE}{TAG_SOURCE_CTE}{}",
        r#"
-- Publishing display is a projection of already-persisted provider evidence:
-- one normalized volume id from the confirmed issue identity (both persisted
-- keys are read; disagreement is contradictory and yields no volume), then the
-- ComicVine series identity carrying that exact provider volume id. No thread
-- label, volume start year, or provider call can supply either value.
volume_candidates AS (
  SELECT o.id AS issue_id, candidate.value
  FROM owned o
  CROSS JOIN LATERAL (VALUES
      (o.metadata->>'volume_id'),
      (o.metadata->'volume'->>'id')
  ) AS candidate(value)
  WHERE btrim(candidate.value) ~ '^[0-9]{1,19}$'
),
owned_volume AS (
  SELECT issue_id,
         CASE WHEN COUNT(DISTINCT COALESCE(NULLIF(ltrim(btrim(value), '0'), ''), '0')) = 1
              THEN MIN(COALESCE(NULLIF(ltrim(btrim(value), '0'), ''), '0'))
         END AS volume_id
  FROM volume_candidates
  GROUP BY issue_id
),
volume_publisher AS (
  SELECT ov.issue_id,
         CASE
           WHEN json_typeof(e.metadata_json->'publisher') = 'object'
             THEN NULLIF(btrim(e.metadata_json->'publisher'->>'name'), '')
           WHEN json_typeof(e.metadata_json->'publisher') = 'string'
             THEN NULLIF(btrim(e.metadata_json->>'publisher'), '')
         END AS publisher
  FROM owned_volume ov
  JOIN external_identities e
    ON e.provider = 'comicvine' AND e.entity_type = 'series'
   AND e.external_id = ov.volume_id
),
requested_facets AS (
  SELECT k AS kind, v AS value
  FROM unnest($5::text[], $6::text[]) AS r(k, v)
),
needed_kinds AS (SELECT COUNT(DISTINCT kind)::int AS n FROM requested_facets),
facet_match AS (
  SELECT fr.issue_id
  FROM facet_refs fr JOIN requested_facets rf ON rf.kind = fr.kind AND rf.value = fr.value
  GROUP BY fr.issue_id
  HAVING COUNT(DISTINCT fr.kind) = (SELECT n FROM needed_kinds)
),
requested_tags AS (SELECT unnest($4::int[]) AS tag_id),
tag_match AS (
  SELECT ts.issue_id FROM tag_source ts JOIN requested_tags rt ON rt.tag_id = ts.tag_id
  GROUP BY ts.issue_id
),
page AS (
  SELECT o.id, o.thread_id, o.thread_title, i.issue_number, i.status, i.position,
         COALESCE(
           o.metadata->>'image_url',
           o.metadata->>'primary_image',
           o.metadata->'image'->>'original_url',
           o.metadata->'image'->>'super_url',
           o.metadata->'image'->>'screen_large_url',
           o.metadata->'image'->>'medium_url',
           o.metadata->'image'->>'screen_url',
           o.metadata->'image'->>'small_url',
           o.metadata->'image'->>'thumb_url',
           o.metadata->'image'->>'tiny_url',
           o.metadata->'image'->>'icon_url',
           o.metadata->'raw_provider_payload'->>'image_url',
           o.metadata->'raw_provider_payload'->'image'->>'original_url',
           o.metadata->'raw_provider_payload'->'image'->>'super_url',
           o.metadata->'raw_provider_payload'->'image'->>'medium_url'
         ) AS image_url,
         CASE
           WHEN btrim(o.metadata->>'cover_date')
                ~ '^[1-9][0-9]{3}-(0[1-9]|1[0-2])-(0[1-9]|[12][0-9]|3[01])$'
            AND NOT (
              -- April/June/September/November have 30 days.
              (substring(btrim(o.metadata->>'cover_date') from 6 for 2) IN ('04','06','09','11')
               AND substring(btrim(o.metadata->>'cover_date') from 9 for 2) = '31')
              OR
              -- February: 30/31 never valid; 29 only on leap years.
              (substring(btrim(o.metadata->>'cover_date') from 6 for 2) = '02'
               AND (
                 substring(btrim(o.metadata->>'cover_date') from 9 for 2) IN ('30','31')
                 OR (
                   substring(btrim(o.metadata->>'cover_date') from 9 for 2) = '29'
                   AND NOT (
                     (substring(btrim(o.metadata->>'cover_date') from 1 for 4)::int % 4 = 0
                      AND substring(btrim(o.metadata->>'cover_date') from 1 for 4)::int % 100 <> 0)
                     OR (substring(btrim(o.metadata->>'cover_date') from 1 for 4)::int % 400 = 0)
                   )
                 )
               ))
            )
           THEN substring(btrim(o.metadata->>'cover_date') from 1 for 4)::int
         END AS cover_year,
         vp.publisher,
         COALESCE((
           SELECT jsonb_agg(jsonb_build_object(
                    'id', tg.id, 'name', tg.name, 'scope', tg.scope)
                    ORDER BY tg.normalized_name, tg.id)
           FROM tag_source ts JOIN tags tg ON tg.id = ts.tag_id
           WHERE ts.issue_id = o.id), '[]'::jsonb) AS tags_json,
         COALESCE((
           SELECT jsonb_agg(jsonb_build_object(
                    'kind', fr.kind, 'value', fr.value, 'name', fr.name)
                    ORDER BY fr.kind, fr.value)
           FROM facet_refs fr WHERE fr.issue_id = o.id), '[]'::jsonb) AS facets_json
  FROM owned o
  JOIN issues i ON i.id = o.id
  LEFT JOIN volume_publisher vp ON vp.issue_id = o.id
  WHERE ($2::text IS NULL
           OR o.thread_title ILIKE $2 ESCAPE '\'
           OR i.issue_number ILIKE $2 ESCAPE '\')
      AND ($3::text <> 'queue' OR (o.thread_status = 'active' AND i.status = 'unread'
                                  AND o.queue_position >= 1))
      AND o.id > $7::bigint
      AND (NOT EXISTS (SELECT 1 FROM requested_facets)
           OR EXISTS (SELECT 1 FROM facet_match fm WHERE fm.issue_id = o.id))
      AND (NOT EXISTS (SELECT 1 FROM requested_tags)
           OR EXISTS (SELECT 1 FROM tag_match tm WHERE tm.issue_id = o.id))
  ORDER BY o.id
  LIMIT $8::bigint
)
SELECT id, thread_id, thread_title, issue_number, status, position,
       image_url, publisher, cover_year, tags_json, facets_json
FROM page
"#
    )
});

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sql_is_owner_scoped_and_uses_one_statement_per_request() {
        for sql in [&*FACETS_SQL, &*SEARCH_SQL] {
            assert!(sql.contains("t.user_id = $1"), "owner join missing");
            assert!(
                sql.contains("iem.status = 'confirmed'"),
                "unconfirmed mapping used"
            );
            assert!(sql.contains("ei.provider = 'comicvine'"), "wrong provider");
            assert!(
                !sql.contains("comicvine_v2_search"),
                "provider call in read SQL"
            );
            assert!(
                sql.contains("tg.scope = 'global' OR tg.owner_user_id = $1"),
                "tag visibility missing"
            );
        }
        assert!(
            SEARCH_SQL.contains("o.id > $7::bigint"),
            "keyset predicate missing"
        );
        assert!(SEARCH_SQL.contains("LIMIT $8::bigint"), "unbounded page");
        assert!(
            SEARCH_SQL.contains("o.thread_status = 'active'"),
            "queue scope must require an active thread"
        );
        assert!(
            SEARCH_SQL.contains("i.status = 'unread'"),
            "queue scope must require an unread issue"
        );
        assert!(
            SEARCH_SQL.contains("e.entity_type = 'series'"),
            "publisher must come from persisted series evidence"
        );
        assert!(
            SEARCH_SQL.contains("o.metadata->>'cover_date'"),
            "cover year must come from the issue cover date"
        );
        assert!(
            !SEARCH_SQL.contains("start_year"),
            "a volume start year must never supply the cover year"
        );
        assert!(
            !SEARCH_SQL.contains("thread_external_series_mappings"),
            "a thread series mapping must never supply the publisher"
        );
    }
}
