//! Canonical owner-scoped Reading List resources.
//!
//! These replace the read/list/create/delete half of the Python custom-CBL
//! surface. Authoring still runs through the one shared Reading List graph
//! validator, inside the write transaction, before commit. The reader projects
//! availability from the same canonical Rust eligibility snapshot Roll and
//! Queue use, so a persisted cycle cannot make this page fail globally.

use crate::{
    auth::AuthenticatedUser, db, option_inputs, reading_blocker_projection,
    reading_constraints::ValidatedReadingInputs, reading_eligibility, ApiError, AppState,
};
use axum::{
    extract::{Path, State},
    http::StatusCode,
    Json,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use tokio_postgres::Transaction;

pub(crate) const QUEUE_LOCK_NAMESPACE: i32 = 699001;

#[derive(Debug, Clone, Deserialize, Serialize, utoipa::ToSchema)]
pub struct ReadingListEntryIntent {
    pub gate: String,
    #[serde(default)]
    pub skipped: bool,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct ReadingListEntry {
    pub id: i32,
    pub position: i32,
    pub issue_id: i32,
    pub thread_id: i32,
    pub series_name: String,
    pub issue_number: String,
    pub status: String,
    pub is_checkpoint: bool,
    pub gate: String,
    pub skipped: bool,
    pub checkpoint_target_issue_ids: Vec<i32>,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct ReadingListSummary {
    pub id: i32,
    pub name: String,
    pub description: Option<String>,
    pub mode: String,
    pub issue_count: i32,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct ReadingList {
    pub id: i32,
    pub user_id: i32,
    pub name: String,
    pub description: Option<String>,
    pub mode: String,
    pub issue_count: i32,
    pub created_at: String,
    pub updated_at: String,
    pub entries: Vec<ReadingListEntry>,
    #[serde(default)]
    pub warnings: Vec<String>,
    /// Monotonic version of this owner-scoped list. A later CBL adoption must
    /// echo it as `list_version` or be rejected as stale (#4022).
    #[serde(default)]
    pub list_version: i32,
    #[serde(default)]
    pub source_revision_sha: Option<String>,
    #[serde(default)]
    pub source_content_hash: Option<String>,
    /// Committed checkbox decisions restored when the CBL editor reopens.
    #[serde(default)]
    pub selections: Option<serde_json::Value>,
    /// Overlap decisions approved with the last commit.
    #[serde(default)]
    pub overlap_decisions: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct ReadingListDependency {
    pub thread_id: i32,
    pub thread_title: String,
    pub issue_number: String,
    pub label: String,
    pub issue_id: Option<i32>,
    /// Reading List that owns an order/hold blocker, when one exists.
    pub list_id: Option<i32>,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct ReadingListBlockerExplanation {
    pub is_blocked: bool,
    pub blocking_reasons: Vec<String>,
    pub blocking_dependencies: Vec<ReadingListDependency>,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct ReadingListReaderEntry {
    pub id: i32,
    pub position: i32,
    pub issue_id: i32,
    pub thread_id: i32,
    pub series_name: String,
    pub issue_number: String,
    pub status: String,
    pub is_checkpoint: bool,
    pub gate: String,
    pub skipped: bool,
    pub checkpoint_target_issue_ids: Vec<i32>,
    pub availability: String,
    pub explanation: Option<ReadingListBlockerExplanation>,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct ReadingListReader {
    pub list_id: i32,
    pub name: String,
    pub mode: String,
    pub entries: Vec<ReadingListReaderEntry>,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ReadingListWrite {
    pub name: String,
    pub description: Option<String>,
    pub mode: Option<String>,
    pub issue_ids: Vec<i32>,
    #[serde(default)]
    pub entry_intents: Option<BTreeMap<i32, ReadingListEntryIntent>>,
    #[serde(default)]
    pub checkpoint_issue_ids: Option<Vec<i32>>,
    #[serde(default)]
    pub checkpoint_targets: Option<BTreeMap<i32, Vec<i32>>>,
    /// Creation has no predecessor changes to confirm; only update accepts
    /// them. A present value is rejected exactly like the Python create path.
    #[serde(default)]
    pub confirmed_predecessor_changes: Option<serde_json::Value>,
    /// Optimistic concurrency token. When present on update, the write is
    /// rejected if the list changed since the client last read it.
    #[serde(default)]
    pub expected_updated_at: Option<String>,
}

/// Documentation-only operation for the Reading List collection.
#[utoipa::path(
    get,
    path = "/api/v2/reading-lists",
    tag = "reading-lists",
    description = "Owner-scoped compact Reading List rows ordered by name.",
    responses(
        (status = 200, description = "Owned Reading Lists", body = Vec<ReadingListSummary>),
        (status = 401, description = "Not authenticated"),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
pub fn list_reading_lists_documentation() {}

/// Documentation-only operation for one Reading List.
#[utoipa::path(
    get,
    path = "/api/v2/reading-lists/{list_id}",
    tag = "reading-lists",
    params(("list_id" = i32, Path, description = "Owned Reading List identifier")),
    responses(
        (status = 200, description = "Reading List with ordered entries", body = ReadingList),
        (status = 401, description = "Not authenticated"),
        (status = 404, description = "Reading List not found"),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
pub fn get_reading_list_documentation() {}

/// Documentation-only operation for Reading List creation.
#[utoipa::path(
    post,
    path = "/api/v2/reading-lists",
    tag = "reading-lists",
    request_body = ReadingListWrite,
    responses(
        (status = 201, description = "Created Reading List", body = ReadingList),
        (status = 400, description = "Invalid list metadata or membership"),
        (status = 401, description = "Not authenticated"),
        (status = 409, description = "Projected reading graph would cycle; nothing was changed"),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
pub fn create_reading_list_documentation() {}

/// Documentation-only operation for Reading List deletion.
#[utoipa::path(
    delete,
    path = "/api/v2/reading-lists/{list_id}",
    tag = "reading-lists",
    params(("list_id" = i32, Path, description = "Owned Reading List identifier")),
    responses(
        (status = 204, description = "Reading List deleted; entries cascade"),
        (status = 401, description = "Not authenticated"),
        (status = 404, description = "Reading List not found"),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
pub fn delete_reading_list_documentation() {}

/// Documentation-only operation for the live Reading List reader.
#[utoipa::path(
    get,
    path = "/api/v2/reading-lists/{list_id}/reader",
    tag = "reading-lists",
    params(("list_id" = i32, Path, description = "Owned Reading List identifier")),
    responses(
        (status = 200, description = "Reader with canonical availability", body = ReadingListReader),
        (status = 401, description = "Not authenticated"),
        (status = 404, description = "Reading List not found"),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
pub fn read_reading_list_documentation() {}

async fn lock_reader(tx: &Transaction<'_>, user_id: i32) -> Result<(), ApiError> {
    tx.execute(
        "SELECT pg_advisory_xact_lock($1,$2)",
        &[&QUEUE_LOCK_NAMESPACE, &user_id],
    )
    .await
    .map_err(db::query_error)?;
    Ok(())
}

pub(crate) fn validate_name(name: &str) -> Result<String, ApiError> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 200 {
        return Err(ApiError::BadRequest(
            "Reading List name must be between 1 and 200 characters".to_string(),
        ));
    }
    Ok(name.to_string())
}

pub(crate) fn validate_mode(mode: Option<&str>) -> Result<String, ApiError> {
    match mode.unwrap_or("loose") {
        "strict" => Ok("strict".to_string()),
        "loose" => Ok("loose".to_string()),
        _ => Err(ApiError::BadRequest(
            "mode must be strict or loose".to_string(),
        )),
    }
}

async fn owned_issue_ids(
    tx: &Transaction<'_>,
    user_id: i32,
    issue_ids: &[i32],
) -> Result<BTreeSet<i32>, ApiError> {
    let rows = tx
        .query(
            "SELECT i.id FROM issues i JOIN threads t ON t.id=i.thread_id
             WHERE t.user_id=$1 AND i.id=ANY($2::int[])",
            &[&user_id, &issue_ids.to_vec()],
        )
        .await
        .map_err(db::query_error)?;
    Ok(rows.iter().map(|row| row.get(0)).collect())
}

pub(crate) async fn load_entries(
    tx: &Transaction<'_>,
    list_id: i32,
) -> Result<Vec<ReadingListEntry>, ApiError> {
    let rows = tx
        .query(
            "SELECT e.id, e.position, e.issue_id, i.thread_id, t.title, i.issue_number,
                    i.status, e.is_checkpoint, e.gate, e.skipped,
                    e.checkpoint_target_issue_ids::text
             FROM custom_cbl_entries e
             JOIN issues i ON i.id=e.issue_id
             JOIN threads t ON t.id=i.thread_id
             WHERE e.list_id=$1
             ORDER BY e.position, e.id",
            &[&list_id],
        )
        .await
        .map_err(db::query_error)?;
    Ok(rows
        .iter()
        .map(|row| ReadingListEntry {
            id: row.get(0),
            position: row.get(1),
            issue_id: row.get(2),
            thread_id: row.get(3),
            series_name: row.get(4),
            issue_number: row.get(5),
            status: row.get(6),
            is_checkpoint: row.get(7),
            gate: row.get(8),
            skipped: row.get(9),
            checkpoint_target_issue_ids: serde_json::from_str::<Vec<i32>>(
                &row.get::<_, String>(10),
            )
            .unwrap_or_default(),
        })
        .collect())
}

pub(crate) type ReadingListRow = (
    i32,
    String,
    Option<String>,
    String,
    String,
    String,
    i32,
    i32,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
);

pub(crate) async fn load_list(
    conn: &deadpool_postgres::Object,
    list_id: i32,
    user_id: i32,
) -> Result<Option<ReadingListRow>, ApiError> {
    let row = conn
        .query_opt(
            "SELECT l.id, l.name, l.description, l.mode, l.created_at::text, l.updated_at::text,
                    count(e.id)::int,
                    COALESCE(sl.list_version, 0), sl.source_revision_sha, sl.source_content_hash,
                    sl.selections_json::text, sl.overlap_decisions_json::text
             FROM custom_cbl_lists l
             LEFT JOIN custom_cbl_entries e ON e.list_id=l.id
             LEFT JOIN custom_cbl_source_links sl
                    ON sl.custom_cbl_list_id=l.id AND sl.user_id=l.user_id
             WHERE l.id=$1 AND l.user_id=$2
             GROUP BY l.id, sl.list_version, sl.source_revision_sha, sl.source_content_hash,
                      sl.selections_json, sl.overlap_decisions_json",
            &[&list_id, &user_id],
        )
        .await
        .map_err(db::query_error)?;
    Ok(row.map(|row| {
        (
            row.get(0),
            row.get(1),
            row.get(2),
            row.get(3),
            row.get(4),
            row.get(5),
            row.get(6),
            row.get(7),
            row.get(8),
            row.get(9),
            row.get(10),
            row.get(11),
        )
    }))
}

fn parse_json_or_none(value: Option<String>) -> Option<serde_json::Value> {
    value.and_then(|text| serde_json::from_str(&text).ok())
}

pub(crate) fn list_from_row(
    row: ReadingListRow,
    user_id: i32,
    entries: Vec<ReadingListEntry>,
    warnings: Vec<String>,
) -> ReadingList {
    ReadingList {
        id: row.0,
        user_id,
        name: row.1,
        description: row.2,
        mode: row.3,
        created_at: row.4,
        updated_at: row.5,
        issue_count: row.6,
        list_version: row.7,
        source_revision_sha: row.8,
        source_content_hash: row.9,
        selections: parse_json_or_none(row.10),
        overlap_decisions: parse_json_or_none(row.11),
        entries,
        warnings,
    }
}

/// `GET /api/v2/reading-lists`
pub async fn list_reading_lists(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
) -> Result<Json<Vec<ReadingListSummary>>, ApiError> {
    let conn = db::checkout(&state).await?;
    let rows = conn
        .query(
            "SELECT l.id, l.name, l.description, l.mode, l.updated_at::text,
                    (SELECT count(*)::int FROM custom_cbl_entries e WHERE e.list_id=l.id)
             FROM custom_cbl_lists l
             WHERE l.user_id=$1
             ORDER BY lower(l.name), l.id",
            &[&user.id()],
        )
        .await
        .map_err(db::query_error)?;
    Ok(Json(
        rows.iter()
            .map(|row| ReadingListSummary {
                id: row.get(0),
                name: row.get(1),
                description: row.get(2),
                mode: row.get(3),
                updated_at: row.get(4),
                issue_count: row.get(5),
            })
            .collect(),
    ))
}

/// `GET /api/v2/reading-lists/{list_id}`
pub async fn get_reading_list(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Path(list_id): Path<i32>,
) -> Result<Json<ReadingList>, ApiError> {
    let conn = db::checkout(&state).await?;
    let Some(row) = load_list(&conn, list_id, user.id()).await? else {
        return Err(ApiError::NotFound("Reading List not found".to_string()));
    };
    let entries = load_entries_conn(&conn, list_id).await?;
    Ok(Json(list_from_row(row, user.id(), entries, Vec::new())))
}

/// `POST /api/v2/reading-lists`
pub async fn create_reading_list(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Json(request): Json<ReadingListWrite>,
) -> Result<(StatusCode, Json<ReadingList>), ApiError> {
    if request.confirmed_predecessor_changes.is_some() {
        return Err(ApiError::Unprocessable(
            "reading_list_confirmation_put_only".to_string(),
        ));
    }
    let name = validate_name(&request.name)?;
    let mode = validate_mode(request.mode.as_deref())?;

    let unique: BTreeSet<i32> = request.issue_ids.iter().copied().collect();
    if unique.len() != request.issue_ids.len() {
        return Err(ApiError::BadRequest("issue_ids must be unique".to_string()));
    }

    let mut conn = db::checkout(&state).await?;
    let tx = conn
        .build_transaction()
        .isolation_level(tokio_postgres::IsolationLevel::ReadCommitted)
        .start()
        .await
        .map_err(db::query_error)?;
    let owned = owned_issue_ids(&tx, user.id(), &request.issue_ids).await?;
    tx.commit().await.map_err(db::query_error)?;
    drop(conn);
    if owned.len() != request.issue_ids.len() {
        return Err(ApiError::NotFound("Issue not found".to_string()));
    }

    let checkpoints: BTreeSet<i32> = request
        .checkpoint_issue_ids
        .clone()
        .unwrap_or_default()
        .into_iter()
        .collect();
    let mut entries: Vec<crate::global_cbl::domain::AuthoredEntryWrite> = Vec::new();
    for issue_id in &request.issue_ids {
        let intent = request
            .entry_intents
            .as_ref()
            .and_then(|intents| intents.get(issue_id));
        let gate = intent.map(|value| value.gate.as_str()).unwrap_or("none");
        if !matches!(gate, "none" | "hold" | "after_previous") {
            return Err(ApiError::BadRequest("Invalid gate".to_string()));
        }
        let targets = request
            .checkpoint_targets
            .as_ref()
            .and_then(|targets| targets.get(issue_id))
            .cloned()
            .unwrap_or_default();
        entries.push(crate::global_cbl::domain::AuthoredEntryWrite {
            external_issue_identity_id: None,
            issue_id: Some(*issue_id),
            is_checkpoint: checkpoints.contains(issue_id),
            checkpoint_target_issue_ids: targets,
            gate: gate.to_string(),
        });
    }

    // Extract skipped intents to pass to create_and_adopt for atomic transaction.
    let skipped_intents: Option<std::collections::BTreeMap<i32, bool>> = request
        .entry_intents
        .as_ref()
        .map(|intents| {
            intents
                .iter()
                .filter_map(|(issue_id, intent)| {
                    if intent.skipped {
                        Some((*issue_id, true))
                    } else {
                        None
                    }
                })
                .collect()
        });

    let created = crate::global_cbl::definition_writes::create_and_adopt(
        &state,
        user,
        name.clone(),
        request.description.clone(),
        mode.clone(),
        entries,
        None,
        skipped_intents.as_ref(),
    )
    .await?;

    let inputs = created.inputs;
    let entries_list = created.participation.entries.clone();
    let warnings = strict_coverage_warnings(&inputs, &entries_list, &mode);
    let mut list = created.participation;
    list.warnings = warnings;
    Ok((StatusCode::CREATED, Json(list)))
}

pub(crate) async fn graph_preflight(
    tx: &Transaction<'_>,
    user: AuthenticatedUser,
) -> Result<option_inputs::OptionInputs, ApiError> {
    let inputs = option_inputs::load_inputs_in_transaction(tx, user).await?;
    let names = inputs
        .lists
        .iter()
        .map(|list| (list.list_id, list.name.clone()))
        .collect();
    ValidatedReadingInputs::new(inputs.clone(), &names)
        .map_err(|error| crate::reading_graph::cycle_conflict(error, &inputs))?;
    Ok(inputs)
}

fn strict_coverage_warnings(
    inputs: &option_inputs::OptionInputs,
    entries: &[ReadingListEntry],
    mode: &str,
) -> Vec<String> {
    if mode != "strict" {
        return Vec::new();
    }

    let placed: BTreeSet<i32> = entries.iter().map(|entry| entry.issue_id).collect();
    let covered: BTreeSet<i32> = entries
        .iter()
        .filter(|entry| !entry.skipped)
        .map(|entry| entry.issue_id)
        .collect();
    let represented: BTreeSet<i32> = inputs
        .core
        .issues
        .iter()
        .filter(|issue| placed.contains(&issue.id))
        .map(|issue| issue.thread_id)
        .collect();
    let titles: BTreeMap<i32, &str> = inputs
        .core
        .threads
        .iter()
        .map(|thread| (thread.id, thread.title.as_str()))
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

    let mut omitted_counts: BTreeMap<i32, usize> = BTreeMap::new();
    let mut samples: BTreeMap<i32, Vec<String>> = BTreeMap::new();
    for issue in &inputs.core.issues {
        if represented.contains(&issue.thread_id)
            && !covered.contains(&issue.id)
            && issue.status != "read"
            && !inputs.excluded_issue_ids.contains(&issue.id)
        {
            *omitted_counts.entry(issue.thread_id).or_default() += 1;
            let sample = samples.entry(issue.thread_id).or_default();
            if sample.len() < 5 {
                sample.push(
                    names
                        .get(&issue.id)
                        .cloned()
                        .unwrap_or_default()
                        .chars()
                        .take(80)
                        .collect(),
                );
            }
        }
    }

    let affected: Vec<&crate::reading_inputs::ReadingThread> = inputs
        .core
        .threads
        .iter()
        .filter(|thread| omitted_counts.contains_key(&thread.id))
        .collect();
    let mut warnings = Vec::new();
    for thread in affected.iter().take(10) {
        let count = omitted_counts[&thread.id];
        let sample = samples.get(&thread.id).cloned().unwrap_or_default();
        let suffix = if count > sample.len() {
            format!(", … (+{} more)", count - sample.len())
        } else {
            String::new()
        };
        let thread_name: String = thread.title.chars().take(80).collect();
        warnings.push(format!(
            "Strict list omits {count} unread Issues from {thread_name}: {}{}",
            sample.join(", "),
            suffix
        ));
    }
    if affected.len() > 10 {
        warnings.push(format!(
            "Partial coverage also affects {} more Threads.",
            affected.len() - 10
        ));
    }
    warnings
}

/// An authoritative Reading List must not be removed while an owned Plan
/// still points to its immutable identity. A same-name replacement is not a
/// substitute: this would otherwise strand a Plan with HTTP 409 forever.
/// Reuse this preflight in graph repairs, not just the normal DELETE route.
pub(crate) async fn ensure_list_unlinked(
    tx: &Transaction<'_>,
    user_id: i32,
    list_id: i32,
) -> Result<(), ApiError> {
    let raw_source_path = format!("custom-cbl:{list_id}");
    let linked_plan = tx
        .query_opt(
            "SELECT p.id, p.name FROM reading_plan_sources s
         JOIN continuity_plans p ON p.id=s.plan_id
         WHERE p.user_id=$1 AND (s.custom_cbl_list_id=$2 OR s.raw_source_path=$3)
         ORDER BY p.id LIMIT 1",
            &[&user_id, &list_id, &raw_source_path],
        )
        .await
        .map_err(db::query_error)?;
    if let Some(row) = linked_plan {
        let plan_id: i32 = row.get(0);
        let plan_name: String = row.get(1);
        return Err(ApiError::Conflict(format!(
                "Reading List is authoritative for Reading Plan \"{plan_name}\" (#{plan_id}). Relink that plan before deleting the list; nothing was changed."
            )));
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct ReadingListPredecessorChange {
    pub issue_id: i32,
    pub issue_name: String,
    pub before_issue_ids: Vec<i32>,
    pub before_issue_names: Vec<String>,
    pub after_issue_ids: Vec<i32>,
    pub after_issue_names: Vec<String>,
}

fn stored_requirements(mode: &str, entries: &[ReadingListEntry]) -> BTreeMap<i32, Vec<i32>> {
    let mut results = BTreeMap::new();
    let mut earlier = Vec::<i32>::new();
    let mut hold = BTreeSet::<i32>::new();
    for entry in entries {
        if entry.skipped {
            continue;
        }
        let mut sources = hold.clone();
        if mode == "strict" || entry.gate == "hold" {
            sources.extend(&earlier);
        }
        if entry.gate == "after_previous" {
            if let Some(last) = earlier.last() {
                sources.insert(*last);
            }
        }
        results.insert(
            entry.issue_id,
            earlier
                .iter()
                .copied()
                .filter(|id| sources.contains(id))
                .collect(),
        );
        earlier.push(entry.issue_id);
        if entry.gate == "hold" {
            hold.extend(&earlier);
        }
    }
    results
}

fn predecessor_changes(
    before: &BTreeMap<i32, Vec<i32>>,
    after: &BTreeMap<i32, Vec<i32>>,
    labels: &BTreeMap<i32, String>,
) -> Vec<ReadingListPredecessorChange> {
    let ids: BTreeSet<i32> = before.keys().chain(after.keys()).copied().collect();
    ids.into_iter()
        .filter_map(|issue_id| {
            let old = before.get(&issue_id).cloned().unwrap_or_default();
            let new = after.get(&issue_id).cloned().unwrap_or_default();
            if old == new {
                return None;
            }
            let name = |id: &i32| {
                labels
                    .get(id)
                    .cloned()
                    .unwrap_or_else(|| format!("Issue #{id}"))
            };
            Some(ReadingListPredecessorChange {
                issue_id,
                issue_name: name(&issue_id),
                before_issue_names: old.iter().map(&name).collect(),
                after_issue_names: new.iter().map(&name).collect(),
                before_issue_ids: old,
                after_issue_ids: new,
            })
        })
        .collect()
}

fn confirmed_changes_match(
    actual: &[ReadingListPredecessorChange],
    confirmed: &[ReadingListPredecessorChange],
) -> bool {
    let key = |row: &ReadingListPredecessorChange| {
        let mut before = row.before_issue_ids.clone();
        let mut after = row.after_issue_ids.clone();
        before.sort();
        after.sort();
        (row.issue_id, before, after)
    };
    let mut left: Vec<_> = actual.iter().map(&key).collect();
    let mut right: Vec<_> = confirmed.iter().map(&key).collect();
    left.sort();
    right.sort();
    left == right
}

/// PUT /api/v2/reading-lists/{list_id}
///
/// Replaces only this owner's list. Requires an exact structured acknowledgment
/// when the persistent predecessor constraints change. A cycle/invalid-target
/// error leaves all rows as they were because the transaction never commits.
pub async fn update_reading_list(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Path(list_id): Path<i32>,
    Json(request): Json<ReadingListWrite>,
) -> Result<axum::response::Response, ApiError> {
    use axum::response::IntoResponse;

    let name = validate_name(&request.name)?;
    let mut conn = db::checkout(&state).await?;
    let tx = conn
        .build_transaction()
        .isolation_level(tokio_postgres::IsolationLevel::ReadCommitted)
        .start()
        .await
        .map_err(db::query_error)?;
    lock_reader(&tx, user.id()).await?;

    let row = tx
        .query_opt(
            "SELECT name,description,mode,created_at::text,updated_at::text FROM custom_cbl_lists
             WHERE id=$1 AND user_id=$2 FOR UPDATE",
            &[&list_id, &user.id()],
        )
        .await
        .map_err(db::query_error)?
        .ok_or_else(|| ApiError::NotFound("Reading List not found".to_string()))?;
    let current_mode: String = row.get(2);
    let current_updated_at: String = row.get(4);

    if let Some(expected) = request.expected_updated_at.as_deref() {
        if expected != current_updated_at {
            tx.rollback().await.map_err(db::query_error)?;
            return Ok((
                StatusCode::CONFLICT,
                Json(serde_json::json!({
                    "detail": {
                        "code": "reading_list_stale_write",
                        "message": "This Reading List changed since you loaded it. Refresh to review the latest version, then reapply your edit.",
                        "updated_at": current_updated_at,
                    }
                })),
            )
                .into_response());
        }
    }

    // Resolve the shared definition backing this participation list.
    let adoption = tx
        .query_opt(
            "SELECT definition_id FROM global_cbl_definition_adoptions \
             WHERE custom_cbl_list_id = $1 AND user_id = $2",
            &[&list_id, &user.id()],
        )
        .await
        .map_err(db::query_error)?;
    let definition_id: i32 = if let Some(adoption) = adoption {
        adoption.get(0)
    } else {
        crate::global_cbl::definition_writes::adopt_existing_list_tx(&tx, user.id(), list_id)
            .await?
    };

    let def_row = tx
        .query_one(
            "SELECT authority_user_id, updated_at::text FROM global_cbl_definitions WHERE id = $1 FOR UPDATE",
            &[&definition_id],
        )
        .await
        .map_err(db::query_error)?;
    let authority_user_id: i32 = def_row.get(0);
    let definition_revision: String = def_row.get(1);
    if authority_user_id != user.id() {
        tx.rollback().await.map_err(db::query_error)?;
        return Err(ApiError::Forbidden(
            "Only the definition authority may edit this definition".to_string(),
        ));
    }

    let mode = validate_mode(request.mode.as_deref().or(Some(&current_mode)))?;
    let old_entries = load_entries(&tx, list_id).await?;
    let old_requirements = stored_requirements(&current_mode, &old_entries);
    let old_by_issue: BTreeMap<i32, ReadingListEntry> = old_entries
        .iter()
        .cloned()
        .map(|entry| (entry.issue_id, entry))
        .collect();

    let unique: BTreeSet<i32> = request.issue_ids.iter().copied().collect();
    if unique.len() != request.issue_ids.len() {
        tx.rollback().await.map_err(db::query_error)?;
        return Err(ApiError::BadRequest("issue_ids must be unique".into()));
    }
    let owned = owned_issue_ids(&tx, user.id(), &request.issue_ids).await?;
    if owned != unique {
        tx.rollback().await.map_err(db::query_error)?;
        return Err(ApiError::NotFound("Issue not found".into()));
    }
    let checkpoints: BTreeSet<i32> = request
        .checkpoint_issue_ids
        .as_ref()
        .map(|ids| ids.iter().copied().collect())
        .unwrap_or_else(|| {
            old_entries
                .iter()
                .filter(|entry| entry.is_checkpoint)
                .map(|entry| entry.issue_id)
                .collect()
        });
    if !checkpoints.is_subset(&unique) {
        tx.rollback().await.map_err(db::query_error)?;
        return Err(ApiError::Unprocessable(
            "custom_cbl_invalid_checkpoint_targets".to_string(),
        ));
    }

    // Compute targets + predecessor changes before any write, so an unconfirmed
    // edit is a pure 409 with no mutation.
    let mut authored_entries: Vec<crate::global_cbl::domain::AuthoredEntryWrite> = Vec::new();
    for (position, issue_id) in request.issue_ids.iter().enumerate() {
        let old = old_by_issue.get(issue_id);
        let intent = request
            .entry_intents
            .as_ref()
            .and_then(|intents| intents.get(issue_id));
        let gate = intent
            .map(|entry| entry.gate.as_str())
            .or_else(|| old.map(|entry| entry.gate.as_str()))
            .unwrap_or("none");
        if !matches!(gate, "none" | "hold" | "after_previous") {
            tx.rollback().await.map_err(db::query_error)?;
            return Err(ApiError::BadRequest("Invalid gate".into()));
        }
        let targets: Vec<i32> = match request.checkpoint_targets.as_ref() {
            Some(requested) => requested.get(issue_id).cloned().unwrap_or_default(),
            None => {
                if checkpoints.contains(issue_id) {
                    old.map(|entry| {
                        entry
                            .checkpoint_target_issue_ids
                            .iter()
                            .copied()
                            .filter(|target| unique.contains(target))
                            .collect()
                    })
                    .unwrap_or_else(|| {
                        request
                            .issue_ids
                            .get(position + 1)
                            .copied()
                            .into_iter()
                            .collect()
                    })
                } else {
                    vec![]
                }
            }
        };
        let valid: BTreeSet<i32> = targets.iter().copied().collect();
        if targets.len() != valid.len()
            || !valid.is_subset(&unique)
            || valid.contains(issue_id)
            || (!checkpoints.contains(issue_id) && !targets.is_empty())
        {
            tx.rollback().await.map_err(db::query_error)?;
            return Err(ApiError::Unprocessable(
                "custom_cbl_invalid_checkpoint_targets".to_string(),
            ));
        }
        authored_entries.push(crate::global_cbl::domain::AuthoredEntryWrite {
            external_issue_identity_id: None,
            issue_id: Some(*issue_id),
            is_checkpoint: !targets.is_empty(),
            checkpoint_target_issue_ids: targets.clone(),
            gate: gate.to_string(),
        });
    }

    let inputs = graph_preflight(&tx, user).await?;
    // reload entries after? We haven't changed yet; compute new requirements from request order
    // Build a synthetic entries list to compute requirements.
    let mut synthetic_entries: Vec<ReadingListEntry> = Vec::new();
    for (position, issue_id) in request.issue_ids.iter().enumerate() {
        // reconstruct targets for synthetic
        let targets: Vec<i32> = match request.checkpoint_targets.as_ref() {
            Some(requested) => requested.get(issue_id).cloned().unwrap_or_default(),
            None => {
                if checkpoints.contains(issue_id) {
                    old_by_issue
                        .get(issue_id)
                        .map(|e| {
                            e.checkpoint_target_issue_ids
                                .iter()
                                .copied()
                                .filter(|t| unique.contains(t))
                                .collect()
                        })
                        .unwrap_or_default()
                } else {
                    vec![]
                }
            }
        };
        let old = old_by_issue.get(issue_id);
        let intent = request.entry_intents.as_ref().and_then(|i| i.get(issue_id));
        let gate = intent
            .map(|e| e.gate.clone())
            .or_else(|| old.map(|e| e.gate.clone()))
            .unwrap_or_else(|| "none".to_string());
        let skipped = intent
            .map(|e| e.skipped)
            .or_else(|| old.map(|e| e.skipped))
            .unwrap_or(false);
        synthetic_entries.push(ReadingListEntry {
            id: 0,
            position: position as i32,
            issue_id: *issue_id,
            thread_id: old.map(|e| e.thread_id).unwrap_or(0),
            series_name: old.map(|e| e.series_name.clone()).unwrap_or_default(),
            issue_number: old.map(|e| e.issue_number.clone()).unwrap_or_default(),
            status: old.map(|e| e.status.clone()).unwrap_or_default(),
            is_checkpoint: !targets.is_empty(),
            gate,
            skipped,
            checkpoint_target_issue_ids: targets,
        });
    }
    let new_requirements = stored_requirements(&mode, &synthetic_entries);
    let labels: BTreeMap<i32, String> = old_entries
        .iter()
        .chain(synthetic_entries.iter())
        .map(|entry| {
            (
                entry.issue_id,
                format!("{} #{}", entry.series_name, entry.issue_number),
            )
        })
        .collect();
    let changes = predecessor_changes(&old_requirements, &new_requirements, &labels);
    let confirmation: Vec<ReadingListPredecessorChange> = request
        .confirmed_predecessor_changes
        .as_ref()
        .map_or(Ok(Vec::new()), |value| {
            serde_json::from_value(value.clone()).map_err(|e| {
                tracing::debug!(
                    error_kind = crate::error_kind(&e),
                    "preserved underlying error before mapping"
                );
                ApiError::Unprocessable("Invalid predecessor confirmation".into())
            })
        })?;
    if !changes.is_empty() && !confirmed_changes_match(&changes, &confirmation) {
        tx.rollback().await.map_err(db::query_error)?;
        return Ok((
            StatusCode::CONFLICT,
            Json(serde_json::json!({
                "detail": {
                    "code": "reading_list_predecessor_confirmation_required",
                    "predecessor_changes": changes
                }
            })),
        )
            .into_response());
    }

    tx.commit().await.map_err(db::query_error)?;
    drop(conn);

    // Extract skipped intents for the caller's own participation.
    let skipped_intents: Option<std::collections::BTreeMap<i32, bool>> = request
        .entry_intents
        .as_ref()
        .map(|intents| {
            intents
                .iter()
                .filter_map(|(issue_id, intent)| {
                    if intent.skipped {
                        Some((*issue_id, true))
                    } else {
                        None
                    }
                })
                .collect()
        });

    // Apply the shared definition edit (propagates to all adopters).
    let edit = crate::global_cbl::edit::DefinitionEdit {
        expected_revision: definition_revision,
        name: Some(name.clone()),
        description: Some(request.description.clone()),
        mode: Some(mode.clone()),
        entries: Some(authored_entries),
        caller_skipped_intents: skipped_intents.as_ref(),
    };
    crate::global_cbl::edit::edit_definition(&state, user, definition_id, edit).await?;

    let mut conn = db::checkout(&state).await?;
    let tx2 = conn
        .build_transaction()
        .isolation_level(tokio_postgres::IsolationLevel::ReadCommitted)
        .start()
        .await
        .map_err(db::query_error)?;
    let entries = load_entries(&tx2, list_id).await?;
    let warnings = strict_coverage_warnings(&inputs, &entries, &mode);
    drop(tx2);
    drop(conn);
    let mut json = serde_json::to_value(ReadingList {
        id: 0,
        // placeholder, replaced below
        user_id: user.id(),
        name: name.clone(),
        description: request.description.clone(),
        mode: mode.clone(),
        issue_count: entries.len() as i32,
        created_at: row.get(3),
        updated_at: String::new(),
        entries: entries.clone(),
        warnings: warnings.clone(),
        list_version: 0,
        source_revision_sha: None,
        source_content_hash: None,
        selections: None,
        overlap_decisions: None,
    })
    .map_err(|e| {
        tracing::debug!(error_kind = crate::error_kind(&e), "serialization failed");
        ApiError::Internal("Reading List serialization failed".into())
    })?;
    // Fix id and updated_at from persisted row.
    json["id"] = serde_json::json!(list_id);
    let conn2 = db::checkout(&state).await?;
    if let Some(row) = load_list(&conn2, list_id, user.id()).await? {
        json["updated_at"] = serde_json::json!(row.5);
        json["list_version"] = serde_json::json!(row.7);
        json["source_revision_sha"] = serde_json::json!(row.8);
        json["source_content_hash"] = serde_json::json!(row.9);
        json["selections"] = serde_json::json!(row.10);
        json["overlap_decisions"] = serde_json::json!(row.11);
        json["created_at"] = serde_json::json!(row.4);
    }
    json["predecessor_changes"] = serde_json::to_value(&changes).unwrap_or_default();
    json["warnings"] = serde_json::to_value(&warnings).unwrap_or_default();
    Ok((StatusCode::OK, Json(json)).into_response())
}
#[utoipa::path(
    put,
    path = "/api/v2/reading-lists/{list_id}",
    tag = "reading-lists",
    params(("list_id" = i32, Path, description = "Owned Reading List identifier")),
    request_body = ReadingListWrite,
    responses(
        (status = 200, description = "Updated owner-scoped Reading List", body = ReadingList),
        (status = 401, description = "Not authenticated"),
        (status = 404, description = "Reading List not found"),
        (status = 409, description = "Predecessor changes must be acknowledged"),
        (status = 422, description = "Invalid Issue or checkpoint")
    ),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
pub fn update_reading_list_documentation() {}

pub async fn delete_reading_list(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Path(list_id): Path<i32>,
) -> Result<StatusCode, ApiError> {
    crate::global_cbl::definition_writes::delete_participation(&state, user, list_id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// `GET /api/v2/reading-lists/{list_id}/reader`
pub async fn read_reading_list(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Path(list_id): Path<i32>,
) -> Result<Json<ReadingListReader>, ApiError> {
    let conn = db::checkout(&state).await?;
    let Some(row) = load_list(&conn, list_id, user.id()).await? else {
        return Err(ApiError::NotFound("Reading List not found".to_string()));
    };
    let entries = load_entries_conn(&conn, list_id).await?;
    drop(conn);

    let validated = option_inputs::load_option_inputs_contained(&state, user).await?;
    let evaluated = reading_eligibility::evaluate(&validated)?;
    let inputs = validated.inputs();
    let titles: BTreeMap<i32, String> = inputs
        .core
        .threads
        .iter()
        .map(|thread| (thread.id, thread.title.clone()))
        .collect();
    let numbers: BTreeMap<i32, String> = inputs
        .core
        .issues
        .iter()
        .map(|issue| (issue.id, issue.issue_number.clone()))
        .collect();
    let thread_of: BTreeMap<i32, i32> = inputs
        .core
        .issues
        .iter()
        .map(|issue| (issue.id, issue.thread_id))
        .collect();
    let list_names: BTreeMap<i32, String> = inputs
        .lists
        .iter()
        .map(|list| (list.list_id, list.name.clone()))
        .collect();
    let excluded = &inputs.excluded_issue_ids;

    let mut projected = vec![];
    for entry in entries {
        let availability;
        let mut explanation = None;
        if entry.status == "read" {
            availability = "read".into();
        } else if excluded.contains(&entry.issue_id) {
            availability = "excluded".into();
        } else if let Some(state) = evaluated.get(&entry.thread_id) {
            if entry.issue_id != state.next_issue_id.unwrap_or_default() {
                availability = "later".into();
            } else {
                availability = if state.eligible {
                    "available"
                } else {
                    "blocked"
                }
                .into();
                let mut reasons = vec![];
                let mut dependencies = vec![];
                for gate in
                    reading_blocker_projection::describe_blocker_gates(state.blockers.clone())
                {
                    let origin = match gate.blocker.kind.as_str() {
                        "prerequisite" => {
                            if gate.blocker.origin.as_deref() == Some("reader") {
                                "Reader prerequisite".to_string()
                            } else {
                                "Converted prerequisite".to_string()
                            }
                        }
                        kind => {
                            let label = match kind {
                                "strict_order" => "Strict order",
                                "hold" => "Hold",
                                "after_previous" => "Wait for previous",
                                "reading_cycle" => "Reading constraint cycle",
                                other => other,
                            };
                            let list = gate
                                .blocker
                                .list_id
                                .and_then(|id| list_names.get(&id))
                                .map(String::as_str)
                                .unwrap_or("Reading List");
                            format!("{label} in {list}")
                        }
                    };
                    for issue_id in gate.described_issue_ids {
                        let series = thread_of
                            .get(&issue_id)
                            .and_then(|id| titles.get(id))
                            .cloned()
                            .unwrap_or_else(|| "Required series".to_string());
                        let number = numbers.get(&issue_id).cloned().unwrap_or_default();
                        let label = format!("{origin}: waiting on {series} #{number}");
                        reasons.push(label.clone());
                        dependencies.push(ReadingListDependency {
                            thread_id: *thread_of.get(&issue_id).unwrap_or(&0),
                            thread_title: series,
                            issue_number: number,
                            label,
                            issue_id: Some(issue_id),
                            list_id: gate.blocker.list_id,
                        });
                    }
                }
                if state.next_issue_id.is_none() {
                    reasons.push("No available unread issue".to_string());
                }
                explanation = Some(ReadingListBlockerExplanation {
                    is_blocked: !state.eligible,
                    blocking_reasons: reasons,
                    blocking_dependencies: dependencies,
                });
            }
        } else {
            availability = "inactive".into();
        }
        projected.push(ReadingListReaderEntry {
            id: entry.id,
            position: entry.position,
            issue_id: entry.issue_id,
            thread_id: entry.thread_id,
            series_name: entry.series_name,
            issue_number: entry.issue_number,
            status: entry.status,
            is_checkpoint: entry.is_checkpoint,
            gate: entry.gate,
            skipped: entry.skipped,
            checkpoint_target_issue_ids: entry.checkpoint_target_issue_ids,
            availability,
            explanation,
        });
    }
    Ok(Json(ReadingListReader {
        list_id: row.0,
        name: row.1,
        mode: row.3,
        entries: projected,
    }))
}

async fn load_entries_conn(
    conn: &deadpool_postgres::Object,
    list_id: i32,
) -> Result<Vec<ReadingListEntry>, ApiError> {
    let rows = conn
        .query(
            "SELECT e.id, e.position, e.issue_id, i.thread_id, t.title, i.issue_number,
                    i.status, e.is_checkpoint, e.gate, e.skipped,
                    e.checkpoint_target_issue_ids::text
             FROM custom_cbl_entries e
             JOIN issues i ON i.id=e.issue_id
             JOIN threads t ON t.id=i.thread_id
             WHERE e.list_id=$1
             ORDER BY e.position, e.id",
            &[&list_id],
        )
        .await
        .map_err(db::query_error)?;
    Ok(rows
        .iter()
        .map(|row| ReadingListEntry {
            id: row.get(0),
            position: row.get(1),
            issue_id: row.get(2),
            thread_id: row.get(3),
            series_name: row.get(4),
            issue_number: row.get(5),
            status: row.get(6),
            is_checkpoint: row.get(7),
            gate: row.get(8),
            skipped: row.get(9),
            checkpoint_target_issue_ids: serde_json::from_str::<Vec<i32>>(
                &row.get::<_, String>(10),
            )
            .unwrap_or_default(),
        })
        .collect())
}

/// Request for a batched reading-list membership check scoped to thread IDs.
///
/// Returns which of the requested threads appear in any owned reading list,
/// optionally excluding one list (the container the action is initiated from).
#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ReadingListMembershipCheckRequest {
    /// Thread IDs to check. Duplicates and non-positive values are ignored.
    pub thread_ids: Vec<i32>,
    /// When set, exclude this reading list from the membership check.
    #[serde(default)]
    pub exclude_list_id: Option<i32>,
}

/// Batched reading-list membership check response.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ReadingListMembershipCheckResponse {
    /// Thread IDs from the request that belong to at least one other owned
    /// reading list (after applying `exclude_list_id`).
    pub thread_ids: Vec<i32>,
}

const MAX_MEMBERSHIP_CHECK_THREAD_IDS: usize = 1000;

/// `POST /api/v2/reading-lists/memberships:check`
///
/// Batched, owner-scoped lookup of which requested threads appear in any
/// reading list, scoped to the provided thread IDs. Used to detect "series in
/// another active list" without fetching every list's details.
pub async fn check_thread_memberships(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Json(request): Json<ReadingListMembershipCheckRequest>,
) -> Result<Json<ReadingListMembershipCheckResponse>, ApiError> {
    if request.thread_ids.is_empty() {
        return Err(ApiError::BadRequest(
            "thread_ids must contain at least one id".to_string(),
        ));
    }
    if request.thread_ids.len() > MAX_MEMBERSHIP_CHECK_THREAD_IDS {
        return Err(ApiError::BadRequest(format!(
            "thread_ids must contain at most {MAX_MEMBERSHIP_CHECK_THREAD_IDS} ids"
        )));
    }

    let mut thread_ids: Vec<i32> = request
        .thread_ids
        .into_iter()
        .filter(|id| *id > 0)
        .collect();
    thread_ids.sort_unstable();
    thread_ids.dedup();
    if thread_ids.is_empty() {
        return Err(ApiError::BadRequest(
            "thread_ids must contain at least one positive id".to_string(),
        ));
    }

    let conn = db::checkout(&state).await?;
    let matched: Vec<i32> = if let Some(exclude_list_id) = request.exclude_list_id {
        let rows = conn
            .query(
                "SELECT DISTINCT i.thread_id \
                 FROM custom_cbl_entries e \
                 JOIN custom_cbl_lists l ON l.id = e.list_id \
                 JOIN issues i ON i.id = e.issue_id \
                 WHERE l.user_id = $1 \
                   AND e.list_id <> $2 \
                   AND i.thread_id = ANY($3::int[]) \
                 ORDER BY i.thread_id",
                &[&user.id(), &exclude_list_id, &thread_ids],
            )
            .await
            .map_err(db::query_error)?;
        rows.iter().map(|row| row.get(0)).collect()
    } else {
        let rows = conn
            .query(
                "SELECT DISTINCT i.thread_id \
                 FROM custom_cbl_entries e \
                 JOIN custom_cbl_lists l ON l.id = e.list_id \
                 JOIN issues i ON i.id = e.issue_id \
                 WHERE l.user_id = $1 \
                   AND i.thread_id = ANY($2::int[]) \
                 ORDER BY i.thread_id",
                &[&user.id(), &thread_ids],
            )
            .await
            .map_err(db::query_error)?;
        rows.iter().map(|row| row.get(0)).collect()
    };

    Ok(Json(ReadingListMembershipCheckResponse {
        thread_ids: matched,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metadata_validation_rejects_empty_names_and_unknown_modes() {
        assert!(validate_name("   ").is_err());
        assert_eq!(validate_name(" Julix ").unwrap(), "Julix");
        assert!(validate_mode(Some("nonsense")).is_err());
        assert_eq!(validate_mode(None).unwrap(), "loose");
        assert_eq!(validate_mode(Some("strict")).unwrap(), "strict");
    }
}
