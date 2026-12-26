//! Single-statement SQL for the read-only ambient cover pool.

use std::sync::LazyLock;

/// `$1` viewer id, `$2` keyset cursor issue id, `$3` fetch limit, `$4` seed.
///
/// Every row is an issue the viewer has read or rated, carrying one usable
/// stored cover URL. Issue IDs and URLs are deduplicated so a traversal never
/// repeats a reference while distinct art remains. The keyset predicate keeps
/// pagination stable and bounded without per-issue reads.
pub(super) static COVER_POOL_SQL: LazyLock<String> = LazyLock::new(|| {
    // #7877: read the typed column filled at import (#7577). The archive
    // `metadata_json` is not read here.
    let cover = crate::issue_cover::typed_cover_sql("cv.cover_image_url");
    format!(
        r#"
WITH owned AS (
  SELECT DISTINCT i.id AS issue_id, i.issue_number
  FROM issues i
  JOIN threads t ON t.id = i.thread_id AND t.user_id = $1
  WHERE i.status = 'read'
     OR EXISTS (
       SELECT 1 FROM events e
       WHERE e.user_id = $1 AND e.issue_id = i.id
         AND e.type = 'rate' AND e.rating IS NOT NULL
     )
),
cover_candidates AS (
  SELECT o.issue_id, o.issue_number, ei.id AS identity_id, ({cover}) AS image_url
  FROM owned o
  JOIN issue_external_identity_mappings iem
    ON iem.issue_id = o.issue_id AND iem.status = 'confirmed'
  JOIN external_identities ei
    ON ei.id = iem.external_identity_id
   AND ei.provider = 'comicvine' AND ei.entity_type = 'issue'
  JOIN comicvine_issues cv ON cv.external_identity_id = ei.id
),
cover_rows AS (
  -- Rank usable art first, then pick one row per issue. An issue whose
  -- lowest-id identity lacks cover metadata still yields a usable row when
  -- any confirmed identity carries art.
  -- Normalize the direct URL actually displayed by coverUrlForDisplay(..., 'compact')
  -- before deduplication. Preserve other providers, crops and query strings.
  SELECT DISTINCT ON (issue_id) issue_id, issue_number,
         regexp_replace(image_url,
            '^(https?://comicvine[.]gamespot[.]com/(?:[^/?#]+/)*uploads/)(?:original|scale_large|scale_medium)/',
            '\1scale_small/') AS image_url
  FROM cover_candidates
  WHERE image_url IS NOT NULL
    AND image_url ~* '^https?://[^/?#[:space:]]+/[^[:space:]]+$'
  ORDER BY issue_id, identity_id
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

    #[tokio::test]
    async fn cover_pool_uses_index_path_with_seqscan_off() {
        let state = crate::test_support::test_state(1)
            .await
            .expect("RUST_ROLL_TEST_DATABASE_URL is required");
        let _guard = crate::test_support::reset_for_test(&state).await;
        let mut conn = crate::db::checkout(&state).await.expect("guard connection");

        let sql = &*COVER_POOL_SQL;
        let owner = 1i32;
        let after_id: i64 = 0;
        let fetch_limit: i64 = 25;
        let seed = "0";

        crate::test_support::index_path::assert_index_path(
            &mut conn,
            sql,
            &[&owner, &after_id, &fetch_limit, &seed],
            &[
                "threads",
                "issues",
                "events",
                "issue_external_identity_mappings",
                "external_identities",
                "comicvine_issues",
            ],
        )
        .await
        .expect("cover pool must use index paths with enable_seqscan = off");
    }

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
            sql.contains("ORDER BY issue_id, identity_id"),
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
