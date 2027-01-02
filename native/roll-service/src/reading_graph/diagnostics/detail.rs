//! Names and one bounded page of inert evidence for a report (#8384).

use super::{inert_rows, legacy_ctes};
use crate::frontier_audit::{MAX_EVIDENCE_PER_FINDING, MAX_REPORTED_FINDINGS};
use std::sync::OnceLock;

/// The requested rows are few, so each target is looked up by key, for the
/// same reason as its source.
const PROBED_TARGETS: &str = r#"JOIN LATERAL (
        SELECT i.id FROM issues i
        JOIN threads t ON t.id = i.thread_id AND t.user_id = $1
        WHERE i.id = d.target_issue_id AND i.status = 'unread'
          AND i.merged_into_issue_id IS NULL
        OFFSET 0 -- // not-pagination: planner fence, returns every row
    ) ti ON true"#;

/// Inert rows one response carries. The rest follow on later pages.
pub(super) const EVIDENCE_PAGE_ROWS: usize = 200;

/// `$2` is the unprotected frontier issues in report order; `$3` to `$6` are
/// the issue, list, thread and prerequisite ids the graph report mentions; `$7`
/// is the audit cursor.
///
/// The evidence is cut into entries of one finding's rows each: the first block
/// of every frontier in report order, then the second blocks, and so on. A page is a run of entries after the cursor, so following the cursor
/// visits every row of every unprotected frontier.
pub(crate) fn detail_statement() -> &'static str {
    static SQL: OnceLock<String> = OnceLock::new();
    SQL.get_or_init(|| {
        format!(
            r#"WITH owned_issues AS (
    SELECT i.id, i.status FROM issues i JOIN threads t ON t.id = i.thread_id
    WHERE t.user_id = $1 AND i.merged_into_issue_id IS NULL
),
{legacy},
inert AS MATERIALIZED (
    {rows}
      AND d.target_issue_id = ANY($2::int[])
),
targets AS (
    SELECT f.issue_id, row_number() OVER (ORDER BY f.ord) AS place
    FROM unnest($2::int[]) WITH ORDINALITY AS f(issue_id, ord)
    WHERE f.issue_id IN (SELECT target_issue_id FROM inert)
),
numbered AS (
    SELECT r.*, (row_number() OVER (PARTITION BY r.target_issue_id ORDER BY r.id) - 1)
                / {per_finding} AS block
    FROM inert r
),
entries AS (
    SELECT t.issue_id, n.block, count(*) AS size,
           row_number() OVER (ORDER BY n.block, t.place) AS entry
    FROM numbered n JOIN targets t ON t.issue_id = n.target_issue_id
    GROUP BY t.issue_id, t.place, n.block
),
remaining AS (
    SELECT issue_id, block, entry, sum(size) OVER (ORDER BY entry) AS running,
           count(*) OVER (PARTITION BY issue_id ORDER BY entry) AS blocks_of_issue
    FROM entries WHERE entry > $7::bigint
),
-- The first entry always fits. A finding appears once in a page.
page AS (
    SELECT issue_id, block, entry FROM remaining
    WHERE entry < COALESCE((SELECT min(entry) FROM remaining
                            WHERE running > {page_rows} OR blocks_of_issue > 1
                               OR entry > $7::bigint + {findings}),
                           9223372036854775807)
),
evidence AS (
    SELECT n.id, n.source_issue_id, n.target_issue_id, n.origin, n.classification,
           n.provenance, n.note, n.source_owned
    FROM numbered n
    JOIN page p ON p.issue_id = n.target_issue_id AND p.block = n.block
),
reported AS (SELECT issue_id FROM page),
named_issues AS (
    SELECT i.id, i.thread_id, i.issue_number, i.status
    FROM issues i JOIN threads t ON t.id = i.thread_id AND t.user_id = $1
    WHERE i.merged_into_issue_id IS NULL
      AND i.id IN (SELECT unnest($3::int[])
                   UNION SELECT issue_id FROM reported
                   UNION SELECT source_issue_id FROM evidence)
)
SELECT jsonb_build_object(
    'gaps', (SELECT count(*) FROM targets),
    'next', (SELECT max(entry) FROM page
             HAVING max(entry) < (SELECT max(entry) FROM entries)),
    'evidence', COALESCE((SELECT jsonb_agg(jsonb_build_array(
                              e.id, e.source_issue_id, e.target_issue_id, e.origin,
                              e.classification, e.provenance, e.note, e.source_owned)
                              ORDER BY e.id)
                          FROM evidence e), '[]'::jsonb),
    'issues', COALESCE((SELECT jsonb_agg(jsonb_build_array(id, thread_id, issue_number, status))
                        FROM named_issues), '[]'::jsonb),
    'threads', COALESCE((SELECT jsonb_agg(jsonb_build_array(t.id, t.status, t.title))
                         FROM threads t
                         WHERE t.user_id = $1
                           AND (t.id = ANY($5::int[])
                                OR t.id IN (SELECT thread_id FROM named_issues))), '[]'::jsonb),
    'lists', COALESCE((SELECT jsonb_agg(jsonb_build_array(l.id, COALESCE(d.name, l.name)))
                       FROM custom_cbl_lists l
                       LEFT JOIN global_cbl_definition_adoptions a
                              ON a.custom_cbl_list_id = l.id AND a.user_id = $1
                       LEFT JOIN global_cbl_definitions d ON d.id = a.definition_id
                       WHERE l.user_id = $1
                         AND (l.id = ANY($4::int[])
                              OR l.id IN (SELECT list_id FROM custom_cbl_entries
                                          WHERE issue_id IN (SELECT issue_id FROM reported)))),
                      '[]'::jsonb),
    'prerequisites', COALESCE((SELECT jsonb_agg(jsonb_build_array(
                                   p.id, p.origin, p.classification, p.provenance))
                               FROM dependencies p WHERE p.id = ANY($6::int[])), '[]'::jsonb)
)::text"#,
            legacy = legacy_ctes(),
            rows = inert_rows(PROBED_TARGETS),
            per_finding = MAX_EVIDENCE_PER_FINDING,
            findings = MAX_REPORTED_FINDINGS,
            page_rows = EVIDENCE_PAGE_ROWS,
        )
    })
}
