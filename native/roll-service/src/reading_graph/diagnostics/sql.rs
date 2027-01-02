//! Compact SQL behind `GET /api/v2/reading-graph` (#8384).
//!
//! The second read returns only the names and inert evidence the report can
//! mention. Its string table, numeric note suffixes and per-target evidence
//! groups keep a full 1,600-row inert-evidence report inside the action's wire
//! budget without truncating any row.

use super::invalid;
use crate::{
    frontier_audit::{MAX_EVIDENCE_PER_FINDING, MAX_LEGACY_EVIDENCE_ROWS, MAX_REPORTED_FINDINGS},
    option_inputs::{compact::compact_snapshot_ctes, LegacyDependencyRow},
    reading_snapshot_sql::{LEGACY_CANONICAL_NOTE_PREFIX, LEGACY_CBL_NOTE_PREFIX},
    ApiError,
};
use serde::Deserialize;
use std::sync::OnceLock;

/// Inert converted or legacy rows into an owned unread issue (#4198), cut to
/// the audit budget. The caller declares `owned_issues(id, status)`.
fn legacy_ctes() -> String {
    format!(
        r#"legacy_rows AS MATERIALIZED (
    SELECT d.id, d.source_issue_id, d.target_issue_id, d.origin, d.classification,
           d.provenance, d.note, (si.id IS NOT NULL) AS source_owned
    FROM dependencies d
    JOIN owned_issues ti ON ti.id = d.target_issue_id AND ti.status = 'unread'
    LEFT JOIN owned_issues si ON si.id = d.source_issue_id
    WHERE (d.origin = 'converted'
           OR (d.origin IS NULL AND d.note IS NOT NULL
               AND (d.note LIKE '{LEGACY_CBL_NOTE_PREFIX}%'
                    OR d.note LIKE '{LEGACY_CANONICAL_NOTE_PREFIX}%')))
      AND (si.id IS NULL OR si.status <> 'read')
    ORDER BY d.id
    LIMIT {probe}
),
examined_rows AS (SELECT * FROM legacy_rows ORDER BY id LIMIT {cap})"#,
        probe = MAX_LEGACY_EVIDENCE_ROWS.saturating_add(1),
        cap = MAX_LEGACY_EVIDENCE_ROWS,
    )
}

/// The compact snapshot, the number of inert rows, and those rows counted by
/// the three fields their evidence class is decided from.
pub(crate) fn graph_statement() -> &'static str {
    static SQL: OnceLock<String> = OnceLock::new();
    SQL.get_or_init(|| {
        format!(
            r#"WITH me AS (SELECT $1::int AS user_id),
{snapshot},
{legacy}
SELECT snapshot.value::text,
       (SELECT count(*) FROM legacy_rows),
       COALESCE((SELECT jsonb_agg(jsonb_build_array(c.origin, c.classification, c.note, c.total))
                 FROM (SELECT origin, classification,
                              CASE WHEN note LIKE 'cbl-order:%' THEN 'cbl-order:'
                                   WHEN note LIKE 'canonical:rule:%' THEN 'canonical:rule:'
                                   WHEN note LIKE 'canonical:rule-backfill:%'
                                       THEN 'canonical:rule-backfill:'
                              END AS note,
                              count(*) AS total
                       FROM examined_rows GROUP BY 1, 2, 3) c), '[]'::jsonb)::text
FROM snapshot"#,
            snapshot = compact_snapshot_ctes(),
            legacy = legacy_ctes(),
        )
    })
}

