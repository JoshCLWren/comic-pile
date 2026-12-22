//! Owner-scoped reading-graph diagnostics and safe constraint repair.
//!
//! The graph is projected from the same single-statement Reading List snapshot that
//! Roll, Queue and the reading-boundary resources use. Nothing here performs a
//! second eligibility interpretation: the Rust constraint validator is the one
//! authority that both rejects new cycles and isolates a persisted one.
//!
//! A persisted cycle must never turn an unaffected reader's request into a 500.
//! This resource names the exact stored edges that close the cycle, identifies
//! the affected Reading Lists and Threads, and exposes owner-scoped repair
//! actions that remove only the selected constraint. A repair never deletes an
//! Issue, read state, rating, history event, or another reader's row.

use crate::{
    auth::AuthenticatedUser, db, option_inputs, option_inputs::OptionInputs,
    reading_constraints::ValidationError, roll_resources::pool_version, ApiError, AppState,
};
use axum::{
    extract::State,
    http::{HeaderMap, StatusCode},
    response::Response,
    Json,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::sync::Arc;
use tokio_postgres::Transaction;

mod status;
pub(crate) mod write_guard;
pub use status::ReadingGraphStatus;

// The one canonical set of recovery/reporting budgets lives in
// `reading_constraints::recovery_bounds` and is re-exported here; this
// module must not redeclare literals that could drift from the analyzer
// that stores the bounded collections this projection reports.
use crate::reading_constraints::{
    MAX_REPAIR_OPTIONS, MAX_REPORTED_CYCLES, MAX_REPORTED_EDGES, MAX_REPORTED_IDS,
    MAX_SNAPSHOT_ISSUES, MAX_SNAPSHOT_LISTS, MAX_SNAPSHOT_THREADS,
};

/// One issue endpoint as a reader sees it, never a bare database identifier.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct ReadingGraphIssue {
    pub issue_id: i32,
    pub issue_number: String,
    pub thread_id: i32,
    pub series_title: String,
}

/// One stored requirement that participates in a cycle.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct ReadingGraphEdge {
    pub source: ReadingGraphIssue,
    pub target: ReadingGraphIssue,
    pub origin: String,
    pub kind: String,
    pub list_id: Option<i32>,
    pub list_name: Option<String>,
    pub prerequisite_id: Option<i32>,
}

/// One cycle with its concrete edge path.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct ReadingGraphCycle {
    pub message: String,
    pub edges: Vec<ReadingGraphEdge>,
}

/// One affected Reading List.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct ReadingGraphList {
    pub list_id: i32,
    pub name: String,
    pub mode: String,
}

/// One affected Thread.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct ReadingGraphThread {
    pub thread_id: i32,
    pub title: String,
}

/// One owner-scoped repair the reader can preview and apply.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct ReadingGraphRepairOption {
    pub action: String,
    pub label: String,
    pub detail: String,
    pub list_id: Option<i32>,
    pub issue_id: Option<i32>,
    pub prerequisite_id: Option<i32>,
}

/// Complete graph state. `status` is `ok`, `cycle`, or `invalid`.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct ReadingGraphResponse {
    pub status: ReadingGraphStatus,
    pub cycles: Vec<ReadingGraphCycle>,
    pub cyclic_issue_ids: Vec<i32>,
    pub affected_lists: Vec<ReadingGraphList>,
    pub affected_threads: Vec<ReadingGraphThread>,
    pub repairs: Vec<ReadingGraphRepairOption>,
    /// Total count of unresolved references.
    pub unresolved_reference_count: usize,
    /// Read-only frontier audit (#4198): current unread frontiers that Reading List
    /// would offer while inert legacy/converted dependency evidence still
    /// records possible reader intent. `null` while the graph is invalid or in
    /// repair previews, which project in-memory states rather than stored data.
    pub frontier_audit: Option<crate::frontier_audit::FrontierAuditReport>,
}

/// One validated repair action.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReadingGraphRepairAction {
    /// Delete one owned Reading List. Entries cascade; reading history does not.
    DeleteList { list_id: i32 },
    /// Remove one reader-authored prerequisite edge.
    DeletePrerequisite { prerequisite_id: i32 },
    /// Remove one issue placement from one owned Reading List.
    DeleteListEntry { list_id: i32, issue_id: i32 },
}

/// Flat wire request so a preview never depends on tagged-enum deserialization.
#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ReadingGraphRepairRequest {
    pub action: String,
    pub list_id: Option<i32>,
    pub issue_id: Option<i32>,
    pub prerequisite_id: Option<i32>,
    /// Preview by default. A repair applies only when this is explicitly true.
    #[serde(default)]
    pub confirm: bool,
}

