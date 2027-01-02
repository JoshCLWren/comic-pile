//! Bounded reads behind `GET /api/v2/reading-graph` (#8384).
//!
//! The graph is judged from the compact snapshot (#7785). It keeps every series
//! that a Reading List, prerequisite or exclusion touches, so no cycle can be
//! cut off, and the next unread issue of every other series. A second read then
//! fetches names only for what the report mentions, and inert evidence only for
//! the frontiers it can name.

use super::{invalid_response, project, ReadingGraphResponse};
use crate::{
    auth::AuthenticatedUser,
    db,
    frontier_audit::{
        evidence_class, MAX_EVIDENCE_PER_FINDING, MAX_LEGACY_EVIDENCE_ROWS, MAX_REPORTED_FINDINGS,
    },
    option_inputs::{
        compact::{assemble_compact, compact_snapshot_ctes},
        prerequisite_provenance, validated_contained, LegacyDependencyEvidence,
        LegacyDependencyRow, OptionInputs,
    },
    reading_constraints::{ValidatedReadingInputs, MAX_REPORTED_EDGES, MAX_REPORTED_IDS},
    reading_inputs::{ReadingIssue, ReadingThread},
    reading_snapshot_sql::{LEGACY_CANONICAL_NOTE_PREFIX, LEGACY_CBL_NOTE_PREFIX},
    ApiError, AppState,
};
use serde::{de::DeserializeOwned, Deserialize};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::OnceLock;
use tokio_postgres::{IsolationLevel, Transaction};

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