/// Names and evidence for one report. `$2` is the unprotected frontier issues
/// in report order; `$3` to `$6` are the issue, list, thread and prerequisite
/// ids the graph report mentions.
pub(crate) fn detail_statement() -> &'static str {
    static SQL: OnceLock<String> = OnceLock::new();
    SQL.get_or_init(|| {
        format!(
            r#"WITH owned_issues AS (
    SELECT i.id, i.status FROM issues i JOIN threads t ON t.id = i.thread_id
    WHERE t.user_id = $1 AND i.merged_into_issue_id IS NULL
),
{legacy},
targets AS (
    SELECT f.issue_id, row_number() OVER (ORDER BY f.ord) AS place
    FROM unnest($2::int[]) WITH ORDINALITY AS f(issue_id, ord)
    WHERE f.issue_id IN (SELECT target_issue_id FROM examined_rows)
),
-- Every row of each frontier that can be reported, and one row of each other
-- gap so that it is still counted.
evidence AS (
    SELECT r.id, r.source_issue_id, r.target_issue_id, r.origin, r.classification,
           r.provenance, r.note, r.source_owned
    FROM (SELECT e.*, row_number() OVER (PARTITION BY e.target_issue_id ORDER BY e.id) AS nth
          FROM examined_rows e) r
    JOIN targets t ON t.issue_id = r.target_issue_id
    WHERE r.nth <= CASE WHEN t.place <= {findings} THEN {per_finding} ELSE 1 END
),
reported AS (SELECT issue_id FROM targets WHERE place <= {findings}),
named_issues AS (
    SELECT i.id, i.thread_id, i.issue_number, i.status
    FROM issues i JOIN threads t ON t.id = i.thread_id AND t.user_id = $1
    WHERE i.merged_into_issue_id IS NULL
      AND i.id IN (SELECT unnest($3::int[])
                   UNION SELECT issue_id FROM reported
                   UNION SELECT source_issue_id FROM evidence
                         WHERE target_issue_id IN (SELECT issue_id FROM reported))
),
-- The full 1,600-row inert-evidence report repeats origins, classifications,
-- provenances and canonical:rule:/cbl-order: note prefixes. One string table,
-- numeric note suffixes and one target id per evidence group keep that complete
-- report inside the action's wire budget instead of truncating any finding or
-- evidence row.
note_tails AS (
    SELECT e.id,
           CASE WHEN e.note LIKE '{LEGACY_CBL_NOTE_PREFIX}%' THEN 1
                WHEN e.note LIKE '{backfill}%' THEN 3
                WHEN e.note LIKE '{LEGACY_CANONICAL_NOTE_PREFIX}%' THEN 2
                ELSE 0 END AS prefix_code,
           CASE WHEN e.note LIKE '{LEGACY_CBL_NOTE_PREFIX}%' THEN substring(e.note from {cbl_tail})
                WHEN e.note LIKE '{backfill}%' THEN substring(e.note from {backfill_tail})
                WHEN e.note LIKE '{LEGACY_CANONICAL_NOTE_PREFIX}%' THEN substring(e.note from {canonical_tail})
                ELSE e.note END AS tail
    FROM evidence e
),
dict AS MATERIALIZED (
    SELECT value, row_number() OVER (ORDER BY value)::int - 1 AS idx
    FROM (
        SELECT DISTINCT value FROM (
            SELECT t.tail AS value
            FROM note_tails t
            WHERE NOT (t.prefix_code <> 0 AND t.tail ~ '^(0|[1-9][0-9]{{0,17}})$')
            UNION SELECT e.origin FROM evidence e WHERE e.origin IS NOT NULL
            UNION SELECT e.classification FROM evidence e WHERE e.classification IS NOT NULL
            UNION SELECT e.provenance FROM evidence e WHERE e.provenance IS NOT NULL
        ) v
        WHERE value IS NOT NULL
    ) d
),
note_parts AS MATERIALIZED (
    SELECT t.id,
           CASE WHEN t.prefix_code <> 0 AND t.tail ~ '^(0|[1-9][0-9]{{0,17}})$'
                THEN t.prefix_code ELSE 0 END AS prefix_code,
           CASE WHEN t.prefix_code <> 0 AND t.tail ~ '^(0|[1-9][0-9]{{0,17}})$'
                THEN t.tail::bigint ELSE NULL END AS suffix,
           dn.idx + 1 AS fallback_idx
    FROM note_tails t
    LEFT JOIN dict dn ON dn.value =
        CASE WHEN t.prefix_code <> 0 AND t.tail ~ '^(0|[1-9][0-9]{{0,17}})$'
             THEN NULL ELSE t.tail END
),
encoded_evidence AS MATERIALIZED (
    SELECT e.id, e.source_issue_id, e.target_issue_id, e.source_owned,
           COALESCE(do_.idx + 1, 0) AS origin_idx,
           COALESCE(dc.idx + 1, 0) AS classification_idx,
           COALESCE(dp.idx + 1, 0) AS provenance_idx,
           np.prefix_code,
           COALESCE(np.suffix, np.fallback_idx::bigint, 0) AS note_value
    FROM evidence e
    LEFT JOIN dict do_ ON do_.value = e.origin
    LEFT JOIN dict dc ON dc.value = e.classification
    LEFT JOIN dict dp ON dp.value = e.provenance
    JOIN note_parts np ON np.id = e.id
),
grouped_evidence AS (
    SELECT target_issue_id,
           '[' || string_agg('[' ||
                    id || ',' || source_issue_id || ',' ||
                    origin_idx || ',' || classification_idx || ',' ||
                    provenance_idx || ',' || prefix_code || ',' ||
                    note_value || ',' ||
                    CASE WHEN source_owned THEN 'true' ELSE 'false' END ||
                    ']', ',' ORDER BY id) || ']' AS rows
    FROM encoded_evidence
    GROUP BY target_issue_id
)
SELECT '{{"strings":' || COALESCE((
           SELECT '[' || string_agg(to_jsonb(value)::text, ',' ORDER BY idx) || ']'
           FROM dict
       ), '[]') ||
       ',"evidence":' || COALESCE((
           SELECT '[' || string_agg('[' || target_issue_id || ',' || rows || ']', ','
                                   ORDER BY target_issue_id) || ']'
           FROM grouped_evidence
       ), '[]') ||
       ',"issues":' || COALESCE((
           SELECT '[' || string_agg(jsonb_build_array(id, thread_id, issue_number, status)::text, ',')
                  || ']' FROM named_issues
       ), '[]') ||
       ',"threads":' || COALESCE((
           SELECT '[' || string_agg(jsonb_build_array(t.id, t.status, t.title)::text, ',') || ']'
           FROM threads t
           WHERE t.user_id = $1
             AND (t.id = ANY($5::int[])
                  OR t.id IN (SELECT thread_id FROM named_issues))
       ), '[]') ||
       ',"lists":' || COALESCE((
           SELECT '[' || string_agg(jsonb_build_array(l.id, COALESCE(d.name, l.name))::text, ',')
                  || ']'
           FROM custom_cbl_lists l
           LEFT JOIN global_cbl_definition_adoptions a
                  ON a.custom_cbl_list_id = l.id AND a.user_id = $1
           LEFT JOIN global_cbl_definitions d ON d.id = a.definition_id
           WHERE l.user_id = $1
             AND (l.id = ANY($4::int[])
                  OR l.id IN (SELECT list_id FROM custom_cbl_entries
                              WHERE issue_id IN (SELECT issue_id FROM reported)))
       ), '[]') ||
       ',"prerequisites":' || COALESCE((
           SELECT '[' || string_agg(jsonb_build_array(
                        p.id, p.origin, p.classification, p.provenance)::text, ',') || ']'
           FROM dependencies p WHERE p.id = ANY($6::int[])
       ), '[]') || '}}'"#,
            legacy = legacy_ctes(),
            findings = MAX_REPORTED_FINDINGS,
            per_finding = MAX_EVIDENCE_PER_FINDING,
            backfill = format!("{LEGACY_CANONICAL_NOTE_PREFIX}backfill:"),
            cbl_tail = LEGACY_CBL_NOTE_PREFIX.len() + 1,
            canonical_tail = LEGACY_CANONICAL_NOTE_PREFIX.len() + 1,
            backfill_tail = LEGACY_CANONICAL_NOTE_PREFIX.len() + "backfill:".len() + 1,
        )
    })
}