impl ReadingGraphRepairRequest {
    fn action(&self) -> Result<ReadingGraphRepairAction, crate::ApiError> {
        match self.action.as_str() {
            "delete_list" => self
                .list_id
                .map(|list_id| ReadingGraphRepairAction::DeleteList { list_id })
                .ok_or_else(|| crate::ApiError::BadRequest("list_id is required".to_string())),
            "delete_prerequisite" => self
                .prerequisite_id
                .map(
                    |prerequisite_id| ReadingGraphRepairAction::DeletePrerequisite {
                        prerequisite_id,
                    },
                )
                .ok_or_else(|| {
                    crate::ApiError::BadRequest("prerequisite_id is required".to_string())
                }),
            "delete_list_entry" => match (self.list_id, self.issue_id) {
                (Some(list_id), Some(issue_id)) => {
                    Ok(ReadingGraphRepairAction::DeleteListEntry { list_id, issue_id })
                }
                _ => Err(crate::ApiError::BadRequest(
                    "list_id and issue_id are required".to_string(),
                )),
            },
            _ => Err(crate::ApiError::BadRequest(
                "action must be delete_list, delete_prerequisite or delete_list_entry".to_string(),
            )),
        }
    }
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ReadingGraphRepairResponse {
    pub applied: bool,
    pub status_before: String,
    pub status_after: String,
    pub removed: String,
    pub graph: ReadingGraphResponse,
}

pub(crate) fn cycle_conflict(
    error: ValidationError,
    inputs: &option_inputs::OptionInputs,
) -> ApiError {
    match error {
        ValidationError::Cycle { edges, .. } => {
            let titles: BTreeMap<i32, &str> = inputs
                .core
                .threads
                .iter()
                .map(|thread| (thread.id, thread.title.as_str()))
                .collect();
            let numbers: BTreeMap<i32, String> = inputs
                .core
                .issues
                .iter()
                .map(|issue| {
                    (
                        issue.id,
                        format!(
                            "{} #{}",
                            titles.get(&issue.thread_id).copied().unwrap_or("Series"),
                            issue.issue_number
                        ),
                    )
                })
                .collect();
            let path = edges
                .iter()
                .map(|edge| {
                    format!(
                        "{} --[{}]--> {}",
                        numbers
                            .get(&edge.source_issue_id)
                            .cloned()
                            .unwrap_or_else(|| format!("Issue {}", edge.source_issue_id)),
                        edge.origin,
                        numbers
                            .get(&edge.target_issue_id)
                            .cloned()
                            .unwrap_or_else(|| format!("Issue {}", edge.target_issue_id)),
                    )
                })
                .collect::<Vec<_>>()
                .join(" -> ");
            ApiError::Conflict(format!(
                "Reading constraint cycle: {path}. Nothing was changed."
            ))
        }
        ValidationError::InvalidSnapshot { message } => ApiError::Unprocessable(message),
    }
}

/// Custom CBL authoring uses FastAPI's structured 422 cycle contract
/// (`detail.code` / `detail.path`) rather than the graph diagnostic 409.
pub(crate) fn custom_cbl_cycle_conflict(
    error: ValidationError,
    inputs: &option_inputs::OptionInputs,
) -> ApiError {
    match error {
        ValidationError::Cycle { message, edges } => {
            let titles: BTreeMap<i32, &str> = inputs
                .core
                .threads
                .iter()
                .map(|thread| (thread.id, thread.title.as_str()))
                .collect();
            let thread_ids: BTreeMap<i32, i32> = inputs
                .core
                .issues
                .iter()
                .map(|issue| (issue.id, issue.thread_id))
                .collect();
            let names: BTreeMap<i32, String> = inputs
                .core
                .issues
                .iter()
                .map(|issue| {
                    (
                        issue.id,
                        format!(
                            "{} #{}",
                            titles.get(&issue.thread_id).copied().unwrap_or("Series"),
                            issue.issue_number
                        ),
                    )
                })
                .collect();
            let human_path = edges
                .iter()
                .map(|edge| {
                    format!(
                        "{} --[{}]--> {}",
                        names
                            .get(&edge.source_issue_id)
                            .cloned()
                            .unwrap_or_else(|| format!("Issue #{}", edge.source_issue_id)),
                        edge.origin,
                        names
                            .get(&edge.target_issue_id)
                            .cloned()
                            .unwrap_or_else(|| format!("Issue #{}", edge.target_issue_id)),
                    )
                })
                .collect::<Vec<_>>()
                .join(" -> ");
            let path = edges
                .iter()
                .map(|edge| {
                    json!({
                        "source_issue_id": edge.source_issue_id,
                        "source_thread_id": thread_ids.get(&edge.source_issue_id).copied(),
                        "source_issue_name": names
                            .get(&edge.source_issue_id)
                            .cloned()
                            .unwrap_or_else(|| format!("Issue #{}", edge.source_issue_id)),
                        "target_issue_id": edge.target_issue_id,
                        "target_thread_id": thread_ids.get(&edge.target_issue_id).copied(),
                        "target_issue_name": names
                            .get(&edge.target_issue_id)
                            .cloned()
                            .unwrap_or_else(|| format!("Issue #{}", edge.target_issue_id)),
                        "origin": edge.origin,
                        "prerequisite_origin": edge.prerequisite_origin,
                        "provenance": edge.provenance,
                    })
                })
                .collect::<Vec<_>>();
            let detail = if message.is_empty() {
                json!({
                    "code": "reading_list_cycle",
                    "message": format!("Reading constraint cycle: {human_path}. Nothing was changed."),
                    "path": path,
                })
            } else {
                json!({
                    "code": "reading_list_cycle",
                    "message": message,
                    "path": path,
                })
            };
            ApiError::structured(StatusCode::UNPROCESSABLE_ENTITY, detail)
        }
        ValidationError::InvalidSnapshot { message } => ApiError::Unprocessable(message),
    }
}

/// Bounded issue/title lookups for projection: materialize only the
/// issue/thread ids the capped graph report references (callers derive
/// those sets from the already-capped problem collections), scanning at
/// most the canonical snapshot issue/thread budgets. Issues whose thread
/// has no owned title row are dropped, exactly as the unbounded version.
fn issue_lookup(
    inputs: &OptionInputs,
    needed_issue_ids: &HashSet<i32>,
    needed_thread_ids: &HashSet<i32>,
) -> (BTreeMap<i32, ReadingGraphIssue>, BTreeMap<i32, String>) {
    let mut examined = 0usize;
    let mut candidates: Vec<&crate::reading_inputs::ReadingIssue> = Vec::new();
    let mut thread_ids: HashSet<i32> = needed_thread_ids.clone();
    for issue in &inputs.core.issues {
        if examined >= MAX_SNAPSHOT_ISSUES {
            break;
        }
        examined = examined.saturating_add(1);
        if needed_issue_ids.contains(&issue.id) {
            thread_ids.insert(issue.thread_id);
            candidates.push(issue);
        }
    }
    let mut titles: BTreeMap<i32, String> = BTreeMap::new();
    for thread in &inputs.core.threads {
        if examined >= MAX_SNAPSHOT_ISSUES.saturating_add(MAX_SNAPSHOT_THREADS) {
            break;
        }
        examined = examined.saturating_add(1);
        if thread_ids.contains(&thread.id) {
            titles.insert(thread.id, thread.title.clone());
        }
    }
    let issues = candidates
        .into_iter()
        .filter_map(|issue| {
            Some((
                issue.id,
                ReadingGraphIssue {
                    issue_id: issue.id,
                    issue_number: issue.issue_number.clone(),
                    thread_id: issue.thread_id,
                    series_title: titles.get(&issue.thread_id)?.clone(),
                },
            ))
        })
        .collect();
    (issues, titles)
}

/// Bounded list lookup for projection: only the affected list ids the
/// capped report references materialize, scanning at most the canonical
/// snapshot-lists budget.
fn list_lookup(
    inputs: &OptionInputs,
    needed_list_ids: &HashSet<i32>,
) -> BTreeMap<i32, ReadingGraphList> {
    let mut examined = 0usize;
    let mut lists = BTreeMap::new();
    for list in &inputs.lists {
        if examined >= MAX_SNAPSHOT_LISTS {
            break;
        }
        examined = examined.saturating_add(1);
        if needed_list_ids.contains(&list.list_id) {
            lists.insert(
                list.list_id,
                ReadingGraphList {
                    list_id: list.list_id,
                    name: list.name.clone(),
                    mode: list.mode.clone(),
                },
            );
        }
    }
    lists
}

fn origin_kind(origin: &str, has_prerequisite: bool) -> &'static str {
    if has_prerequisite {
        "prerequisite"
    } else if origin.contains("strict order") {
        "strict_order"
    } else if origin.contains("after_previous") {
        "after_previous"
    } else if origin.contains("hold") {
        "hold"
    } else if origin.contains("series order") {
        "series_order"
    } else {
        "other"
    }
}

