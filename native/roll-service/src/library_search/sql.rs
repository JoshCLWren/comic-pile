//! Single-statement SQL for the read-only library search resource.
//!
//! Both statements read at most one confirmed ComicVine identity per issue,
//! its typed `comicvine_issues` row and cover, and the effective tag
//! inheritance set in one statement. The archive `metadata_json` is not read
//! on this path (#7879). Facets/filters for creators, characters, teams and
//! story arcs come from shared comic facts (#7795), not from `comicvine_*`
//! credit tables directly. Facets expand the whole owned library. Search
//! expands only the rows it can return: the requested page, or every
//! candidate when a tag or fact filter needs them (#7729).

use crate::tags::effective_sources::EFFECTIVE_TAG_SOURCES_CTE;
use std::sync::LazyLock;

// `$1` is the viewer id. The owner join is the only route to another reader's
// rows, so every projection is owner-scoped by construction.
const CONFIRMED_METADATA_JOIN: &str = r#"
  LEFT JOIN LATERAL (
    SELECT ei.id AS identity_id
    FROM issue_external_identity_mappings iem
    JOIN external_identities ei ON ei.id = iem.external_identity_id
      AND ei.provider = 'comicvine' AND ei.entity_type = 'issue'
    WHERE iem.issue_id = base.id AND iem.status = 'confirmed'
    ORDER BY iem.confidence DESC NULLS LAST, ei.id
    LIMIT 1
  ) confirmed ON true
  LEFT JOIN comicvine_issues cv ON cv.external_identity_id = confirmed.identity_id
"#;

static OWNED_CTE: LazyLock<String> = LazyLock::new(|| {
    format!(
        r#"
WITH owned AS (
  SELECT base.*, confirmed.identity_id, cv.cover_image_url, cv.cover_date,
         cv.volume_comicvine_id
  FROM (
    SELECT i.id, i.thread_id, i.catalog_issue_id, t.catalog_series_id
    FROM issues i
    JOIN threads t ON t.id = i.thread_id AND t.user_id = $1
  ) base
{CONFIRMED_METADATA_JOIN}),
"#
    )
});

