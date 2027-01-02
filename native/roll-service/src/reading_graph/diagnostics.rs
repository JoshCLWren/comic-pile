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
        compact::assemble_compact, prerequisite_provenance, validated_contained,
        LegacyDependencyEvidence, LegacyDependencyRow, OptionInputs,
    },
    reading_constraints::{ValidatedReadingInputs, MAX_REPORTED_EDGES, MAX_REPORTED_IDS},
    reading_inputs::{ReadingIssue, ReadingThread},
    ApiError, AppState,
};
use serde::de::DeserializeOwned;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use tokio_postgres::{IsolationLevel, Transaction};

mod sql;
pub(crate) use sql::{detail_statement, graph_statement};
use sql::{evidence_rows, ClassCount, Detail};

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