fn prerequisite_id(origin: &str) -> Option<i32> {
    origin
        .strip_prefix("prerequisite ")
        .and_then(|rest| rest.split_whitespace().next())
        .and_then(|value| value.parse().ok())
}

fn push_repairs(
    edge: &crate::reading_constraints::ConstraintEdge,
    issues: &BTreeMap<i32, ReadingGraphIssue>,
    lists: &BTreeMap<i32, ReadingGraphList>,
    repairs: &mut Vec<ReadingGraphRepairOption>,
    repair_keys: &mut BTreeSet<String>,
) {
    let Some(source) = issues.get(&edge.source_issue_id) else {
        return;
    };
    let Some(target) = issues.get(&edge.target_issue_id) else {
        return;
    };
    if let Some(list_id) = edge.list_id {
        let key = format!("delete_list:{list_id}");
        if repair_keys.insert(key) {
            if let Some(list) = lists.get(&list_id) {
                repairs.push(ReadingGraphRepairOption {
                    action: "delete_list".to_string(),
                    label: format!("Delete Reading List \u{201c}{}\u{201d}", list.name),
                    detail: "Removes this list's ordering constraints. Issues, reads, ratings and history are preserved.".to_string(),
                    list_id: Some(list_id),
                    issue_id: None,
                    prerequisite_id: None,
                });
            }
        }
        let key = format!("delete_list_entry:{list_id}:{}", edge.target_issue_id);
        if repair_keys.insert(key) {
            repairs.push(ReadingGraphRepairOption {
                action: "delete_list_entry".to_string(),
                label: format!(
                    "Remove {} #{} from \u{201c}{}\u{201d}",
                    target.series_title,
                    target.issue_number,
                    lists.get(&list_id).map(|list| list.name.as_str()).unwrap_or("Reading List")
                ),
                detail: "Removes only this list placement. The issue, its read state and its history are preserved.".to_string(),
                list_id: Some(list_id),
                issue_id: Some(edge.target_issue_id),
                prerequisite_id: None,
            });
        }
    }
    if edge.prerequisite_origin.is_some() {
        if let Some(prerequisite_id) = prerequisite_id(&edge.origin) {
            let key = format!("delete_prerequisite:{prerequisite_id}");
            if repair_keys.insert(key) {
                repairs.push(ReadingGraphRepairOption {
                    action: "delete_prerequisite".to_string(),
                    label: format!(
                        "Remove prerequisite {} #{} \u{2192} {} #{}",
                        source.series_title,
                        source.issue_number,
                        target.series_title,
                        target.issue_number
                    ),
                    detail: "Removes only this reader prerequisite. Read state and history are preserved.".to_string(),
                    list_id: None,
                    issue_id: None,
                    prerequisite_id: Some(prerequisite_id),
                });
            }
        }
    }
}

