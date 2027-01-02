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
    frontier_audit::{evidence_class, MAX_LEGACY_EVIDENCE_ROWS},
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

mod detail;
pub(crate) use detail::detail_statement;

/// Where the frontier audit starts: the `next_audit_cursor` of the last page.
#[derive(Debug, Default, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct AuditPage {
    /// Omit for the first page.
    pub audit_cursor: Option<u32>,
}

/// Drives the read from the unread owned issues, through the target index.
const UNREAD_TARGETS: &str =
    "JOIN owned_issues ti ON ti.id = d.target_issue_id AND ti.status = 'unread'";

/// Inert converted or legacy rows into an owned unread issue (#4198).
/// `targets` joins each row `d` to its target as `ti`; `$1` is the reader.
///
/// The source is looked up by key. Joining it to a materialized `owned_issues`
/// lets the planner, which can guess one row for it, scan the whole library
/// once per row. `OFFSET 0` keeps the lookup from folding back into that join.
fn inert_rows(targets: &str) -> String {
    format!(
        r#"SELECT d.id, d.source_issue_id, d.target_issue_id, d.origin, d.classification,
           d.provenance, d.note, (si.id IS NOT NULL) AS source_owned
    FROM dependencies d
    {targets}
    LEFT JOIN LATERAL (
        SELECT i.id, i.status FROM issues i
        JOIN threads t ON t.id = i.thread_id AND t.user_id = $1
        WHERE i.id = d.source_issue_id AND i.merged_into_issue_id IS NULL
        OFFSET 0 -- // not-pagination: planner fence, returns every row
    ) si ON true
    WHERE (d.origin = 'converted'
           OR (d.origin IS NULL AND d.note IS NOT NULL
               AND (d.note LIKE '{LEGACY_CBL_NOTE_PREFIX}%'
                    OR d.note LIKE '{LEGACY_CANONICAL_NOTE_PREFIX}%')))
      AND (si.id IS NULL OR si.status <> 'read')"#
    )
}

/// Those rows cut to the audit budget, which the class counts describe.
fn legacy_ctes() -> String {
    format!(
        r#"legacy_rows AS MATERIALIZED (
    {rows}
    ORDER BY d.id
    LIMIT {probe}
),
examined_rows AS (SELECT * FROM legacy_rows ORDER BY id LIMIT {cap})"#,
        rows = inert_rows(UNREAD_TARGETS),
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

/// One inert row, sent as an array so its field names are not repeated.
type EvidenceRow = (
    i32,
    i32,
    i32,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    bool,
);

fn evidence_rows(rows: Vec<EvidenceRow>) -> Vec<LegacyDependencyRow> {
    rows.into_iter()
        .map(
            |(id, source, target, origin, classification, provenance, note, source_owned)| {
                LegacyDependencyRow {
                    id,
                    source_issue_id: source,
                    target_issue_id: target,
                    origin,
                    classification,
                    provenance,
                    note,
                    source_owned,
                }
            },
        )
        .collect()
}

/// Id, stored origin, classification and provenance.
type PrerequisiteHistory = (i32, Option<String>, Option<String>, Option<String>);

/// Origin, classification, note prefix and the number of such rows.
type ClassCount = (Option<String>, Option<String>, Option<String>, usize);

#[derive(Deserialize)]
struct Detail {
    evidence: Vec<EvidenceRow>,
    issues: Vec<(i32, i32, String, String)>,
    threads: Vec<(i32, String, String)>,
    lists: Vec<(i32, String)>,
    prerequisites: Vec<PrerequisiteHistory>,
    /// Unprotected frontiers with inert evidence, over all pages.
    gaps: usize,
    /// The cursor of the next evidence page, if there is one.
    next: Option<usize>,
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

async fn read(
    tx: &Transaction<'_>,
    user_id: i32,
    cursor: i64,
) -> Result<ReadingGraphResponse, ApiError> {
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
                &cursor,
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
    let legacy = LegacyDependencyEvidence::from_rows(evidence_rows(detail.evidence));
    let mut response = project(&lookups, &validated, Some(&legacy));
    response.next_audit_cursor = detail.next;
    if let Some(audit) = response.frontier_audit.as_mut() {
        // This page holds rows for its own findings only, so count the rest.
        audit.unprotected_frontiers = detail.gaps;
        audit.findings_omitted = detail.gaps.saturating_sub(audit.findings.len());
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
    page: AuditPage,
) -> Result<ReadingGraphResponse, ApiError> {
    let cursor = i64::from(page.audit_cursor.unwrap_or_default());
    let mut connection = db::checkout(state).await?;
    tokio::time::timeout(db::db_budget(state), async {
        let tx = connection
            .build_transaction()
            .isolation_level(IsolationLevel::RepeatableRead)
            .read_only(true)
            .start()
            .await
            .map_err(db::query_error)?;
        // The planner prices these reads far above their cost, so on a large
        // library JIT compilation alone can outlast the request budget
        // (#8294). `SET LOCAL` ends with this transaction.
        tx.batch_execute("SET LOCAL jit = off")
            .await
            .map_err(db::query_error)?;
        let response = read(&tx, user.id(), cursor).await?;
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
