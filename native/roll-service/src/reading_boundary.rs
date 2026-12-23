//! Authenticated Reading Boundaries v2 explanation endpoint.
//! Implements the same contract as Python's POST /api/v2/reading-boundaries.

use crate::{
    auth::AuthenticatedUser,
    db, option_inputs,
    reading_constraints::{ThreadEligibility, ValidatedReadingInputs},
    ApiError, AppState,
};
use axum::{
    extract::{Json as AxumJson, State},
    Json,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    sync::Arc,
};
use tokio_postgres::{IsolationLevel, Transaction};

#[derive(Deserialize, utoipa::ToSchema)]
pub struct ReadingBoundaryBatchRequest {
    pub thread_ids: Vec<i32>,
}

/// Canonical v2 batch bound from `ReadingBoundaryBatchRequest.thread_ids`.
pub const MAX_BATCH_THREAD_IDS: usize = 200;

/// Reject an empty or oversized batch exactly where Pydantic would.
pub fn validate_thread_ids(thread_ids: &[i32]) -> Result<(), ApiError> {
    if thread_ids.is_empty() || thread_ids.len() > MAX_BATCH_THREAD_IDS {
        return Err(ApiError::Unprocessable(
            "thread_ids must contain between 1 and 200 entries".to_string(),
        ));
    }
    Ok(())
}

#[derive(Serialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum BoundaryListMode {
    Strict,
    Loose,
    Unordered,
}

#[derive(Serialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum BlockerKind {
    StrictOrder,
    Hold,
    AfterPrevious,
    Prerequisite,
    ReadingCycle,
    ReleaseDate,
}

#[derive(Serialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum BlockerOrigin {
    ReadingList,
    ReaderPrerequisite,
    Publication,
}

#[derive(Serialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum EditorKind {
    ReadingList,
    Prerequisite,
    Issue,
}