pub(crate) fn project(
    inputs: &OptionInputs,
    validated: &crate::reading_constraints::ValidatedReadingInputs,
    legacy: Option<&option_inputs::LegacyDependencyEvidence>,
) -> ReadingGraphResponse {
    // Derive the lookup id sets from the already-capped problem
    // collections before materializing any map (bounded lookups above):
    // at most the reported-edge endpoints and affected ids per collection.
    let (mut needed_issues, mut needed_lists, mut needed_threads) =
        (HashSet::new(), HashSet::new(), HashSet::new());
    if let Some(problem) = validated.graph_problem() {
        for edge in problem.affected_edges.iter().take(MAX_REPORTED_EDGES) {
            needed_issues.insert(edge.source_issue_id);
            needed_issues.insert(edge.target_issue_id);
            if let Some(list_id) = edge.list_id {
                needed_lists.insert(list_id);
            }
        }
        for cycle in problem.cycles.iter().take(MAX_REPORTED_CYCLES) {
            for edge in cycle.edges.iter().take(MAX_REPORTED_EDGES) {
                needed_issues.insert(edge.source_issue_id);
                needed_issues.insert(edge.target_issue_id);
                if let Some(list_id) = edge.list_id {
                    needed_lists.insert(list_id);
                }
            }
        }
        needed_lists.extend(problem.affected_list_ids.iter().take(MAX_REPORTED_IDS));
        needed_threads.extend(problem.affected_thread_ids.iter().take(MAX_REPORTED_IDS));
    }
    let (issues, titles) = issue_lookup(inputs, &needed_issues, &needed_threads);
    let lists = list_lookup(inputs, &needed_lists);
    let mut repairs: Vec<ReadingGraphRepairOption> = vec![];
    let mut repair_keys: BTreeSet<String> = BTreeSet::new();
    let mut cycles = vec![];
    let mut edge_count = 0usize;
    if let Some(problem) = validated.graph_problem() {
        // Bound the scan before iterating: at most the reported-edge budget
        // of stored affected edges is ever examined for repairs, and the
        // scan stops as soon as the repair cap is filled.
        for edge in problem.affected_edges.iter().take(MAX_REPORTED_EDGES) {
            if repairs.len() >= MAX_REPAIR_OPTIONS {
                break;
            }
            push_repairs(edge, &issues, &lists, &mut repairs, &mut repair_keys);
        }
        for cycle in problem.cycles.iter().take(MAX_REPORTED_CYCLES) {
            let mut edges = vec![];
            for edge in cycle.edges.iter().take(MAX_REPORTED_EDGES) {
                let (Some(source), Some(target)) = (
                    issues.get(&edge.source_issue_id),
                    issues.get(&edge.target_issue_id),
                ) else {
                    continue;
                };
                edges.push(ReadingGraphEdge {
                    source: source.clone(),
                    target: target.clone(),
                    origin: edge.origin.clone(),
                    kind: origin_kind(&edge.origin, edge.prerequisite_origin.is_some()).to_string(),
                    list_id: edge.list_id,
                    list_name: edge
                        .list_id
                        .and_then(|list_id| lists.get(&list_id).map(|list| list.name.clone())),
                    prerequisite_id: edge
                        .prerequisite_origin
                        .is_some()
                        .then(|| prerequisite_id(&edge.origin))
                        .flatten(),
                });
                edge_count += 1;
                if edge_count >= MAX_REPORTED_EDGES {
                    break;
                }
            }
            cycles.push(ReadingGraphCycle {
                message: cycle.message.clone(),
                edges,
            });
            if edge_count >= MAX_REPORTED_EDGES {
                break;
            }
        }
    }
    repairs.truncate(MAX_REPAIR_OPTIONS);
    // Take before mapping/collecting so traversal and allocation of every
    // reported collection stop at its cap instead of after processing the
    // whole stored graph problem.
    let affected_lists = validated
        .graph_problem()
        .into_iter()
        .flat_map(|problem| problem.affected_list_ids.iter().take(MAX_REPORTED_IDS))
        .filter_map(|list_id| lists.get(list_id).cloned())
        .collect();
    let affected_threads = validated
        .graph_problem()
        .into_iter()
        .flat_map(|problem| problem.affected_thread_ids.iter().take(MAX_REPORTED_IDS))
        .filter_map(|thread_id| {
            titles.get(thread_id).map(|title| ReadingGraphThread {
                thread_id: *thread_id,
                title: title.clone(),
            })
        })
        .collect();
    let cyclic_issue_ids = validated
        .graph_problem()
        .map(|problem| {
            problem
                .cyclic_issue_ids
                .iter()
                .take(MAX_REPORTED_IDS)
                .copied()
                .collect()
        })
        .unwrap_or_default();
    ReadingGraphResponse {
        status: ReadingGraphStatus::of(inputs, Some(validated)),
        cycles,
        cyclic_issue_ids,
        affected_lists,
        affected_threads,
        repairs,
        unresolved_reference_count: inputs.unresolved.len(),
        frontier_audit: legacy
            .map(|rows| crate::frontier_audit::audit_frontiers(inputs, validated, rows)),
    }
}

