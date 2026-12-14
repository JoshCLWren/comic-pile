//! Single-statement SQL for the read-only ambient cover pool.

use std::sync::LazyLock;

/// `$1` viewer id, `$2` keyset cursor (`issue_id > $2`), `$3` fetch limit.
///
/// Every row is an issue the viewer has read or rated, carrying one usable
/// stored cover URL. Issue IDs and URLs are deduplicated so a traversal never
/// repeats a reference while distinct art remains. The keyset predicate keeps
/// pagination stable and bounded without per-issue reads.
pub(super) static COVER_POOL_SQL: LazyLock<String> = LazyLock::new(|| {
    let cover = crate::issue_cover::cover_sql("ei.metadata_json");
    format!(
        r#"
WITH owned AS (
  SELECT DISTINCT i.id AS issue_id, i.issue_number
  FROM issues i
  JOIN threads t ON t.id = i.thread_id AND t.user_id = $1
  WHERE i.merged_into_issue_id IS NULL
    AND (i.status = 'read'
     OR EXISTS (
       SELECT 1 FROM events e
       WHERE e.user_id = $1 AND e.issue_id = i.id
         AND e.type = 'rate' AND e.rating IS NOT NULL
         AND e.context->>'undone_by_snapshot_id' IS NULL
     ))
),
cover_rows AS (
  SELECT DISTINCT ON (o.issue_id) o.issue_id, o.issue_number, ({cover}) AS image_url
  FROM owned o
  JOIN issue_external_identity_mappings iem
    ON iem.issue_id = o.issue_id AND iem.status = 'confirmed'
  JOIN external_identities ei
    ON ei.id = iem.external_identity_id
   AND lower(ei.provider) IN ('comicvine', 'comic_vine') AND ei.entity_type = 'issue'
  ORDER BY o.issue_id, iem.confidence DESC NULLS LAST, iem.updated_at DESC, iem.id DESC
),
deduped AS (
  SELECT DISTINCT ON (image_url) issue_id, issue_number, image_url
  FROM cover_rows
  WHERE image_url IS NOT NULL
  ORDER BY image_url, issue_id
)
SELECT issue_id, issue_number, image_url
FROM deduped
WHERE issue_id > $2::bigint
ORDER BY issue_id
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
            sql.contains("e.context->>'undone_by_snapshot_id' IS NULL"),
            "undone rating must not count as rated"
        );
        assert!(
            sql.contains("i.merged_into_issue_id IS NULL"),
            "merged duplicate must not enter the pool"
        );
        assert!(
            sql.contains("iem.status = 'confirmed'"),
            "unconfirmed mapping used"
        );
        assert!(
            sql.contains("lower(ei.provider) IN ('comicvine', 'comic_vine')"),
            "wrong provider"
        );
        assert!(
            sql.contains("iem.confidence DESC NULLS LAST"),
            "canonical mapping precedence missing"
        );
        assert!(
            sql.contains("ei.entity_type = 'issue'"),
            "wrong entity type"
        );
        assert!(
            sql.contains("image_url IS NOT NULL"),
            "usable cover filter missing"
        );
        assert!(
            sql.contains("issue_id > $2::bigint"),
            "keyset cursor missing"
        );
        assert!(sql.contains("LIMIT $3::bigint"), "unbounded page");
        assert!(
            !sql.contains("INSERT") && !sql.contains("UPDATE") && !sql.contains("DELETE"),
            "read-only projection"
        );
    }
}
