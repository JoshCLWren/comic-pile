//! Owner-visible assignments for a caller-supplied set of owned issues.
//!
//! Requires an `owned(id, thread_id)` CTE and viewer parameter `$1`.
//! Preserve source rows and timestamps here; library search projects only
//! distinct issue/tag pairs, while affinity retains assignment provenance.

pub(crate) const EFFECTIVE_TAG_SOURCES_CTE: &str = r#"
effective_tag_paths AS (
(
  SELECT o.id AS issue_id, ta.tag_id,
         CASE WHEN ta.issue_id IS NOT NULL THEN 'Issue'
              WHEN ta.thread_id IS NOT NULL THEN 'Thread'
              ELSE 'ReadingList' END AS target_type,
         CASE WHEN ta.issue_id IS NOT NULL THEN ta.issue_id
              WHEN ta.thread_id IS NOT NULL THEN ta.thread_id
              ELSE ta.custom_cbl_list_id END AS target_id,
         ta.created_at
  FROM owned o
  JOIN tag_assignments_arc ta ON ta.issue_id = o.id
)
UNION ALL
(
  SELECT o.id AS issue_id, ta.tag_id,
         CASE WHEN ta.issue_id IS NOT NULL THEN 'Issue'
              WHEN ta.thread_id IS NOT NULL THEN 'Thread'
              ELSE 'ReadingList' END AS target_type,
         CASE WHEN ta.issue_id IS NOT NULL THEN ta.issue_id
              WHEN ta.thread_id IS NOT NULL THEN ta.thread_id
              ELSE ta.custom_cbl_list_id END AS target_id,
         ta.created_at
  FROM owned o
  JOIN tag_assignments_arc ta ON ta.thread_id = o.thread_id
)
UNION ALL
(
  SELECT o.id AS issue_id, ta.tag_id,
         CASE WHEN ta.issue_id IS NOT NULL THEN 'Issue'
              WHEN ta.thread_id IS NOT NULL THEN 'Thread'
              ELSE 'ReadingList' END AS target_type,
         CASE WHEN ta.issue_id IS NOT NULL THEN ta.issue_id
              WHEN ta.thread_id IS NOT NULL THEN ta.thread_id
              ELSE ta.custom_cbl_list_id END AS target_id,
         ta.created_at
  FROM owned o
  JOIN custom_cbl_entries e ON e.issue_id = o.id
  JOIN custom_cbl_lists l ON l.id = e.list_id AND l.user_id = $1
  JOIN tag_assignments_arc ta ON ta.custom_cbl_list_id = l.id
)
),
effective_tag_sources AS (
  SELECT p.issue_id, tg.id AS tag_id, tg.normalized_name, tg.scope,
         p.target_type, p.target_id, p.created_at
  FROM effective_tag_paths p
  JOIN tags tg ON tg.id = p.tag_id AND (tg.scope = 'global' OR tg.owner_user_id = $1)
)
"#;