fn repair_receipt_context(action: &ReadingGraphRepairAction) -> serde_json::Value {
    match action {
        ReadingGraphRepairAction::DeleteList { list_id } => {
            json!({"action": "delete_list", "list_id": list_id})
        }
        ReadingGraphRepairAction::DeletePrerequisite { prerequisite_id } => {
            json!({"action": "delete_prerequisite", "prerequisite_id": prerequisite_id})
        }
        ReadingGraphRepairAction::DeleteListEntry { list_id, issue_id } => {
            json!({"action": "delete_list_entry", "list_id": list_id, "issue_id": issue_id})
        }
    }
}

async fn repair_receipt_exists(
    tx: &Transaction<'_>,
    user_id: i32,
    action: &ReadingGraphRepairAction,
) -> Result<bool, crate::ApiError> {
    let context = repair_receipt_context(action).to_string();
    let receipt = tx
        .query_opt(
            "SELECT id FROM events
             WHERE user_id=$1 AND type='reading_graph_repair'
               AND context::jsonb @> $2::text::jsonb
             ORDER BY id DESC LIMIT 1",
            &[&user_id, &context],
        )
        .await
        .map_err(db::query_error)?;
    Ok(receipt.is_some())
}

async fn record_repair_receipt(
    tx: &Transaction<'_>,
    user_id: i32,
    action: &ReadingGraphRepairAction,
) -> Result<(), crate::ApiError> {
    let context = repair_receipt_context(action).to_string();
    tx.execute(
        "INSERT INTO events (type,timestamp,user_id,context)
         VALUES ('reading_graph_repair',NOW(),$1,$2::text::json)",
        &[&user_id, &context],
    )
    .await
    .map_err(db::query_error)?;
    Ok(())
}