fn evidence_rows(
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
type ClassCount = (Option<String>, Option<String>, Option<String>, usize);

#[derive(Deserialize)]
struct Detail {
    strings: Vec<String>,
    evidence: Vec<EncodedEvidenceGroup>,
    issues: Vec<(i32, i32, String, String)>,
    threads: Vec<(i32, String, String)>,
    lists: Vec<(i32, String)>,
    prerequisites: Vec<PrerequisiteHistory>,
}

/// The ids whose names the report can show.
#[derive(Default)]
struct Mentioned {
    frontiers: Vec<i32>,
    issues: BTreeSet<i32>,
    lists: BTreeSet<i32>,
    threads: BTreeSet<i32>,
    prerequisites: BTreeSet<i32>,
}

/// Mirrors the caps `project` and the frontier audit apply, erring towards more.
fn mentioned(validated: &ValidatedReadingInputs) -> Result<Mentioned, ApiError> {
    let mut mentioned = Mentioned {
        frontiers: validated
            .frontier_blockers()
            .map_err(|_| invalid())?
            .iter()
            .filter(|frontier| frontier.unsatisfied.is_empty())
            .map(|frontier| frontier.issue_id)
            .collect(),
        ..Mentioned::default()
    };
    let inputs = validated.inputs();
    mentioned.prerequisites = inputs
        .prerequisites
        .iter()
        .filter(|prerequisite| prerequisite.origin == "unknown")
        .take(MAX_REPORTED_IDS)
        .map(|prerequisite| prerequisite.prerequisite_id)
        .collect();
    let Some(problem) = validated.graph_problem() else {
        return Ok(mentioned);
    };
    let edges = problem.affected_edges.iter().take(MAX_REPORTED_EDGES).chain(
        problem
            .cycles
            .iter()
            .flat_map(|cycle| cycle.edges.iter().take(MAX_REPORTED_EDGES)),
    );
    for edge in edges {
        mentioned
            .issues
            .extend([edge.source_issue_id, edge.target_issue_id]);
        mentioned.lists.extend(edge.list_id);
    }
    mentioned.lists.extend(
        problem
            .affected_list_ids
            .iter()
            .take(MAX_REPORTED_IDS)
            .copied(),
    );
    mentioned.threads.extend(
        problem
            .affected_thread_ids
            .iter()
            .take(MAX_REPORTED_IDS)
            .copied(),
    );
    // Edge labels name the series of the edge, so its thread is needed too.
    mentioned.threads.extend(
        inputs
            .core
            .issues
            .iter()
            .filter(|issue| mentioned.issues.contains(&issue.id))
            .map(|issue| issue.thread_id),
    );
    Ok(mentioned)
}

/// Write the fetched names into the inputs. Nothing here changes the graph.
fn name_inputs(inputs: &mut OptionInputs, detail: &Detail) {
    let titles: HashMap<i32, &str> = detail
        .threads
        .iter()
        .map(|(id, _, title)| (*id, title.as_str()))
        .collect();
    for thread in &mut inputs.core.threads {
        if let Some(title) = titles.get(&thread.id) {
            thread.title = (*title).to_string();
        }
    }
    let lists: HashMap<i32, &str> = detail
        .lists
        .iter()
        .map(|(id, name)| (*id, name.as_str()))
        .collect();
    for list in &mut inputs.lists {
        if let Some(name) = lists.get(&list.list_id) {
            list.name = (*name).to_string();
        }
    }
    let history: HashMap<i32, _> = detail
        .prerequisites
        .iter()
        .map(|(id, origin, classification, provenance)| {
            (*id, (origin, classification, provenance))
        })
        .collect();
    for prerequisite in &mut inputs.prerequisites {
        if let Some((origin, classification, provenance)) =
            history.get(&prerequisite.prerequisite_id)
        {
            prerequisite.provenance = prerequisite_provenance(
                origin.as_deref().unwrap_or("unknown"),
                classification.as_deref(),
                (*provenance).clone(),
            );
        }
    }
}

/// A copy for lookups only: it adds issue numbers, and the evidence sources and
/// their series that the compact snapshot trimmed.
fn lookup_inputs(validated: &ValidatedReadingInputs, detail: &Detail) -> OptionInputs {
    let mut inputs = validated.inputs().clone();
    name_inputs(&mut inputs, detail);
    let mut named: HashMap<i32, _> = detail
        .issues
        .iter()
        .map(|(id, thread_id, number, status)| (*id, (*thread_id, number, status)))
        .collect();
    for issue in &mut inputs.core.issues {
        if let Some((_, number, status)) = named.remove(&issue.id) {
            issue.issue_number = number.clone();
            issue.status = status.clone();
        }
    }
    for (id, thread_id, number, status) in &detail.issues {
        if named.contains_key(id) {
            inputs.core.issues.push(ReadingIssue {
                id: *id,
                thread_id: *thread_id,
                position: 0,
                status: status.clone(),
                issue_number: number.clone(),
                on_sale_date: None,
            });
        }
    }
    let known: HashSet<i32> = inputs.core.threads.iter().map(|thread| thread.id).collect();
    inputs.core.threads.extend(
        detail
            .threads
            .iter()
            .filter(|(id, _, _)| !known.contains(id))
            .map(|(id, status, title)| ReadingThread {
                id: *id,
                status: status.clone(),
                title: title.clone(),
            }),
    );
    inputs
}

/// Total inert rows, and those examined counted by evidence class.
struct InertSummary {
    total: usize,
    examined: usize,
    counts: BTreeMap<String, usize>,
}

fn inert_summary(
    total: i64,
    groups: Vec<ClassCount>,
) -> Result<InertSummary, ApiError> {
    let total = usize::try_from(total).map_err(|_| invalid())?;
    let mut counts = BTreeMap::new();
    for (origin, classification, note, count) in groups {
        let class = evidence_class(&LegacyDependencyRow {
            id: 0,
            source_issue_id: 0,
            target_issue_id: 0,
            origin,
            classification,
            provenance: None,
            note,
            source_owned: false,
        });
        *counts.entry(class.to_string()).or_insert(0) += count;
    }
    Ok(InertSummary {
        total,
        examined: total.min(MAX_LEGACY_EVIDENCE_ROWS),
        counts,
    })
}

async fn read(tx: &Transaction<'_>, user_id: i32) -> Result<ReadingGraphResponse, ApiError> {
    let row = tx
        .query_one(graph_statement(), &[&user_id])
        .await
        .map_err(db::query_error)?;
    let snapshot = decode(&db::snapshot_cost::read_projection(&row)?)?;
    let inputs = assemble_compact(snapshot)?;
    if !inputs.unresolved.is_empty() {
        return Ok(invalid_response(&inputs));
    }
    let groups: String = row.try_get(2).map_err(db::query_error)?;
    let inert = inert_summary(row.try_get(1).map_err(db::query_error)?, decode(&groups)?)?;
    let unnamed = inputs.clone();
    let mut validated = validated_contained(inputs)?;
    let mentioned = mentioned(&validated)?;

    let ids = |set: &BTreeSet<i32>| set.iter().copied().collect::<Vec<_>>();
    let (issues, lists, threads, prerequisites) = (
        ids(&mentioned.issues),
        ids(&mentioned.lists),
        ids(&mentioned.threads),
        ids(&mentioned.prerequisites),
    );
    let row = tx
        .query_one(
            detail_statement(),
            &[
                &user_id,
                &mentioned.frontiers,
                &issues,
                &lists,
                &threads,
                &prerequisites,
            ],
        )
        .await
        .map_err(db::query_error)?;
    let detail: Detail = decode(&db::snapshot_cost::read_projection(&row)?)?;

    // Cycle messages quote series and list names, so judge a broken graph
    // again with the names in place.
    if validated.graph_problem().is_some() {
        let mut named = unnamed;
        name_inputs(&mut named, &detail);
        validated = validated_contained(named)?;
    }
    let lookups = lookup_inputs(&validated, &detail);
    let legacy =
        LegacyDependencyEvidence::from_rows(evidence_rows(detail.evidence, &detail.strings)?);
    let mut response = project(&lookups, &validated, Some(&legacy));
    if let Some(audit) = response.frontier_audit.as_mut() {
        audit.inert_evidence_rows = inert.examined;
        audit.inert_evidence_omitted = inert.total.saturating_sub(inert.examined);
        audit.inert_evidence_truncated = inert.total > inert.examined;
        audit.inert_evidence_counts = inert.counts;
    }
    Ok(response)
}

/// Both reads in one read-only transaction, so they describe the same library.
pub(super) async fn load(
    state: &AppState,
    user: AuthenticatedUser,
) -> Result<ReadingGraphResponse, ApiError> {
    let mut connection = db::checkout(state).await?;
    tokio::time::timeout(db::db_budget(state), async {
        let tx = connection
            .build_transaction()
            .isolation_level(IsolationLevel::RepeatableRead)
            .read_only(true)
            .start()
            .await
            .map_err(db::query_error)?;
        let response = read(&tx, user.id()).await?;
        tx.rollback().await.map_err(db::query_error)?;
        Ok(response)
    })
    .await
    .map_err(|error| {
        tracing::debug!(
            error_kind = crate::error_kind(&error),
            "reading graph read timed out"
        );
        ApiError::database_unavailable()
    })?
}

fn decode<T: DeserializeOwned>(encoded: &str) -> Result<T, ApiError> {
    serde_json::from_str(encoded).map_err(|error| {
        tracing::error!(%error, "Invalid reading graph projection");
        invalid()
    })
}

fn invalid() -> ApiError {
    ApiError::Internal("Invalid reading snapshot".to_string())
}

#[cfg(test)]
mod tests;
