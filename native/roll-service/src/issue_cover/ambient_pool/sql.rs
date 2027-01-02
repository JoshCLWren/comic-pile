//! Single-statement SQL for the read-only ambient cover pool.

use std::sync::LazyLock;

/// `$1` viewer id, `$2` keyset cursor issue id, `$3` fetch limit, `$4` seed.
///
/// Every row is an issue the viewer has read or rated, carrying one usable
/// stored cover URL. Issue IDs and URLs are deduplicated so a traversal never
/// repeats a reference while distinct art remains. The keyset predicate keeps
/// pagination stable and bounded without per-issue reads.
///
/// #8099: read issues and rated issues come from two separate index-backed
/// branches. The previous single query probed `events` with a correlated
/// `EXISTS` for every owned issue behind an `OR`, so a large library paid one
/// event lookup per issue and the planner could not use one index path.
///
/// `MATERIALIZED` is required, not a hint. The URL patterns make PostgreSQL
/// expect very few covers. Merged into the joins, that estimate made it build
/// `owned` again for every mapped cover: 20 seconds on a large library.
pub(super) static COVER_POOL_SQL: LazyLock<String> = LazyLock::new(|| {
    // #7877: read the typed column filled at import (#7577). The archive
    // `metadata_json` is not read here.
    let cover = crate::issue_cover::typed_cover_sql("cover_image_url");
    let election = crate::mapping_election::order_by("cover_candidates");
    format!(
        r#"
WITH owned AS MATERIALIZED (
  SELECT i.id AS issue_id, i.issue_number
  FROM threads t
  JOIN issues i ON i.thread_id = t.id
  WHERE t.user_id = $1 AND i.status = 'read'
  UNION
  SELECT i.id AS issue_id, i.issue_number
  FROM events e
  JOIN issues i ON i.id = e.issue_id
  JOIN threads t ON t.id = i.thread_id
  WHERE e.user_id = $1 AND t.user_id = $1
    AND e.type = 'rate' AND e.rating IS NOT NULL
),
stored_covers AS MATERIALIZED (
  SELECT o.issue_id, o.issue_number, iem.confidence, iem.external_identity_id,
         cv.cover_image_url
  FROM owned o
  JOIN issue_external_identity_mappings iem
    ON iem.issue_id = o.issue_id AND iem.status = 'confirmed'
  JOIN external_identities ei
    ON ei.id = iem.external_identity_id
   AND ei.provider = 'comicvine' AND ei.entity_type = 'issue'
  JOIN comicvine_issues cv ON cv.external_identity_id = ei.id
),
cover_candidates AS (
  SELECT issue_id, issue_number, confidence, external_identity_id,
         ({cover}) AS image_url
  FROM stored_covers
),
cover_rows AS (
  -- Keep usable art only, then take the mapping every other view elects
  -- (#6521). An issue whose elected identity lacks cover metadata still
  -- yields a row when another confirmed identity carries art.
  -- Normalize the direct URL actually displayed by coverUrlForDisplay(..., 'compact')
  -- before deduplication. Preserve other providers, crops and query strings.
  SELECT DISTINCT ON (issue_id) issue_id, issue_number,
         regexp_replace(image_url,
            '^(https?://comicvine[.]gamespot[.]com/(?:[^/?#]+/)*uploads/)(?:original|scale_large|scale_medium)/',
            '\1scale_small/') AS image_url
  FROM cover_candidates
  WHERE image_url IS NOT NULL
    AND image_url ~* '^https?://[^/?#[:space:]]+/[^[:space:]]+$'
  ORDER BY issue_id, {election}
),
deduped AS (
  SELECT DISTINCT ON (image_url) issue_id, issue_number, image_url
  FROM cover_rows
  WHERE image_url IS NOT NULL
  ORDER BY image_url, issue_id
)
SELECT issue_id, issue_number, image_url
FROM deduped
WHERE $2::bigint = 0
   OR (md5($4::text || ':' || issue_id::text), issue_id) >
      (md5($4::text || ':' || $2::bigint::text), $2::bigint)
ORDER BY md5($4::text || ':' || issue_id::text), issue_id
LIMIT $3::bigint
"#
    )
});

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sql_is_owner_scoped_read_only_and_bounded() {
        let sql = &*COVER_POOL_SQL;
        assert!(sql.contains("t.user_id = $1"), "owner join missing");
        assert!(sql.contains("i.status = 'read'"), "read marker missing");
        assert!(
            sql.contains("e.type = 'rate' AND e.rating IS NOT NULL"),
            "rated marker missing"
        );
        assert!(
            sql.contains("UNION"),
            "read and rated issues must stay separate index paths"
        );
        assert!(
            !sql.contains("OR EXISTS"),
            "correlated rate probe defeats the index path"
        );
        assert!(
            sql.contains("iem.status = 'confirmed'"),
            "unconfirmed mapping used"
        );
        assert!(sql.contains("ei.provider = 'comicvine'"), "wrong provider");
        assert!(
            sql.contains("ei.entity_type = 'issue'"),
            "wrong entity type"
        );
        assert!(
            sql.contains("cv.cover_image_url"),
            "typed cover column missing"
        );
        assert!(
            !sql.contains("metadata_json"),
            "archive JSON read in the cover pool"
        );
        let usable = sql
            .find("WHERE image_url IS NOT NULL")
            .expect("usable cover filter missing");
        let url_dedup = sql
            .find("DISTINCT ON (image_url)")
            .expect("url deduplication missing");
        assert!(
            usable < url_dedup,
            "cover usability must be ranked before url deduplication"
        );
        assert!(
            sql.contains(
                "ORDER BY issue_id, cover_candidates.confidence DESC NULLS LAST, \
                 cover_candidates.external_identity_id"
            ),
            "per-issue identity ranking missing"
        );
        assert!(
            sql.contains("ORDER BY md5($4::text || ':' || issue_id::text), issue_id"),
            "keyset cursor missing"
        );
        assert!(sql.contains("LIMIT $3::bigint"), "unbounded page");
        assert!(
            !sql.contains("INSERT") && !sql.contains("UPDATE") && !sql.contains("DELETE"),
            "read-only projection"
        );
    }
}