fn repair_target_exists(inputs: &OptionInputs, action: &ReadingGraphRepairAction) -> bool {
    match action {
        ReadingGraphRepairAction::DeleteList { list_id } => {
            inputs.lists.iter().any(|list| list.list_id == *list_id)
        }
        ReadingGraphRepairAction::DeletePrerequisite { prerequisite_id } => inputs
            .prerequisites
            .iter()
            .any(|prerequisite| prerequisite.prerequisite_id == *prerequisite_id),
        ReadingGraphRepairAction::DeleteListEntry { list_id, issue_id } => inputs
            .lists
            .iter()
            .find(|list| list.list_id == *list_id)
            .is_some_and(|list| list.entries.iter().any(|entry| entry.issue_id == *issue_id)),
    }
}

fn repair_is_offered(
    options: &[ReadingGraphRepairOption],
    action: &ReadingGraphRepairAction,
) -> bool {
    options.iter().any(|option| match action {
        ReadingGraphRepairAction::DeleteList { list_id } => {
            option.action == "delete_list" && option.list_id == Some(*list_id)
        }
        ReadingGraphRepairAction::DeletePrerequisite { prerequisite_id } => {
            option.action == "delete_prerequisite"
                && option.prerequisite_id == Some(*prerequisite_id)
        }
        ReadingGraphRepairAction::DeleteListEntry { list_id, issue_id } => {
            option.action == "delete_list_entry"
                && option.list_id == Some(*list_id)
                && option.issue_id == Some(*issue_id)
        }
    })
}

fn invalid_response(inputs: &OptionInputs) -> ReadingGraphResponse {
    ReadingGraphResponse {
        status: ReadingGraphStatus::Invalid,
        cycles: vec![],
        cyclic_issue_ids: vec![],
        affected_lists: vec![],
        affected_threads: vec![],
        repairs: vec![],
        unresolved_reference_count: inputs.unresolved.len(),
        frontier_audit: None,
    }
}

/// Read the owner-scoped Reading List graph with repair options.
#[utoipa::path(
    get,
    path = "/api/v2/reading-graph",
    tag = "reading-graph",
    operation_id = "reading_graph",
    description = "Owner-scoped projection of the complete Reading List graph. A persisted cycle is isolated to its affected Threads and Reading Lists; every cycle edge names its series, issue and stored origin. The read-only frontier audit names current unread frontiers that Reading List would offer while inert legacy or converted dependency evidence still records possible reader intent; the report is manual-review evidence only (#4198).",
    responses(
        (status = 200, description = "Graph status, cycles and safe repair options", body = ReadingGraphResponse),
        (status = 304, description = "The browser's validator still matches the reader's library version"),
        (status = 401, description = "Not authenticated"),
        (status = 500, description = "Invalid reading snapshot"),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
pub async fn reading_graph(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    request_headers: HeaderMap,
) -> Result<Response, crate::ApiError> {
    // The library version covers every table this graph reads, so a matching
    // If-None-Match answers 304 before the graph statement runs (#7634).
    let etag = match pool_version::conditional_for_user(
        &state,
        user.id(),
        &request_headers,
        "reading-graph-v1",
        "",
    )
    .await?
    {
        pool_version::Conditional::NotModified(response) => return Ok(response),
        pool_version::Conditional::Proceed(etag) => etag,
    };
    let body = load_graph(&state, user).await?;
    pool_version::ok_response(body, &etag)
}

/// Load and project the graph answer. Kept separate from the conditional HTTP
/// boundary so focused tests can exercise the typed response directly.
async fn load_graph(
    state: &AppState,
    user: AuthenticatedUser,
) -> Result<ReadingGraphResponse, crate::ApiError> {
    let user_id = user.id();
    let diagnostics = option_inputs::load_frontier_diagnostics(state, user).await?;
    if !diagnostics.inputs.unresolved.is_empty() {
        return Ok(invalid_response(&diagnostics.inputs));
    }
    let validated = option_inputs::validated_contained(diagnostics.inputs)?;
    let response = project(
        validated.inputs(),
        &validated,
        Some(&diagnostics.legacy_evidence),
    );
    if response.status != ReadingGraphStatus::Ok {
        tracing::warn!(
            user_id = user_id,
            status = response.status.as_str(),
            cycle_count = response.cycles.len(),
            affected_lists = response.affected_lists.len(),
            affected_threads = response.affected_threads.len(),
            unresolved_reference_count = response.unresolved_reference_count,
            "reading_graph reports recoverable problem"
        );
    }
    Ok(response)
}

fn remove_from_inputs(
    inputs: &mut OptionInputs,
    action: &ReadingGraphRepairAction,
) -> Result<String, &'static str> {
    match action {
        ReadingGraphRepairAction::DeleteList { list_id } => {
            let before = inputs.lists.len();
            inputs.lists.retain(|list| list.list_id != *list_id);
            if inputs.lists.len() == before {
                return Err("Reading List not found");
            }
            Ok("Reading List deleted".to_string())
        }
        ReadingGraphRepairAction::DeletePrerequisite { prerequisite_id } => {
            let before = inputs.prerequisites.len();
            inputs
                .prerequisites
                .retain(|prerequisite| prerequisite.prerequisite_id != *prerequisite_id);
            if inputs.prerequisites.len() == before {
                return Err("Prerequisite not found");
            }
            Ok("Prerequisite deleted".to_string())
        }
        ReadingGraphRepairAction::DeleteListEntry { list_id, issue_id } => {
            let Some(list) = inputs
                .lists
                .iter_mut()
                .find(|list| list.list_id == *list_id)
            else {
                return Err("Reading List not found");
            };
            let before = list.entries.len();
            list.entries.retain(|entry| entry.issue_id != *issue_id);
            if list.entries.len() == before {
                return Err("Reading List entry not found");
            }
            Ok("Reading List entry deleted".to_string())
        }
    }
}