/// One inert row inside its target group: `[id, source, origin_idx,
/// classification_idx, provenance_idx, note_prefix_code, note_value,
/// source_owned]`. Zero string indices are SQL NULL; any other index is
/// 1-based into `Detail::strings`. A nonzero `note_prefix_code` carries a
/// numeric note suffix in `note_value` instead of a full string.
type EncodedEvidenceRow = (i32, i32, usize, usize, usize, usize, i64, bool);

/// All reported inert rows for one target frontier.
type EncodedEvidenceGroup = (i32, Vec<EncodedEvidenceRow>);

pub(super) fn evidence_rows(
    groups: Vec<EncodedEvidenceGroup>,
    strings: &[String],
) -> Result<Vec<LegacyDependencyRow>, ApiError> {
    let lookup = |index: usize| -> Result<Option<String>, ApiError> {
        if index == 0 {
            return Ok(None);
        }
        strings
            .get(index - 1)
            .cloned()
            .map(Some)
            .ok_or_else(invalid)
    };
    let note = |prefix_code: usize, value: i64| -> Result<Option<String>, ApiError> {
        let prefix = match prefix_code {
            0 => {
                return lookup(usize::try_from(value).map_err(|_| invalid())?);
            }
            1 => LEGACY_CBL_NOTE_PREFIX,
            2 => LEGACY_CANONICAL_NOTE_PREFIX,
            3 => "canonical:rule-backfill:",
            _ => return Err(invalid()),
        };
        Ok(Some(format!("{prefix}{value}")))
    };
    let mut rows = Vec::new();
    for (target, group) in groups {
        for (
            id,
            source,
            origin,
            classification,
            provenance,
            prefix_code,
            note_value,
            source_owned,
        ) in group
        {
            rows.push(LegacyDependencyRow {
                id,
                source_issue_id: source,
                target_issue_id: target,
                origin: lookup(origin)?,
                classification: lookup(classification)?,
                provenance: lookup(provenance)?,
                note: note(prefix_code, note_value)?,
                source_owned,
            });
        }
    }
    Ok(rows)
}

