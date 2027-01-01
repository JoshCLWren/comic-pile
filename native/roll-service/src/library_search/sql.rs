//! Single-statement SQL for the read-only library search resource.
//!
//! Both statements read at most one confirmed ComicVine identity per issue,
//! its typed `comicvine_issues` row and credit rows, and the effective tag
//! inheritance set in one statement. The archive `metadata_json` is not read
//! on this path (#7879). Facets expand the whole owned library.
//! Search expands only the rows it can return: the requested page, or every
//! candidate when a tag or facet filter needs them (#7729). There is no
//! per-issue round trip and no provider call.

use crate::tags::effective_sources::EFFECTIVE_TAG_SOURCES_CTE;
use std::sync::LazyLock;

// `$1` is the viewer id. The owner join is the only route to another reader's
// rows, so every projection is owner-scoped by construction.
//
// At most one confirmed ComicVine issue identity per owned issue: highest
// confidence first, then the lowest identity id. The lookup is a per-issue
// LATERAL probe of the mapping index, so it reads only the viewer's rows. A
// window over every confirmed mapping read every reader's metadata on each
// request and spilled its sort to disk (#7729). The typed `comicvine_issues`
// row of that identity supplies the cover, cover date and volume (#7879).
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

// Facets read the whole owned library.
static OWNED_CTE: LazyLock<String> = LazyLock::new(|| {
    format!(
        r#"
WITH owned AS (
  SELECT base.*, ci.catalog_issue_id, confirmed.identity_id, cv.cover_image_url, cv.cover_date,
         cv.volume_comicvine_id
  FROM (
    SELECT i.id, i.thread_id, i.catalog_issue_id FROM issues i
    JOIN threads t ON t.id = i.thread_id AND t.user_id = $1
  ) base
  LEFT JOIN catalog_issues ci ON ci.id = base.catalog_issue_id
  {CONFIRMED_METADATA_JOIN}),
"#
    )
});