async fn delete_owned(
    tx: &Transaction<'_>,
    user_id: i32,
    action: &ReadingGraphRepairAction,
) -> Result<u64, crate::ApiError> {
    let removed = match action {
        ReadingGraphRepairAction::DeleteList { list_id } => tx
            .execute(
                "DELETE FROM custom_cbl_lists WHERE id=$1 AND user_id=$2",
                &[list_id, &user_id],
            )
            .await
            .map_err(db::query_error)?,
        ReadingGraphRepairAction::DeletePrerequisite { prerequisite_id } => tx
            .execute(
                "DELETE FROM dependencies d
                 USING issues si, threads st, issues ti, threads tt
                 WHERE d.id=$1
                   AND d.source_issue_id=si.id AND si.thread_id=st.id AND st.user_id=$2
                   AND d.target_issue_id=ti.id AND ti.thread_id=tt.id AND tt.user_id=$2
                   AND d.origin='reader'",
                &[prerequisite_id, &user_id],
            )
            .await
            .map_err(db::query_error)?,
        ReadingGraphRepairAction::DeleteListEntry { list_id, issue_id } => tx
            .execute(
                "DELETE FROM custom_cbl_entries e
                 USING custom_cbl_lists l
                 WHERE e.list_id=$1 AND e.issue_id=$2
                   AND l.id=e.list_id AND l.user_id=$3",
                &[list_id, issue_id, &user_id],
            )
            .await
            .map_err(db::query_error)?,
    };
    Ok(removed)
}