/// Id, stored origin, classification and provenance.
type PrerequisiteHistory = (i32, Option<String>, Option<String>, Option<String>);

/// Origin, classification, note prefix and the number of such rows.
pub(super) type ClassCount = (Option<String>, Option<String>, Option<String>, usize);

#[derive(Deserialize)]
pub(super) struct Detail {
    pub(super) strings: Vec<String>,
    pub(super) evidence: Vec<EncodedEvidenceGroup>,
    pub(super) issues: Vec<(i32, i32, String, String)>,
    pub(super) threads: Vec<(i32, String, String)>,
    pub(super) lists: Vec<(i32, String)>,
    pub(super) prerequisites: Vec<PrerequisiteHistory>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evidence_rows_restore_null_numeric_and_fallback_notes() {
        let strings = vec!["converted".to_string(), "canonical:rule:007".to_string()];
        let groups = vec![(
            42,
            vec![
                (1, 10, 1, 0, 0, 0, 0, false),
                (2, 11, 0, 0, 0, 1, 1234, true),
                (3, 12, 0, 0, 0, 2, 88, false),
                (4, 13, 0, 0, 0, 3, 99, false),
                (5, 14, 0, 0, 0, 0, 2, true),
            ],
        )];
        let rows = evidence_rows(groups, &strings).expect("decode");
        assert_eq!(rows.len(), 5);
        assert_eq!(rows[0].origin.as_deref(), Some("converted"));
        assert_eq!(rows[0].note, None);
        assert_eq!(rows[0].target_issue_id, 42);
        assert_eq!(rows[1].note.as_deref(), Some("cbl-order:1234"));
        assert!(rows[1].source_owned);
        assert_eq!(
            rows[2].note.as_deref(),
            Some("canonical:rule-backfill:99")
        );
        assert_eq!(rows[3].note.as_deref(), Some("canonical:rule:88"));
        assert_eq!(rows[4].note.as_deref(), Some("canonical:rule:007"));
    }

    #[test]
    fn evidence_rows_fail_closed_on_corrupt_indices() {
        assert!(evidence_rows(vec![(1, vec![(1, 2, 0, 0, 0, 0, 9, false)])], &[]).is_err());
        assert!(evidence_rows(vec![(1, vec![(1, 2, 0, 0, 0, 4, 1, false)])], &[]).is_err());
        assert!(evidence_rows(vec![(1, vec![(1, 2, 0, 0, 0, 0, -1, false)])], &[]).is_err());
    }
}