static SEARCH_OWNED_CTE: LazyLock<String> = LazyLock::new(|| {
    format!(
        r#"
WITH requested_facets AS (
  SELECT k AS kind, v AS value
  FROM unnest($6::text[], $7::text[]) AS r(k, v)
),
requested_tags AS (SELECT unnest($5::int[]) AS tag_id),
owned AS (
  SELECT base.*, confirmed.identity_id, cv.cover_image_url, cv.cover_date,
         cv.volume_comicvine_id
  FROM (
    SELECT *
    FROM (
      SELECT i.id, i.thread_id, i.catalog_issue_id, t.catalog_series_id,
             t.title AS thread_title, t.queue_position,
             t.status AS thread_status, i.issue_number, i.status, i.position
      FROM issues i
      JOIN threads t ON t.id = i.thread_id AND t.user_id = $1
      WHERE i.id > $8::bigint
        AND ($2::text IS NULL
               OR {{title_search}}
               OR i.issue_number ILIKE $2 ESCAPE '\')
        AND ($4::text <> 'queue' OR (t.status = 'active' AND i.status = 'unread'
                                    AND t.queue_position >= 1))
    ) scoped
    ORDER BY scoped.id
    LIMIT CASE
      WHEN EXISTS (SELECT 1 FROM requested_facets)
        OR EXISTS (SELECT 1 FROM requested_tags)
      THEN NULL
      ELSE $9::bigint
    END
  ) base
{CONFIRMED_METADATA_JOIN}),
"#
    )
});

const VISIBLE_FACTS_CTE: &str = r#"
visible_fact_sources AS (
  SELECT fs.fact_id
  FROM fact_sources fs
  WHERE fs.is_correction = false
    AND NOT EXISTS (
      SELECT 1 FROM fact_sources corr
      WHERE corr.fact_id = fs.fact_id AND corr.is_correction = true
        AND corr.target_source_kind = fs.source_kind
        AND corr.target_record_ref = fs.source_record_ref
    )
),
hidden_facts AS (
  SELECT fact_id FROM fact_sources
  WHERE is_correction = true AND target_source_kind IS NULL AND target_record_ref IS NULL
),
"#;

// Facet references come from shared visible facts (#7795). The value is the
// entity id (stable shared identity), not a provider id.
static FACETS_REFS_CTE: LazyLock<String> = LazyLock::new(|| {
    format!(
        r#"
fact_refs AS (
  SELECT DISTINCT o.id AS issue_id,
         CASE f.fact_kind::text WHEN 'credit' THEN 'creator' ELSE f.fact_kind::text END AS kind,
         e.id::text AS value,
         e.display_name AS name
  FROM owned o
  JOIN facts f ON (f.subject_catalog_issue_id = o.catalog_issue_id
                   OR (o.catalog_series_id IS NOT NULL AND f.subject_catalog_series_id = o.catalog_series_id))
  JOIN entities e ON e.id = f.entity_id
  WHERE NOT EXISTS (SELECT 1 FROM hidden_facts h WHERE h.fact_id = f.id)
    AND EXISTS (SELECT 1 FROM visible_fact_sources vfs WHERE vfs.fact_id = f.id)
    AND f.fact_kind::text IN ('credit', 'character', 'team', 'story_arc')
),
"#
    )
});

static SEARCH_REFS_CTE: LazyLock<String> = LazyLock::new(|| {
    format!(
        r#"
fact_refs AS (
  SELECT o.id AS issue_id, ref.kind, ref.value, ref.name
  FROM owned o
  CROSS JOIN LATERAL (
    SELECT DISTINCT
           CASE f.fact_kind::text WHEN 'credit' THEN 'creator' ELSE f.fact_kind::text END AS kind,
           e.id::text AS value,
           e.display_name AS name
    FROM facts f
    JOIN entities e ON e.id = f.entity_id
    WHERE (f.subject_catalog_issue_id = o.catalog_issue_id
           OR (o.catalog_series_id IS NOT NULL AND f.subject_catalog_series_id = o.catalog_series_id))
      AND NOT EXISTS (SELECT 1 FROM hidden_facts h WHERE h.fact_id = f.id)
      AND EXISTS (SELECT 1 FROM visible_fact_sources vfs WHERE vfs.fact_id = f.id)
      AND f.fact_kind::text IN ('credit', 'character', 'team', 'story_arc')
  ) ref
),
"#
    )
});

const TAG_SOURCE_CTE: &str = r#"
tag_source AS (
  SELECT DISTINCT issue_id, tag_id FROM effective_tag_sources
),
"#;

pub(super) static FACETS_SQL: LazyLock<String> = LazyLock::new(|| {
    format!(
        "{}{}{}{EFFECTIVE_TAG_SOURCES_CTE},{TAG_SOURCE_CTE}{}",
        *OWNED_CTE,
        VISIBLE_FACTS_CTE,
        *FACETS_REFS_CTE,
        r#"
all_refs AS (
  SELECT issue_id, kind, value, name FROM fact_refs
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
        "{}{}{}{EFFECTIVE_TAG_SOURCES_CTE},{TAG_SOURCE_CTE}{}",
        *SEARCH_OWNED_CTE,
        VISIBLE_FACTS_CTE,
        *SEARCH_REFS_CTE,
        r#"
needed_kinds AS (SELECT COUNT(DISTINCT kind)::int AS n FROM requested_facets),
facet_match AS (
  SELECT fr.issue_id
  FROM fact_refs fr JOIN requested_facets rf ON rf.kind = fr.kind AND rf.value = fr.value
  GROUP BY fr.issue_id
  HAVING COUNT(DISTINCT fr.kind) = (SELECT n FROM needed_kinds)
),
tag_match AS (
  SELECT ts.issue_id FROM tag_source ts JOIN requested_tags rt ON rt.tag_id = ts.tag_id
  GROUP BY ts.issue_id
),
page AS (
  SELECT o.* FROM owned o
  WHERE (NOT EXISTS (SELECT 1 FROM requested_facets)
           OR EXISTS (SELECT 1 FROM facet_match fm WHERE fm.issue_id = o.id))
      AND (NOT EXISTS (SELECT 1 FROM requested_tags)
           OR EXISTS (SELECT 1 FROM tag_match tm WHERE tm.issue_id = o.id))
  ORDER BY o.id
  LIMIT $9::bigint
),
volume_publisher AS (
  SELECT o.id AS issue_id, cvv.publisher_name AS publisher
  FROM page o
  JOIN comicvine_volumes cvv ON cvv.comicvine_id = o.volume_comicvine_id
),
page_tags AS (
  SELECT ts.issue_id,
         jsonb_agg(jsonb_build_object('id', tg.id, 'name', tg.name, 'scope', tg.scope)
                   ORDER BY tg.normalized_name, tg.id) AS tags_json
  FROM tag_source ts
  JOIN page p ON p.id = ts.issue_id
  JOIN tags tg ON tg.id = ts.tag_id
  GROUP BY ts.issue_id
),
page_facets AS (
  SELECT fr.issue_id,
         jsonb_agg(jsonb_build_object('kind', fr.kind, 'value', fr.value, 'name', fr.name)
                   ORDER BY fr.kind, fr.value) AS facets_json
  FROM fact_refs fr
  JOIN page p ON p.id = fr.issue_id
  GROUP BY fr.issue_id
)
SELECT o.id, o.thread_id, o.thread_title, o.issue_number, o.status, o.position,
         {cover_url} AS image_url,
         CASE WHEN o.cover_date >= DATE '1000-01-01'
              THEN EXTRACT(YEAR FROM o.cover_date)::int
         END AS cover_year,
       vp.publisher,
       COALESCE(pt.tags_json, '[]'::jsonb) AS tags_json,
       COALESCE(pf.facets_json, '[]'::jsonb) AS facets_json
FROM page o
LEFT JOIN volume_publisher vp ON vp.issue_id = o.id
LEFT JOIN page_tags pt ON pt.issue_id = o.id
LEFT JOIN page_facets pf ON pf.issue_id = o.id
ORDER BY o.id
"#
    )
    .replace(
        "{cover_url}",
        &crate::issue_cover::typed_cover_sql("o.cover_image_url"),
    )
    .replace(
        "{title_search}",
        &crate::search_normalize::normalized_title_match("$3", "t.title"),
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
            SEARCH_SQL.contains("i.id > $8::bigint"),
            "keyset predicate missing"
        );
        assert!(SEARCH_SQL.contains("LIMIT $9::bigint"), "unbounded page");
        assert!(
            SEARCH_SQL.contains("t.status = 'active'"),
            "queue scope must require an active thread"
        );
        assert!(
            SEARCH_SQL.contains("i.status = 'unread'"),
            "queue scope must require an unread issue"
        );
        assert!(
            SEARCH_SQL.contains("JOIN comicvine_volumes cvv"),
            "publisher must come from the typed ComicVine volume"
        );
        assert!(
            SEARCH_SQL.contains("EXTRACT(YEAR FROM o.cover_date)"),
            "cover year must come from the issue cover date"
        );
        assert!(
            !SEARCH_SQL.contains("start_year"),
            "a volume start year must never supply the cover year"
        );
        for sql in [&*FACETS_SQL, &*SEARCH_SQL] {
            assert!(
                !sql.contains("metadata_json"),
                "library search must not read the archive JSON (#7879)"
            );
            assert!(
                sql.contains("FROM facts f"),
                "facets must come from shared facts (#7795)"
            );
            assert!(
                !sql.contains("comicvine_issue_entities"),
                "library search must not read comicvine credit tables directly (#7795)"
            );
        }
        assert!(
            !SEARCH_SQL.contains("thread_external_series_mappings"),
            "a thread series mapping must never supply the publisher"
        );
    }
}