/// Preview is the default. `confirm: true` applies exactly one action after the
/// projected graph has been recomputed in memory from the same snapshot. Both
/// modes return the remaining graph so the UI can show restored eligibility.
#[utoipa::path(
    post,
    path = "/api/v2/reading-graph/repairs",
    tag = "reading-graph",
    operation_id = "reading_graph_repair",
    description = "Preview (default) or apply exactly one owner-scoped constraint repair. Deleting a list, list entry or reader prerequisite removes only that effective constraint and preserves Issues, reads, ratings and history.",
    request_body = ReadingGraphRepairRequest,
    responses(
        (status = 200, description = "Repair preview or applied result with the remaining graph", body = ReadingGraphRepairResponse),
        (status = 400, description = "Invalid repair request"),
        (status = 401, description = "Not authenticated"),
        (status = 404, description = "Constraint not found"),
        (status = 409, description = "The requested repair would create a new reading cycle; nothing changed"),
        (status = 500, description = "Invalid reading snapshot"),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
pub async fn repair(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Json(request): Json<ReadingGraphRepairRequest>,
) -> Result<Json<ReadingGraphRepairResponse>, crate::ApiError> {
    // A confirmed repair must validate the *same* graph it will modify.
    // Lock before taking its snapshot, so a concurrent list/dependency write
    // cannot invalidate an offered action between preflight and deletion.
    // Preview remains a read-only diagnostic and never locks a writer.
    let mut connection = if request.confirm {
        Some(db::checkout(&state).await?)
    } else {
        None
    };
    let transaction = if let Some(connection) = connection.as_mut() {
        let transaction = connection
            .build_transaction()
            .isolation_level(tokio_postgres::IsolationLevel::ReadCommitted)
            .start()
            .await
            .map_err(db::query_error)?;
        transaction
            .execute(
                "SELECT pg_advisory_xact_lock($1,$2)",
                &[&699001, &user.id()],
            )
            .await
            .map_err(db::query_error)?;
        Some(transaction)
    } else {
        None
    };
    let inputs = if let Some(transaction) = transaction.as_ref() {
        option_inputs::load_inputs_in_transaction(transaction, user).await?
    } else {
        option_inputs::load_option_diagnostics(&state, user).await?
    };
    if !inputs.unresolved.is_empty() {
        if request.confirm {
            return Err(crate::ApiError::Conflict(
                "Resolve the missing reading reference before applying a repair".to_string(),
            ));
        }
        return Ok(Json(ReadingGraphRepairResponse {
            applied: false,
            status_before: "invalid".to_string(),
            status_after: "invalid".to_string(),
            removed: "Unresolved reading reference".to_string(),
            graph: invalid_response(&inputs),
        }));
    }
    let validated = option_inputs::validated_contained(inputs.clone())?;
    let allowed = project(&inputs, &validated, None).repairs;
    let status_before = ReadingGraphStatus::of(&inputs, Some(&validated)).as_str();
    let action = request.action()?;
    if !repair_target_exists(&inputs, &action) {
        if request.confirm {
            // A retry is distinguishable from a missing or foreign constraint
            // only by this owner's durable receipt, committed atomically with
            // the original repair. Never turn every absent target into success.
            let replayed = match transaction.as_ref() {
                Some(tx) => repair_receipt_exists(tx, user.id(), &action).await?,
                None => false,
            };
            if replayed {
                if let Some(tx) = transaction {
                    tx.commit().await.map_err(db::query_error)?;
                }
                tracing::info!(
                    user_id = user.id(),
                    action = request.action.as_str(),
                    status_before = status_before,
                    "reading_graph repair retry: original receipt found"
                );
                return Ok(Json(ReadingGraphRepairResponse {
                    applied: false,
                    status_before: status_before.to_string(),
                    status_after: status_before.to_string(),
                    removed: "Constraint already removed".to_string(),
                    graph: project(&inputs, &validated, None),
                }));
            }
        }
        return Err(crate::ApiError::NotFound(
            "Constraint not found".to_string(),
        ));
    }
    if !repair_is_offered(&allowed, &action) {
        return Err(crate::ApiError::Unprocessable(
            "Repair is not applicable to the current reading graph".to_string(),
        ));
    }
    let mut projected = inputs;
    let removed = remove_from_inputs(&mut projected, &action)
        .map_err(|detail| crate::ApiError::NotFound(detail.to_string()))?;

    let after = option_inputs::validated_contained(projected)?;
    write_guard::reject_new_cycles(&validated, &after)?;

    if let Some(tx) = transaction {
        let deleted = delete_owned(&tx, user.id(), &action).await?;
        if deleted == 0 {
            tx.rollback().await.map_err(db::query_error)?;
            return Err(crate::ApiError::NotFound(
                "Constraint not found".to_string(),
            ));
        }
        let stored = option_inputs::load_validated_contained_in_transaction(&tx, user).await?;
        write_guard::reject_new_cycles(&validated, &stored)?;
        record_repair_receipt(&tx, user.id(), &action).await?;
        tx.commit().await.map_err(db::query_error)?;
        tracing::info!(
            user_id = user.id(),
            action = request.action.as_str(),
            status_before = status_before,
            "reading_graph repair applied"
        );
    }

    if request.confirm {
        // Re-read after commit so the response is the persisted graph, not the
        // pre-transaction snapshot with an in-memory deletion applied.
        let fresh = option_inputs::load_option_diagnostics(&state, user).await?;
        let after = option_inputs::validated_contained(fresh)?;
        let status_after = ReadingGraphStatus::of(after.inputs(), Some(&after)).as_str();
        tracing::info!(
            user_id = user.id(),
            action = request.action.as_str(),
            status_before = status_before,
            status_after = status_after,
            "reading_graph repair confirmed"
        );
        return Ok(Json(ReadingGraphRepairResponse {
            applied: true,
            status_before: status_before.to_string(),
            status_after: status_after.to_string(),
            removed,
            graph: project(after.inputs(), &after, None),
        }));
    }
    Ok(Json(ReadingGraphRepairResponse {
        applied: false,
        status_before: status_before.to_string(),
        status_after: ReadingGraphStatus::of(after.inputs(), Some(&after))
            .as_str()
            .to_string(),
        removed,
        graph: project(after.inputs(), &after, None),
    }))
}

/// The reading-graph operations, registered from their handlers (#6759).
pub(crate) fn contract_routes() -> utoipa_axum::router::OpenApiRouter<Arc<AppState>> {
    utoipa_axum::router::OpenApiRouter::new()
        .routes(utoipa_axum::routes!(reading_graph))
        .routes(utoipa_axum::routes!(repair))
}

#[cfg(test)]
mod cap_tests;
#[cfg(test)]
mod revalidation_tests;
#[cfg(test)]
mod tests;