#[derive(Serialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum BoundaryState {
    Blocked,
    Available,
    Complete,
    Unavailable,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct BoundaryReadingList {
    pub list_id: i32,
    pub name: String,
    pub mode: BoundaryListMode,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct BoundaryIssue {
    pub issue_id: i32,
    pub thread_id: i32,
    pub thread_title: String,
    pub issue_number: String,
    pub volume_label: Option<String>,
    pub label: String,
    pub reading_lists: Vec<BoundaryReadingList>,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct ReadingBoundaryBlocker {
    pub kind: BlockerKind,
    pub origin: BlockerOrigin,
    pub reason: String,
    pub waiting_on: Vec<BoundaryIssue>,
    pub editor: Option<BoundaryEditorTarget>,
    /// Exact on-sale day (`YYYY-MM-DD`) when `kind` is `release_date`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub release_date: Option<String>,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct BoundaryEditorTarget {
    pub kind: EditorKind,
    pub label: String,
    pub list_id: Option<i32>,
    pub thread_id: Option<i32>,
    pub issue_id: Option<i32>,
    pub prerequisite_id: Option<i32>,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct ReadingBoundaryNext {
    pub issue: BoundaryIssue,
    pub editor: Option<BoundaryEditorTarget>,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct ReadingBoundaryExplanationV2 {
    pub thread_id: i32,
    pub state: BoundaryState,
    pub summary: String,
    pub next: Option<ReadingBoundaryNext>,
    pub blockers: Vec<ReadingBoundaryBlocker>,
}

/// Capability of the canonical evaluator behind this batch.
///
/// The Reading List evaluator is the only blocking authority, so the server
/// always reports `enabled`. `unavailable` is never emitted; it stays in the
/// contract only so clients that still cache the capability keep working.
#[derive(Serialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum BoundaryEvaluator {
    /// The evaluator evaluated every requested thread in this batch.
    Enabled,
    /// Never emitted by the server; retained for wire compatibility.
    Unavailable,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct ReadingBoundaryBatchResponseV2 {
    pub threads: HashMap<i32, ReadingBoundaryExplanationV2>,
    pub evaluator: BoundaryEvaluator,
}

/// Names for the issues and Reading Lists one answer mentions.
#[derive(Debug, Default)]
struct BoundaryLabels {
    issues: HashMap<i32, BoundaryIssueLabels>,
    lists: HashMap<i32, String>,
}

#[derive(Debug)]
struct BoundaryIssueLabels {
    thread_id: i32,
    thread_title: String,
    issue_number: String,
    volume_label: Option<String>,
    reading_lists: Vec<(i32, String)>,
}

/// How the kind of a series' own order edge ends; the series name precedes it.
const SERIES_ORDER: &str = " series order";

const KIND_TEXT: &[(&str, &str)] = &[
    ("strict_order", "Strict order"),
    ("hold", "Hold"),
    ("after_previous", "Wait for previous"),
];

fn list_mode_from_str(mode: &str) -> BoundaryListMode {
    match mode {
        "loose" => BoundaryListMode::Loose,
        "unordered" => BoundaryListMode::Unordered,
        _ => BoundaryListMode::Strict,
    }
}

fn blocker_kind_from_str(kind: &str) -> BlockerKind {
    match kind {
        "strict_order" => BlockerKind::StrictOrder,
        "hold" => BlockerKind::Hold,
        "after_previous" => BlockerKind::AfterPrevious,
        "reading_cycle" => BlockerKind::ReadingCycle,
        "release_date" => BlockerKind::ReleaseDate,
        _ => BlockerKind::Prerequisite,
    }
}

fn blocker_origin_from_str(origin: &str) -> BlockerOrigin {
    match origin {
        "reader_prerequisite" => BlockerOrigin::ReaderPrerequisite,
        "publication" => BlockerOrigin::Publication,
        _ => BlockerOrigin::ReadingList,
    }
}

fn prerequisite_origin_label(origin: Option<&str>) -> String {
    match origin {
        Some("reader") => "Reader prerequisite".to_string(),
        Some("converted") => "Converted prerequisite".to_string(),
        _ => "Historical prerequisite".to_string(),
    }
}

fn issue_label(labels: &BoundaryLabels, issue_id: i32) -> BoundaryIssue {
    labels
        .issues
        .get(&issue_id)
        .map(|row| BoundaryIssue {
            issue_id,
            thread_id: row.thread_id,
            thread_title: row.thread_title.clone(),
            issue_number: row.issue_number.clone(),
            volume_label: row.volume_label.clone(),
            label: format!("{} #{}", row.thread_title, row.issue_number)
                .trim()
                .to_string(),
            reading_lists: row
                .reading_lists
                .iter()
                .map(|(list_id, mode)| BoundaryReadingList {
                    list_id: *list_id,
                    name: list_name(labels, Some(*list_id)),
                    mode: list_mode_from_str(mode),
                })
                .collect(),
        })
        .unwrap_or_else(|| BoundaryIssue {
            issue_id,
            thread_id: 0,
            thread_title: "Unknown series".to_string(),
            issue_number: "".to_string(),
            volume_label: None,
            label: format!("Issue {issue_id}"),
            reading_lists: vec![],
        })
}

fn issue_names(labels: &BoundaryLabels, issue_ids: &[i32]) -> String {
    issue_ids
        .iter()
        .map(|&id| issue_label(labels, id).label)
        .collect::<Vec<_>>()
        .join(", ")
}

fn list_name(labels: &BoundaryLabels, list_id: Option<i32>) -> String {
    list_id
        .and_then(|id| labels.lists.get(&id).cloned())
        .unwrap_or_else(|| "Reading List".to_string())
}

fn blocker_editor(
    labels: &BoundaryLabels,
    blocker: &crate::reading_constraints::Blocker,
) -> Option<BoundaryEditorTarget> {
    if let Some(list_id) = blocker.list_id {
        return Some(BoundaryEditorTarget {
            kind: EditorKind::ReadingList,
            label: list_name(labels, Some(list_id)),
            list_id: Some(list_id),
            thread_id: None,
            issue_id: None,
            prerequisite_id: None,
        });
    }
    blocker.prerequisite_id?;
    let source_id = blocker.waiting_on_issue_ids.first().copied();
    Some(BoundaryEditorTarget {
        kind: EditorKind::Prerequisite,
        label: prerequisite_origin_label(blocker.origin.as_deref()),
        list_id: None,
        thread_id: source_id.and_then(|id| labels.issues.get(&id).map(|issue| issue.thread_id)),
        issue_id: source_id,
        prerequisite_id: blocker.prerequisite_id,
    })
}

fn blocker_reason(
    labels: &BoundaryLabels,
    gate: &crate::reading_blocker_projection::DescribedBlockerGate,
) -> String {
    let label = gate_label(labels, &gate.blocker);
    if gate.blocker.kind == "release_date" {
        return match gate.blocker.release_date.as_deref() {
            Some(date) => format!("Not released until {date}."),
            None => "Not released yet.".to_string(),
        };
    }
    if gate.described_issue_ids.is_empty() {
        if gate.blocker.kind == "reading_cycle" {
            return "Blocked by a dependency cycle.".to_string();
        }
        return format!("Also gated by {label}.");
    }
    let waiting = issue_names(labels, &gate.described_issue_ids);
    if gate.blocker.kind == "reading_cycle" {
        return format!("Blocked by a dependency cycle involving {waiting}.");
    }
    format!("{label}: read {waiting} first")
}

fn gate_label(
    labels: &BoundaryLabels,
    blocker: &crate::reading_constraints::Blocker,
) -> String {
    if blocker.kind == "prerequisite" {
        return prerequisite_origin_label(blocker.origin.as_deref());
    }
    if blocker.kind == "reading_cycle" {
        return "Dependency cycle".to_string();
    }
    if blocker.kind == "release_date" {
        return "Release date".to_string();
    }
    let list_name = list_name(labels, blocker.list_id);
    // The compact snapshot has no titles, so name the series here.
    let series = blocker
        .waiting_on_issue_ids
        .first()
        .and_then(|id| labels.issues.get(id))
        .filter(|_| blocker.kind.ends_with(SERIES_ORDER));
    if let Some(issue) = series {
        return format!("Thread {}{SERIES_ORDER} in {list_name}", issue.thread_title);
    }
    format!(
        "{} in {list_name}",
        KIND_TEXT
            .iter()
            .find(|(k, _)| *k == blocker.kind)
            .map(|(_, v)| *v)
            .unwrap_or(&blocker.kind)
    )
}

fn project_blocker(
    labels: &BoundaryLabels,
    gate: &crate::reading_blocker_projection::DescribedBlockerGate,
) -> ReadingBoundaryBlocker {
    let blocker = &gate.blocker;
    let origin = if blocker.kind == "release_date" {
        "publication"
    } else if blocker.list_id.is_some() {
        "reading_list"
    } else {
        "reader_prerequisite"
    };
    ReadingBoundaryBlocker {
        kind: blocker_kind_from_str(&blocker.kind),
        origin: blocker_origin_from_str(origin),
        reason: blocker_reason(labels, gate),
        waiting_on: gate
            .described_issue_ids
            .iter()
            .map(|&id| issue_label(labels, id))
            .collect(),
        editor: blocker_editor(labels, blocker),
        release_date: blocker.release_date.clone(),
    }
}

fn summary(
    title: &str,
    state: Option<&ThreadEligibility>,
    next_issue: Option<&BoundaryIssue>,
    blockers: &[ReadingBoundaryBlocker],
    requirements: usize,
) -> String {
    if state.is_none() {
        return format!("{title} is not currently active.");
    }
    let Some(next_issue) = next_issue else {
        return format!("{title} has no unread issues.");
    };
    if requirements > 0 {
        return format!(
            "{} is waiting on {} live requirement{}.",
            next_issue.label,
            requirements,
            if requirements != 1 { "s" } else { "" }
        );
    }
    if !blockers.is_empty() {
        return format!("{} is blocked by an active reading rule.", next_issue.label);
    }
    format!("{} is available next.", next_issue.label)
}

/// The issues and lists an answer about `thread_ids` names.
fn named(
    states: &HashMap<i32, ThreadEligibility>,
    thread_ids: &[i32],
) -> (BTreeSet<i32>, BTreeSet<i32>) {
    let (mut issues, mut lists) = (BTreeSet::new(), BTreeSet::new());
    for state in thread_ids.iter().filter_map(|id| states.get(id)) {
        issues.extend(state.next_issue_id);
        for blocker in &state.blockers {
            issues.extend(&blocker.waiting_on_issue_ids);
            lists.extend(blocker.list_id);
        }
    }
    (issues, lists)
}

/// Read names for only the issues and Reading Lists the answer mentions.
async fn load_boundary_labels(
    db: &Transaction<'_>,
    user: AuthenticatedUser,
    inputs: &option_inputs::OptionInputs,
    states: &HashMap<i32, ThreadEligibility>,
    thread_ids: &[i32],
) -> Result<BoundaryLabels, ApiError> {
    let user_id = user.id();
    let (issue_ids, mut list_ids) = named(states, thread_ids);
    let rows = db
        .query(
            "SELECT i.id, i.thread_id, t.title, i.issue_number
             FROM issues i JOIN threads t ON t.id = i.thread_id
             WHERE i.id = ANY($1) AND t.user_id = $2",
            &[&issue_ids.iter().copied().collect::<Vec<_>>(), &user_id],
        )
        .await
        .map_err(db::query_error)?;
    let series: HashSet<i32> = rows.iter().map(|row| row.get(1)).collect();
    let volumes = volume_labels_by_thread(db, user_id, &series).await?;
    let mut issues: HashMap<i32, BoundaryIssueLabels> = rows
        .into_iter()
        .map(|row| {
            let thread_id: i32 = row.get(1);
            let labels = BoundaryIssueLabels {
                thread_id,
                thread_title: row.get(2),
                issue_number: row.get(3),
                volume_label: volumes.get(&thread_id).cloned(),
                reading_lists: vec![],
            };
            (row.get(0), labels)
        })
        .collect();

    // Memberships come from the inputs eligibility used. Retain authored entries
    // in storage; skip and collection exclusion are reader state.
    for list in &inputs.lists {
        for entry in &list.entries {
            if entry.skipped || inputs.excluded_issue_ids.contains(&entry.issue_id) {
                continue;
            }
            if let Some(issue) = issues.get_mut(&entry.issue_id) {
                issue.reading_lists.push((list.list_id, list.mode.clone()));
                list_ids.insert(list.list_id);
            }
        }
    }
    // The shared display name may change. Execution mode always comes from
    // the reader's participation, even when an adoption links a template.
    let lists = db
        .query(
            "SELECT l.id, COALESCE(d.name, l.name)
             FROM custom_cbl_lists l
             LEFT JOIN global_cbl_definition_adoptions a
                    ON a.custom_cbl_list_id = l.id AND a.user_id = l.user_id
             LEFT JOIN global_cbl_definitions d ON d.id = a.definition_id
             WHERE l.id = ANY($1) AND l.user_id = $2",
            &[&list_ids.into_iter().collect::<Vec<_>>(), &user_id],
        )
        .await
        .map_err(db::query_error)?
        .into_iter()
        .map(|row| (row.get(0), row.get(1)))
        .collect();
    Ok(BoundaryLabels { issues, lists })
}

async fn volume_labels_by_thread(
    db: &Transaction<'_>,
    user_id: i32,
    thread_ids: &HashSet<i32>,
) -> Result<HashMap<i32, String>, ApiError> {
    if thread_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let rows = db
        .query(
            r#"
            SELECT t.id, e.metadata_json::jsonb->>'name' as name
            FROM threads t
            JOIN thread_external_series_mappings m ON m.thread_id = t.id
            JOIN external_identities e ON e.id = m.external_identity_id
            WHERE t.id = ANY($1)
              AND t.user_id = $2
              AND m.status = 'confirmed'
              AND e.provider = 'comicvine'
              AND e.entity_type = 'series'
            "#,
            &[&thread_ids.iter().copied().collect::<Vec<_>>(), &user_id],
        )
        .await
        .map_err(db::query_error)?;

    let mut grouped: HashMap<i32, Vec<String>> = HashMap::new();
    for row in rows {
        let thread_id: i32 = row.get(0);
        let name: Option<String> = row.get(1);
        if let Some(name) = name {
            if !name.trim().is_empty() {
                grouped
                    .entry(thread_id)
                    .or_default()
                    .push(name.trim().to_string());
            }
        }
    }

    let mut labels = HashMap::new();
    for (thread_id, names) in grouped {
        if names.len() == 1 {
            if let Some(name) = names.into_iter().next() {
                labels.insert(thread_id, name);
            }
        }
    }
    Ok(labels)
}

fn project_boundary_explanation(
    labels: &BoundaryLabels,
    thread_id: i32,
    title: &str,
    state: Option<&ThreadEligibility>,
) -> ReadingBoundaryExplanationV2 {
    let next_issue = state
        .and_then(|s| s.next_issue_id)
        .map(|id| issue_label(labels, id));

    let gates = crate::reading_blocker_projection::describe_blocker_gates(
        state.map(|s| s.blockers.clone()).unwrap_or_default(),
    );
    let blockers: Vec<ReadingBoundaryBlocker> = gates
        .iter()
        .map(|gate| project_blocker(labels, gate))
        .collect();
    let requirements = crate::reading_blocker_projection::requirement_count(&gates);

    let boundary_state = match state {
        None => BoundaryState::Unavailable,
        Some(_) if next_issue.is_none() => BoundaryState::Complete,
        Some(evaluated) if evaluated.eligible => BoundaryState::Available,
        Some(_) => BoundaryState::Blocked,
    };

    ReadingBoundaryExplanationV2 {
        thread_id,
        state: boundary_state,
        summary: summary(
            title,
            state,
            next_issue.as_ref(),
            &blockers,
            requirements,
        ),
        next: next_issue.map(|issue| {
            let issue_issue_id = issue.issue_id;
            let issue_thread_id = issue.thread_id;
            let issue_label = issue.label.clone();
            ReadingBoundaryNext {
                issue,
                editor: Some(BoundaryEditorTarget {
                    kind: EditorKind::Issue,
                    label: issue_label,
                    list_id: None,
                    thread_id: Some(issue_thread_id),
                    issue_id: Some(issue_issue_id),
                    prerequisite_id: None,
                }),
            }
        }),
        blockers,
    }
}

/// Explain each owned series from one reading snapshot.
pub(crate) async fn explain(
    db: &Transaction<'_>,
    user: AuthenticatedUser,
    validated: &ValidatedReadingInputs,
    titles: &HashMap<i32, String>,
) -> Result<HashMap<i32, ReadingBoundaryExplanationV2>, ApiError> {
    let thread_ids: Vec<i32> = titles.keys().copied().collect();
    let states = crate::reading_eligibility::evaluate(validated)?;
    let labels = load_boundary_labels(db, user, validated.inputs(), &states, &thread_ids).await?;
    Ok(titles
        .iter()
        .map(|(&thread_id, title)| {
            // The compact snapshot leaves out a series with nothing to read.
            let finished = ThreadEligibility {
                thread_id,
                next_issue_id: None,
                eligible: false,
                blockers: vec![],
            };
            let state = states.get(&thread_id).unwrap_or(&finished);
            let explanation = project_boundary_explanation(&labels, thread_id, title, Some(state));
            (thread_id, explanation)
        })
        .collect())
}

async fn get_reading_boundary_explanations(
    state: &AppState,
    user: AuthenticatedUser,
    thread_ids: Vec<i32>,
) -> Result<ReadingBoundaryBatchResponseV2, ApiError> {
    validate_thread_ids(&thread_ids)?;
    // One RepeatableRead read-only snapshot for labels + Reading List inputs so a
    // concurrent reading-list mutation cannot produce an internally
    // inconsistent explanation (#4347).
    let mut pending = crate::dice_api::Pending::new(db::checkout(state).await?);
    let result = tokio::time::timeout(crate::db::db_budget(state), async {
        let tx = pending
            .connection()
            .build_transaction()
            .isolation_level(IsolationLevel::RepeatableRead)
            .read_only(true)
            .start()
            .await
            .map_err(db::query_error)?;
        let titles: HashMap<i32, String> = tx
            .query(
                "SELECT id, title FROM threads WHERE id = ANY($1) AND user_id = $2",
                &[&thread_ids, &user.id()],
            )
            .await
            .map_err(db::query_error)?
            .into_iter()
            .map(|row| (row.get(0), row.get(1)))
            .collect();
        if let Some(thread_id) = thread_ids.iter().find(|id| !titles.contains_key(id)) {
            tx.rollback().await.map_err(db::query_error)?;
            return Err(ApiError::NotFound(format!("Thread {thread_id} not found")));
        }
        let validated = option_inputs::compact::load_contained_in_transaction(&tx, user).await?;
        let threads = explain(&tx, user, &validated, &titles).await?;
        tx.rollback().await.map_err(db::query_error)?;
        Ok::<_, ApiError>(threads)
    })
    .await;
    let threads = match result {
        Err(error) => {
            tracing::debug!(
                error_kind = crate::error_kind(&error),
                "preserved underlying error before mapping"
            );
            return Err(ApiError::DatabaseUnavailable);
        }
        Ok(Err(error)) => return Err(error),
        Ok(Ok(threads)) => {
            pending.release();
            threads
        }
    };
    Ok(ReadingBoundaryBatchResponseV2 {
        threads,
        evaluator: BoundaryEvaluator::Enabled,
    })
}

#[utoipa::path(
    post,
    path = "/api/v2/reading-boundaries",
    tag = "reading-boundaries",
    operation_id = "reading_boundary_batch",
    request_body = ReadingBoundaryBatchRequest,
    responses(
        (status = 200, description = "Explanation projection for the requested owned threads", body = ReadingBoundaryBatchResponseV2),
        (status = 400, description = "Body is not valid JSON (plain text)"),
        (status = 415, description = "Body is not application/json (plain text)"),
        (status = 401, description = "Not authenticated", body = crate::ErrorBody<'static>),
        (status = 404, description = "A requested thread is not owned by the reader", body = crate::ErrorBody<'static>),
        (status = 422, description = "Batch must contain between 1 and 200 thread ids, or the JSON body does not match the request schema (plain text)", body = crate::ErrorBody<'static>),
        (status = 503, description = "Database temporarily unavailable", body = crate::ErrorBody<'static>)
    ),
    security(("HTTPBearer" = []))
)]
pub async fn reading_boundary_batch_v2(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    AxumJson(payload): AxumJson<ReadingBoundaryBatchRequest>,
) -> Result<Json<ReadingBoundaryBatchResponseV2>, ApiError> {
    get_reading_boundary_explanations(&state, user, payload.thread_ids)
        .await
        .map(Json)
}

/// The documented operations in this module, registered from their handlers
/// for both the application router and the canonical OpenAPI document (#6758).
pub(crate) fn contract_routes() -> utoipa_axum::router::OpenApiRouter<Arc<AppState>> {
    utoipa_axum::router::OpenApiRouter::new()
        .routes(utoipa_axum::routes!(reading_boundary_batch_v2))
}

#[cfg(test)]
mod tests;