// Search picks the rows it must enrich before any metadata, credit or tag
// work (#7729). The scoped row set applies only the cheap owner, keyset, text
// and Queue filters. Without a tag or facet filter it is limited to the
// requested page before metadata joins, so enrichment costs one page and not
// the whole library. With a tag or facet filter, every scoped row stays a
// candidate because the filter needs each candidate's tags or credits.
// The scoped rows are referenced once so PostgreSQL does not materialize the
// whole library just to return one page (#8294).
static SEARCH_OWNED_CTE: LazyLock<String> = LazyLock::new(|| {
    format!(
        r#"
WITH requested_facets AS (
  SELECT k AS kind, v AS value
  FROM unnest($6::text[], $7::text[]) AS r(k, v)
),
requested_tags AS (SELECT unnest($5::int[]) AS tag_id),
owned AS (
  SELECT base.*, ci.catalog_issue_id, confirmed.identity_id, cv.cover_image_url, cv.cover_date,
         cv.volume_comicvine_id
  FROM (
    SELECT *
    FROM (
      SELECT i.id, i.thread_id, i.catalog_issue_id, t.title AS thread_title, t.queue_position,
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
  LEFT JOIN catalog_issues ci ON ci.id = base.catalog_issue_id
  {CONFIRMED_METADATA_JOIN}),
"#
    )
});

// Facet references come from shared facts with ComicVine source attribution.
// Each row is a fact with its entity's shared identity (via entity_source_ids)
// and name from entities.display_name. Locations are not a library facet.
//
// Facets read the whole library, so the query joins facts through the
// catalog_issue link (via owned catalog issues) and looks up the ComicVine
// entity identity via entity_source_ids. A hash join over the credit rows is
// cheapest there; a search page holds few rows, but the planner cannot see
// that, so search probes each row's credits by index instead.
const FACET_REF_COLUMNS: &str = r#"
         CASE f.fact_kind WHEN 'credit' AND f.role IS NOT NULL THEN 'creator'
            ELSE f.fact_kind::text END AS kind,
         esi.comicvine_entity_id::text AS value,
         e.display_name AS name"#;
const FACET_REF_KINDS: &str = "f.fact_kind IN ('credit', 'character', 'team', 'story_arc', 'location')
    AND (f.fact_kind <> 'credit' OR f.role IS NOT NULL)";

static FACETS_REFS_CTE: LazyLock<String> = LazyLock::new(|| {
    format!(
        r#"
facet_refs AS (
  SELECT DISTINCT o.id AS issue_id,{FACET_REF_COLUMNS}
  FROM owned o
  JOIN facts f ON f.subject_catalog_issue_id = o.catalog_issue_id AND {FACET_REF_KINDS}
  JOIN entity_source_ids esi ON esi.entity_id = f.entity_id AND esi.source_kind = 'comicvine'
  JOIN entities e ON e.id = f.entity_id
),
"#
    )
});

static SEARCH_REFS_CTE: LazyLock<String> = LazyLock::new(|| {
    format!(
        r#"
facet_refs AS (
  SELECT o.id AS issue_id, ref.kind, ref.value, ref.name
  FROM owned o
  CROSS JOIN LATERAL (
    SELECT DISTINCT{FACET_REF_COLUMNS}
    FROM facts f
    JOIN entity_source_ids esi ON esi.entity_id = f.entity_id AND esi.source_kind = 'comicvine'
    JOIN entities e ON e.id = f.entity_id
    WHERE f.subject_catalog_issue_id = o.catalog_issue_id AND {FACET_REF_KINDS}
  ) ref
),
"#
    )
});

// Search and facets count each issue/tag pair once, independent of how
// many canonical inheritance paths give the viewer the tag.
const TAG_SOURCE_CTE: &str = r#"
tag_source AS (
  SELECT DISTINCT issue_id, tag_id FROM effective_tag_sources
),
"#;

pub(super) static FACETS_SQL: LazyLock<String> = LazyLock::new(|| {
    format!(
        "{}{}{EFFECTIVE_TAG_SOURCES_CTE},{TAG_SOURCE_CTE}{}",
        *OWNED_CTE,
        *FACETS_REFS_CTE,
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
        "{}{}{EFFECTIVE_TAG_SOURCES_CTE},{TAG_SOURCE_CTE}{}",
        *SEARCH_OWNED_CTE,
        *SEARCH_REFS_CTE,
        r#"
needed_kinds AS (SELECT COUNT(DISTINCT kind)::int AS n FROM requested_facets),
facet_match AS (
  SELECT fr.issue_id
  FROM facet_refs fr JOIN requested_facets rf ON rf.kind = fr.kind AND rf.value = fr.value
  GROUP BY fr.issue_id
  HAVING COUNT(DISTINCT fr.kind) = (SELECT n FROM needed_kinds)
),
tag_match AS (
  SELECT ts.issue_id FROM tag_source ts JOIN requested_tags rt ON rt.tag_id = ts.tag_id
  GROUP BY ts.issue_id
),
-- The page holds only the rows the reader gets back. Every later step
-- works on these rows alone, so its cost does not grow with the library
-- (#7729).
page AS (
  SELECT o.* FROM owned o
  -- Text, Queue and keyset filters already ran in `scoped`.
  WHERE (NOT EXISTS (SELECT 1 FROM requested_facets)
           OR EXISTS (SELECT 1 FROM facet_match fm WHERE fm.issue_id = o.id))
      AND (NOT EXISTS (SELECT 1 FROM requested_tags)
           OR EXISTS (SELECT 1 FROM tag_match tm WHERE tm.issue_id = o.id))
  ORDER BY o.id
  LIMIT $9::bigint
),
-- Publishing display is a projection of already-persisted provider evidence:
-- the typed volume id of the confirmed issue identity, then the typed
-- ComicVine volume with that exact provider id (#7879). No thread label,
-- volume start year, or provider call can supply either value.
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
  FROM facet_refs fr
  JOIN page p ON p.id = fr.issue_id
  GROUP BY fr.issue_id
)
SELECT o.id, o.thread_id, o.thread_title, o.issue_number, o.status, o.position,
         {cover_url} AS image_url,
         -- The typed cover date is already a valid calendar date.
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
                sql.contains("entity_source_ids"),
                "facets must come from shared facts with entity_source_ids"
            );
        }
        assert!(
            !SEARCH_SQL.contains("thread_external_series_mappings"),
            "a thread series mapping must never supply the publisher"
        );
    }
}