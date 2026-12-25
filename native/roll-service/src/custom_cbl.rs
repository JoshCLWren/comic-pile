//! Reading List authoring operations on /api/v2/reading-lists paths.
//!
//! Issue search, export, Reading Plan application and overlap decisions.
//! They share tables and authorization logic with the canonical
//! `reading_list` resource handlers.

use crate::{
    auth::AuthenticatedUser,
    cbl_catalog::{ValidationErrorItem, ValidationErrorResponse},
    db, option_inputs,
    reading_constraints::ValidatedReadingInputs,
    reading_graph::custom_cbl_cycle_conflict,
    ApiError, AppState,
};
use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use deadpool_postgres::Transaction;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use tokio_postgres::types::ToSql;

const QUEUE_LOCK_NAMESPACE: i32 = 699001;

#[derive(Debug, Clone, Deserialize, Serialize, utoipa::ToSchema)]
pub struct CustomCBLEntryIntent {
    pub gate: String,
    #[serde(default)]
    pub skipped: bool,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct CustomCBLEntryResponse {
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
pub struct CustomCBLListItem {
    pub id: i32,
    pub name: String,
    pub description: Option<String>,
    pub mode: String,
    pub issue_count: i32,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct CustomCBLResponse {
    pub id: i32,
    pub user_id: i32,
    pub name: String,
    pub description: Option<String>,
    pub mode: String,
    pub issue_count: i32,
    pub created_at: String,
    pub updated_at: String,
    pub entries: Vec<CustomCBLEntryResponse>,
    #[serde(default)]
    pub predecessor_changes: Vec<CustomCBLPredecessorChange>,
    #[serde(default)]
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct CustomCBLPredecessorChange {
    pub issue_id: i32,
    pub issue_name: String,
    pub before_issue_ids: Vec<i32>,
    pub before_issue_names: Vec<String>,
    pub after_issue_ids: Vec<i32>,
    pub after_issue_names: Vec<String>,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct CustomCBLIssueSearchResult {
    pub issue_id: i32,
    pub thread_id: i32,
    pub series_name: String,
    pub issue_number: String,
    pub status: String,
    /// Exact provider-supplied CDN URL. Null when unmapped; never image bytes.
    #[serde(default)]
    pub cover_image_url: Option<String>,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CustomCBLWrite {
    pub name: String,
    pub description: Option<String>,
    pub mode: Option<String>,
    #[serde(default)]
    pub issue_ids: Vec<i32>,
    #[serde(default)]
    pub entry_intents: Option<BTreeMap<i32, CustomCBLEntryIntent>>,
    #[serde(default)]
    pub checkpoint_issue_ids: Option<Vec<i32>>,
    #[serde(default)]
    pub checkpoint_targets: Option<BTreeMap<i32, Vec<i32>>>,
    #[serde(default)]
    pub confirmed_predecessor_changes: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct OverlapDecisionItem {
    pub id: i32,
    pub list_id: i32,
    pub continuing_volume_id: String,
    pub waiting_volume_id: String,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct OverlapVolumeCandidate {
    pub thread_id: i32,
    pub thread_title: String,
    pub volume_id: String,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct OverlapDecisionSetResponse {
    pub list_id: i32,
    pub updated_at: String,
    #[serde(default)]
    pub decisions: Vec<OverlapDecisionItem>,
    #[serde(default)]
    pub candidate_volumes: Vec<OverlapVolumeCandidate>,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct OverlapDecisionWrite {
    pub continuing_volume_id: String,
    pub waiting_volume_id: String,
    pub expected_updated_at: Option<String>,
}

pub(crate) async fn lock_reader(tx: &Transaction<'_>, user_id: i32) -> Result<(), ApiError> {
    tx.execute(
        "SELECT pg_advisory_xact_lock($1,$2)",
        &[&QUEUE_LOCK_NAMESPACE, &user_id],
    )
    .await
    .map_err(db::query_error)?;
    Ok(())
}

#[allow(dead_code)]
fn validate_name(name: &str) -> Result<String, ApiError> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 200 {
        return Err(ApiError::BadRequest(
            "Reading List name must be between 1 and 200 characters".to_string(),
        ));
    }
    Ok(name.to_string())
}

#[allow(dead_code)]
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

#[allow(dead_code)]
async fn load_list(
    conn: &deadpool_postgres::Object,
    list_id: i32,
    user_id: i32,
) -> Result<Option<(i32, String, Option<String>, String, String, String, i32)>, ApiError> {
    let row = conn
        .query_opt(
            "SELECT l.id, l.name, l.description, l.mode, l.created_at::text, l.updated_at::text,
                    l.user_id, count(e.id)::int
             FROM custom_cbl_lists l
             LEFT JOIN custom_cbl_entries e ON e.list_id=l.id
             WHERE l.id=$1 AND l.user_id=$2
             GROUP BY l.id",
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
            row.get(7),
        )
    }))
}

#[allow(dead_code)]
fn list_item_from_row(
    row: (i32, String, Option<String>, String, String, i32),
) -> CustomCBLListItem {
    CustomCBLListItem {
        id: row.0,
        name: row.1,
        description: row.2,
        mode: row.3,
        updated_at: row.4,
        issue_count: row.5,
    }
}

#[allow(dead_code)]
fn response_from_row(
    row: (i32, String, Option<String>, String, String, String, i32),
    user_id: i32,
    entries: Vec<CustomCBLEntryResponse>,
    predecessor_changes: Vec<CustomCBLPredecessorChange>,
    warnings: Vec<String>,
) -> CustomCBLResponse {
    CustomCBLResponse {
        id: row.0,
        user_id,
        name: row.1,
        description: row.2,
        mode: row.3,
        created_at: row.4,
        updated_at: row.5,
        issue_count: row.6,
        entries,
        predecessor_changes,
        warnings,
    }
}

/// Mirror Python `validate_authored_list` strict partial-coverage warnings.
///
/// A strict list still represents every placed Thread, so unread, unexcluded,
/// skipped Issues inside those Threads are reported even though execution
/// ignores them. The same bounded snapshot feeds the cycle preflight, so no
/// extra round trip is needed here.
#[allow(dead_code)]
fn strict_coverage_warnings(
    inputs: &option_inputs::OptionInputs,
    entries: &[CustomCBLEntryResponse],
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

#[allow(dead_code)]
fn stored_requirements(mode: &str, entries: &[CustomCBLEntryResponse]) -> BTreeMap<i32, Vec<i32>> {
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

#[allow(dead_code)]
fn predecessor_changes(
    before: &BTreeMap<i32, Vec<i32>>,
    after: &BTreeMap<i32, Vec<i32>>,
    labels: &BTreeMap<i32, String>,
) -> Vec<CustomCBLPredecessorChange> {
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
            Some(CustomCBLPredecessorChange {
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

#[allow(dead_code)]
fn confirmed_changes_match(
    actual: &[CustomCBLPredecessorChange],
    confirmed: &[CustomCBLPredecessorChange],
) -> bool {
    let key = |row: &CustomCBLPredecessorChange| {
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

#[allow(dead_code)]
fn normalize_checkpoint_targets(
    issue_ids: &[i32],
    checkpoint_issue_ids: Option<&Vec<i32>>,
    checkpoint_targets: Option<&BTreeMap<i32, Vec<i32>>>,
    previous_entries: &[CustomCBLEntryResponse],
) -> Result<BTreeMap<i32, Vec<i32>>, ApiError> {
    let membership: BTreeSet<i32> = issue_ids.iter().copied().collect();
    let checkpoint_set: BTreeSet<i32> = checkpoint_issue_ids
        .map(|ids| ids.iter().copied().collect())
        .unwrap_or_default();
    if !checkpoint_set.is_subset(&membership) {
        return Err(invalid_checkpoint_targets());
    }

    let mut targets = if let Some(requested) = checkpoint_targets {
        requested.clone()
    } else {
        let mut preserved = BTreeMap::new();
        for (index, entry) in previous_entries.iter().enumerate() {
            let entry_targets = if !entry.checkpoint_target_issue_ids.is_empty() {
                entry.checkpoint_target_issue_ids.clone()
            } else if entry.is_checkpoint {
                previous_entries
                    .get(index + 1)
                    .map(|next| vec![next.issue_id])
                    .unwrap_or_default()
            } else {
                Vec::new()
            };
            let filtered: Vec<i32> = entry_targets
                .into_iter()
                .filter(|target| membership.contains(target))
                .collect();
            if membership.contains(&entry.issue_id)
                && match checkpoint_issue_ids {
                    Some(_) => checkpoint_set.contains(&entry.issue_id),
                    None => true,
                }
                && !filtered.is_empty()
            {
                preserved.insert(entry.issue_id, filtered);
            }
        }
        preserved
    };

    if checkpoint_targets.is_none() {
        for (position, source) in issue_ids.iter().enumerate() {
            if checkpoint_set.contains(source) && !targets.contains_key(source) {
                let default_target = issue_ids
                    .get(position + 1)
                    .copied()
                    .into_iter()
                    .collect::<Vec<_>>();
                targets.insert(*source, default_target);
            }
        }
    }

    targets.retain(|_, values| !values.is_empty());
    for (source, values) in &targets {
        let unique: BTreeSet<i32> = values.iter().copied().collect();
        if !membership.contains(source)
            || unique.len() != values.len()
            || unique.contains(source)
            || !unique.is_subset(&membership)
        {
            return Err(invalid_checkpoint_targets());
        }
    }
    Ok(targets)
}

#[allow(dead_code)]
fn invalid_checkpoint_targets() -> ApiError {
    ApiError::structured(
        StatusCode::UNPROCESSABLE_ENTITY,
        json!({"code": "custom_cbl_invalid_checkpoint_targets"}),
    )
}

#[allow(dead_code)]
fn issue_not_owned(issue_ids: &[i32], owned: &BTreeSet<i32>) -> ApiError {
    let missing: Vec<i32> = issue_ids
        .iter()
        .copied()
        .filter(|issue_id| !owned.contains(issue_id))
        .collect();
    ApiError::structured(
        StatusCode::UNPROCESSABLE_ENTITY,
        json!({"code": "custom_cbl_issue_not_owned", "issue_ids": missing}),
    )
}

async fn load_list_entries_for_export(
    tx: &Transaction<'_>,
    list_id: i32,
) -> Result<Vec<CustomCBLEntryResponse>, ApiError> {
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
        .map(|row| CustomCBLEntryResponse {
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

fn export_custom_cbl_xml(name: &str, entries: &[CustomCBLEntryResponse]) -> String {
    use html_escape::encode_text;
    let books = entries
        .iter()
        .map(|entry| {
            format!(
                "    <Book Series=\"{}\" Number=\"{}\" />",
                encode_text(&entry.series_name),
                encode_text(&entry.issue_number)
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<ReadingList>\n  <Name>{}</Name>\n  <NumIssues>{}</NumIssues>\n  <Books>\n{}\n  </Books>\n</ReadingList>\n",
        encode_text(name),
        entries.len(),
        books
    )
}

// ========================================================================
// Overlap Decisions
// ========================================================================

fn normalized_volume_key(key: &str) -> Option<String> {
    let rest = key.strip_prefix("comicvine:")?;
    if rest.is_empty() {
        return None;
    }

    let numeric = rest.strip_prefix("4050-").unwrap_or(rest);
    if !numeric.is_empty() && numeric.chars().all(|c| c.is_ascii_digit()) {
        let trimmed = numeric.trim_start_matches('0');
        return Some(format!(
            "comicvine:{}",
            if trimmed.is_empty() { "0" } else { trimmed }
        ));
    }

    let mut chars = rest.chars();
    let first = chars.next()?;
    if !first.is_ascii_alphanumeric() {
        return None;
    }
    if chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-')) {
        Some(format!("comicvine:{rest}"))
    } else {
        None
    }
}

fn volume_external_id_variants(key: &str) -> Vec<String> {
    let Some(normalized) = normalized_volume_key(key) else {
        return Vec::new();
    };
    let rest = normalized.strip_prefix("comicvine:").unwrap_or_default();
    let mut variants = vec![rest.to_string()];
    if rest.chars().all(|c| c.is_ascii_digit()) {
        variants.push(format!("4050-{rest}"));
    }
    variants.sort();
    variants.dedup();
    variants
}

fn timestamp_token_to_utc(value: &str) -> Option<chrono::DateTime<chrono::Utc>> {
    if let Ok(parsed) = chrono::DateTime::parse_from_rfc3339(value) {
        return Some(parsed.with_timezone(&chrono::Utc));
    }
    let mut normalized = value.trim().replacen(' ', "T", 1);
    if normalized.len() >= 3 {
        let suffix = &normalized[normalized.len() - 3..];
        if (suffix.starts_with('+') || suffix.starts_with('-'))
            && suffix[1..].chars().all(|c| c.is_ascii_digit())
        {
            normalized.push_str(":00");
        }
    }
    chrono::DateTime::parse_from_rfc3339(&normalized)
        .map(|parsed| parsed.with_timezone(&chrono::Utc))
        .ok()
}

async fn load_overlap_decisions(
    tx: &Transaction<'_>,
    user_id: i32,
) -> Result<Vec<OverlapDecisionItem>, ApiError> {
    let rows = tx
        .query(
            "SELECT d.id, d.list_id, d.created_at::text, d.updated_at::text,
                    ci.provider, ci.external_id, wi.provider, wi.external_id
             FROM custom_cbl_overlap_decisions d
             JOIN external_identities ci ON ci.id = d.continuing_external_identity_id
             JOIN external_identities wi ON wi.id = d.waiting_external_identity_id
             WHERE d.user_id = $1
             ORDER BY d.id",
            &[&user_id],
        )
        .await
        .map_err(db::query_error)?;

    let mut decisions = Vec::new();
    for row in rows {
        let continuing_key = format!("{}:{}", row.get::<_, String>(4), row.get::<_, String>(5));
        let waiting_key = format!("{}:{}", row.get::<_, String>(6), row.get::<_, String>(7));
        if let (Some(continuing), Some(waiting)) = (
            normalized_volume_key(&continuing_key),
            normalized_volume_key(&waiting_key),
        ) {
            decisions.push(OverlapDecisionItem {
                id: row.get(0),
                list_id: row.get(1),
                created_at: row.get(2),
                updated_at: row.get(3),
                continuing_volume_id: continuing,
                waiting_volume_id: waiting,
            });
        }
    }
    Ok(decisions)
}

async fn load_list_overlap_decisions(
    tx: &Transaction<'_>,
    user_id: i32,
    list_id: i32,
) -> Result<Vec<OverlapDecisionItem>, ApiError> {
    let rows = tx
        .query(
            "SELECT d.id, d.list_id, d.created_at::text, d.updated_at::text,
                    ci.provider, ci.external_id, wi.provider, wi.external_id
             FROM custom_cbl_overlap_decisions d
             JOIN external_identities ci ON ci.id = d.continuing_external_identity_id
             JOIN external_identities wi ON wi.id = d.waiting_external_identity_id
             WHERE d.user_id = $1 AND d.list_id = $2
             ORDER BY d.id",
            &[&user_id, &list_id],
        )
        .await
        .map_err(db::query_error)?;

    let mut decisions = Vec::new();
    for row in rows {
        let continuing_key = format!("{}:{}", row.get::<_, String>(4), row.get::<_, String>(5));
        let waiting_key = format!("{}:{}", row.get::<_, String>(6), row.get::<_, String>(7));
        if let (Some(continuing), Some(waiting)) = (
            normalized_volume_key(&continuing_key),
            normalized_volume_key(&waiting_key),
        ) {
            decisions.push(OverlapDecisionItem {
                id: row.get(0),
                list_id: row.get(1),
                created_at: row.get(2),
                updated_at: row.get(3),
                continuing_volume_id: continuing,
                waiting_volume_id: waiting,
            });
        }
    }
    Ok(decisions)
}

async fn load_thread_volume_candidates(
    tx: &Transaction<'_>,
    user_id: i32,
) -> Result<Vec<OverlapVolumeCandidate>, ApiError> {
    let rows = tx
        .query(
            "SELECT t.id, t.title
             FROM threads t
             WHERE t.user_id = $1",
            &[&user_id],
        )
        .await
        .map_err(db::query_error)?;

    let thread_ids: Vec<i32> = rows.iter().map(|row| row.get(0)).collect();
    if thread_ids.is_empty() {
        return Ok(Vec::new());
    }

    let confirmed = tx
        .query(
            "SELECT t.id, ei.external_id
             FROM threads t
             JOIN thread_external_series_mappings tem ON tem.thread_id = t.id
             JOIN external_identities ei ON ei.id = tem.external_identity_id
             WHERE t.id = ANY($1) AND t.user_id = $2
               AND tem.status = 'confirmed'
               AND ei.entity_type = 'series'
               AND ei.provider = 'comicvine'",
            &[&thread_ids, &user_id],
        )
        .await
        .map_err(db::query_error)?;

    let catalog = tx
        .query(
            "SELECT t.id, ei.external_id
             FROM threads t
             JOIN catalog_series cs ON cs.id = t.catalog_series_id
             JOIN external_identities ei ON ei.id = cs.canonical_external_identity_id
             WHERE t.id = ANY($1) AND t.user_id = $2
               AND ei.entity_type = 'series'
               AND ei.provider = 'comicvine'",
            &[&thread_ids, &user_id],
        )
        .await
        .map_err(db::query_error)?;

    let mut candidates: std::collections::HashMap<i32, std::collections::HashSet<String>> =
        std::collections::HashMap::new();
    for row in confirmed.iter().chain(catalog.iter()) {
        let thread_id: i32 = row.get(0);
        let external_id: String = row.get(1);
        if let Some(key) = normalized_volume_key(&format!("comicvine:{}", external_id)) {
            candidates.entry(thread_id).or_default().insert(key);
        }
    }

    let mut result = Vec::new();
    for row in rows {
        let thread_id: i32 = row.get(0);
        let title: String = row.get(1);
        if let Some(keys) = candidates.get(&thread_id) {
            if keys.len() == 1 {
                if let Some(volume_id) = keys.iter().next() {
                    result.push(OverlapVolumeCandidate {
                        thread_id,
                        thread_title: title,
                        volume_id: volume_id.clone(),
                    });
                }
            }
        }
    }
    result.sort_by_key(|candidate| candidate.thread_id);
    Ok(result)
}

async fn resolve_volume_identity_ids(
    tx: &Transaction<'_>,
    keys: &[String],
) -> Result<std::collections::HashMap<String, i32>, ApiError> {
    if keys.is_empty() {
        return Ok(std::collections::HashMap::new());
    }
    let mut candidates = std::collections::HashSet::new();
    for key in keys {
        for variant in volume_external_id_variants(key) {
            candidates.insert(variant);
        }
    }
    if candidates.is_empty() {
        return Ok(std::collections::HashMap::new());
    }
    let candidate_vec: Vec<String> = candidates.into_iter().collect();
    let rows = tx
        .query(
            "SELECT id, external_id FROM external_identities
              WHERE provider = 'comicvine' AND entity_type = 'series'
              AND external_id = ANY($1::text[])",
            &[&candidate_vec],
        )
        .await
        .map_err(db::query_error)?;

    let mut resolved = std::collections::HashMap::new();
    for row in rows {
        let id: i32 = row.get(0);
        let external_id: String = row.get(1);
        if let Some(canonical) = normalized_volume_key(&format!("comicvine:{}", external_id)) {
            resolved.insert(canonical, id);
        }
    }
    let mut result = std::collections::HashMap::new();
    for key in keys {
        if let Some(norm) = normalized_volume_key(key) {
            if let Some(&id) = resolved.get(&norm) {
                result.insert(norm, id);
            }
        }
    }
    Ok(result)
}

/// Check the overlap decisions about to be saved, and store the blocked flags
/// they lead to. The caller saves the same decisions in this transaction.
async fn validate_projection(
    tx: &Transaction<'_>,
    user: &AuthenticatedUser,
    projected: &std::collections::HashMap<i32, Vec<(String, String)>>,
) -> Result<(), ApiError> {
    let mut inputs = option_inputs::load_inputs_in_transaction(tx, *user).await?;
    let names = inputs
        .lists
        .iter()
        .map(|list| (list.list_id, list.name.clone()))
        .collect::<BTreeMap<_, _>>();

    // Update overlap decisions in the loaded inputs
    for list in &mut inputs.lists {
        if let Some(decisions) = projected.get(&list.list_id) {
            list.overlap_decisions = decisions
                .iter()
                .map(|(c, w)| option_inputs::OverlapDecision {
                    continuing_volume_id: c.clone(),
                    waiting_volume_id: w.clone(),
                })
                .collect();
        }
    }

    let validated = ValidatedReadingInputs::new(inputs.clone(), &names)
        .map_err(|error| custom_cbl_cycle_conflict(error, &inputs))?;
    crate::issue_service::refresh_blocked_from(tx, user.id(), &validated).await
}

fn guard_version(current: &str, expected: Option<&str>) -> Result<(), ApiError> {
    if let Some(expected) = expected {
        let matches = match (
            timestamp_token_to_utc(current),
            timestamp_token_to_utc(expected),
        ) {
            (Some(current_at), Some(expected_at)) => current_at == expected_at,
            _ => current == expected,
        };
        if !matches {
            return Err(ApiError::structured(
                StatusCode::CONFLICT,
                json!({
                    "code": "reading_overlap_version_conflict",
                    "message": "The Reading List's overlap decisions changed since they were read",
                    "updated_at": current
                }),
            ));
        }
    }
    Ok(())
}

// ========================================================================
// Handlers
// ========================================================================

/// Search the reader's owned issues to add to a custom Reading List.
#[utoipa::path(
    get,
    path = "/api/v2/reading-lists/issue-candidates",
    tag = "reading-lists",
    params(
        ("q" = Option<String>, Query, description = "Case-insensitive title or issue-number filter, max 200 characters"),
        ("limit" = Option<i32>, Query, description = "Maximum results, 1-100 (default 30)")
    ),
    responses(
        (status = 200, description = "Matching owned issues", body = Vec<CustomCBLIssueSearchResult>),
        (status = 401, description = "Not authenticated"),
        (status = 422, description = "Query failed validation", body = ValidationErrorResponse),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
pub async fn search_custom_cbl_issues(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Query(params): Query<CustomCBLSearchParams>,
) -> Response {
    async fn inner(
        state: Arc<AppState>,
        user_id: i32,
        params: CustomCBLSearchParams,
    ) -> Result<Json<Vec<CustomCBLIssueSearchResult>>, SearchError> {
        let raw_q = params.q.unwrap_or_default();
        let mut validation_errors = Vec::new();
        if raw_q.chars().count() > MAX_SEARCH_Q_LENGTH {
            validation_errors.push(validation_string_too_long("q", &raw_q, MAX_SEARCH_Q_LENGTH));
        }
        let limit = parse_search_limit(params.limit.as_deref(), &mut validation_errors);
        let Some(limit) = limit else {
            return Err(SearchError::ValidationItems(validation_errors));
        };
        if !validation_errors.is_empty() {
            return Err(SearchError::ValidationItems(validation_errors));
        }

        let conn = db::checkout(&state).await?;
        let normalized = raw_q.trim();
        // #7631: match every whitespace-separated token independently, so a
        // title + number query ("Exiles 53") finds "Exiles" #53. The previous
        // contiguous ILIKE required the literal "Exiles 53" inside one field,
        // which neither the series title nor the issue number contains.
        let mut tokens: Vec<&str> = normalized
            .split_whitespace()
            .map(|token| token.trim_start_matches('#'))
            .filter(|token| !token.is_empty())
            .collect();
        if tokens.is_empty() && !normalized.is_empty() {
            tokens.push(normalized);
        }
        let patterns: Vec<String> = tokens.iter().map(|token| format!("%{token}%")).collect();
        // #7876: read the typed column filled at import (#7577), not the
        // archive `metadata_json`. A LEFT JOIN keeps the elected mapping the
        // same when its identity has no typed row.
        let cover = crate::issue_cover::typed_cover_sql("cv.cover_image_url");
        let mut query = format!(
            "SELECT i.id, i.thread_id, t.title, i.issue_number, i.status,
                mapping.cover_url
             FROM issues i
             JOIN threads t ON t.id=i.thread_id
             LEFT JOIN LATERAL (
                 SELECT
                     CASE WHEN m.status='confirmed' THEN {cover}
                     ELSE NULL END AS cover_url
                 FROM issue_external_identity_mappings m
                 JOIN external_identities x ON x.id=m.external_identity_id
                 LEFT JOIN comicvine_issues cv ON cv.external_identity_id=x.id
                 WHERE m.issue_id=i.id AND x.entity_type='issue'
                   AND m.status<>'rejected'
                   AND lower(x.provider) IN ('comicvine', 'comic_vine')
                 ORDER BY (m.status='confirmed') DESC, m.confidence DESC NULLS LAST,
                          m.updated_at DESC, m.id DESC
                 LIMIT 1
             ) mapping ON true
             WHERE t.user_id=$1"
        );
        let mut params_vec: Vec<&(dyn ToSql + Sync)> = vec![&user_id];
        for (index, pattern) in patterns.iter().enumerate() {
            let parameter = index + 2;
            query.push_str(&format!(
                " AND (t.title ILIKE ${parameter} OR i.issue_number ILIKE ${parameter})"
            ));
            params_vec.push(pattern);
        }
        query.push_str(" ORDER BY t.title ASC, i.position ASC, i.id ASC");
        query.push_str(" LIMIT $");
        query.push_str(&(params_vec.len() + 1).to_string());
        params_vec.push(&limit);

        let rows = conn
            .query(&query, &params_vec)
            .await
            .map_err(db::query_error)?;
        Ok(Json(
            rows.iter()
                .map(|row| CustomCBLIssueSearchResult {
                    issue_id: row.get(0),
                    thread_id: row.get(1),
                    series_name: row.get(2),
                    issue_number: row.get(3),
                    status: row.get(4),
                    cover_image_url: row.get(5),
                })
                .collect(),
        ))
    }

    match inner(state, user.id(), params).await {
        Ok(response) => response.into_response(),
        Err(error) => error.into_response(),
    }
}

const MAX_SEARCH_Q_LENGTH: usize = 200;
const MAX_SEARCH_LIMIT: i64 = 100;
const DEFAULT_SEARCH_LIMIT: i64 = 30;

/// Query params for custom CBL issue search. Parsed as raw strings so malformed
/// values can be rejected with the Python/FastAPI 422 contract at the handler boundary.
#[derive(Debug, Default, Deserialize)]
pub struct CustomCBLSearchParams {
    #[serde(default)]
    pub q: Option<String>,
    #[serde(default)]
    pub limit: Option<String>,
}

#[derive(Debug)]
enum SearchError {
    /// One or more `limit`/`q` values failed Python/FastAPI validation.
    ValidationItems(Vec<ValidationErrorItem>),
    Database(ApiError),
}

impl From<ApiError> for SearchError {
    fn from(error: ApiError) -> Self {
        Self::Database(error)
    }
}

impl IntoResponse for SearchError {
    fn into_response(self) -> Response {
        match self {
            SearchError::ValidationItems(items) => (
                StatusCode::UNPROCESSABLE_ENTITY,
                Json(ValidationErrorResponse { detail: items }),
            )
                .into_response(),
            SearchError::Database(error) => error.into_response(),
        }
    }
}

fn validation_string_too_long(field: &str, input: &str, max_length: usize) -> ValidationErrorItem {
    ValidationErrorItem {
        error_type: "string_too_long".to_string(),
        loc: vec!["query".to_string(), field.to_string()],
        msg: format!("String should have at most {max_length} characters"),
        input: serde_json::Value::String(input.to_string()),
        ctx: Some(serde_json::json!({"max_length": max_length})),
    }
}

fn validation_int_parsing(field: &str, input: &str) -> ValidationErrorItem {
    ValidationErrorItem {
        error_type: "int_parsing".to_string(),
        loc: vec!["query".to_string(), field.to_string()],
        msg: "Input should be a valid integer, unable to parse string as an integer".to_string(),
        input: serde_json::Value::String(input.to_string()),
        ctx: None,
    }
}

fn validation_greater_than_equal(field: &str, input: &str, ge: i64) -> ValidationErrorItem {
    ValidationErrorItem {
        error_type: "greater_than_equal".to_string(),
        loc: vec!["query".to_string(), field.to_string()],
        msg: format!("Input should be greater than or equal to {ge}"),
        input: serde_json::Value::String(input.to_string()),
        ctx: Some(serde_json::json!({"ge": ge})),
    }
}

fn validation_less_than_equal(field: &str, input: &str, le: i64) -> ValidationErrorItem {
    ValidationErrorItem {
        error_type: "less_than_equal".to_string(),
        loc: vec!["query".to_string(), field.to_string()],
        msg: format!("Input should be less than or equal to {le}"),
        input: serde_json::Value::String(input.to_string()),
        ctx: Some(serde_json::json!({"le": le})),
    }
}

fn parse_search_limit(
    raw: Option<&str>,
    validation_errors: &mut Vec<ValidationErrorItem>,
) -> Option<i64> {
    let Some(value) = raw else {
        return Some(DEFAULT_SEARCH_LIMIT);
    };
    match value.parse::<i64>() {
        Ok(parsed) => {
            if parsed < 1 {
                validation_errors.push(validation_greater_than_equal("limit", value, 1));
                None
            } else if parsed > MAX_SEARCH_LIMIT {
                validation_errors.push(validation_less_than_equal(
                    "limit",
                    value,
                    MAX_SEARCH_LIMIT,
                ));
                None
            } else {
                Some(parsed)
            }
        }
        Err(_) => {
            if !value.is_empty() && value.chars().all(|c| c.is_ascii_digit()) {
                // Python `Query(le=100)` reports values above the i64 range as less_than_equal.
                validation_errors.push(validation_less_than_equal(
                    "limit",
                    value,
                    MAX_SEARCH_LIMIT,
                ));
            } else {
                validation_errors.push(validation_int_parsing("limit", value));
            }
            None
        }
    }
}

#[allow(dead_code)]
async fn load_entries_conn(
    conn: &deadpool_postgres::Object,
    list_id: i32,
) -> Result<Vec<CustomCBLEntryResponse>, ApiError> {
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
        .map(|row| CustomCBLEntryResponse {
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

/// Export an owned custom Reading List as a portable .cbl XML document.
#[utoipa::path(
    get,
    path = "/api/v2/reading-lists/{list_id}/export",
    tag = "reading-lists",
    params(("list_id" = i32, Path, description = "Owned custom CBL identifier")),
    responses(
        (status = 200, description = "Portable .cbl XML document", content((String = "application/xml"))),
        (status = 401, description = "Not authenticated"),
        (status = 404, description = "Reading List not found"),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
pub async fn export_custom_cbl(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Path(list_id): Path<i32>,
) -> Result<Response, ApiError> {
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
            "SELECT name FROM custom_cbl_lists WHERE id=$1 AND user_id=$2",
            &[&list_id, &user.id()],
        )
        .await
        .map_err(db::query_error)?
        .ok_or_else(|| ApiError::NotFound("Reading List not found".to_string()))?;
    let name: String = row.get(0);
    let entries = load_list_entries_for_export(&tx, list_id).await?;
    tx.commit().await.map_err(db::query_error)?;

    let xml = export_custom_cbl_xml(&name, &entries);
    Response::builder()
        .status(StatusCode::OK)
        .header("Content-Type", "application/xml")
        .header(
            "Content-Disposition",
            format!("attachment; filename=\"custom-cbl-{}.cbl\"", list_id),
        )
        .body(axum::body::Body::from(xml))
        .map_err(|error| {
            tracing::debug!(
                error_kind = crate::error_kind(&error),
                "preserved underlying error before mapping"
            );
            ApiError::Internal("Custom CBL export response failed".into())
        })
}

/// Read the saved overlap decisions for a Reading List with their version token.
#[utoipa::path(
    get,
    path = "/api/v2/reading-lists/{list_id}/overlap-decisions",
    tag = "reading-lists",
    params(("list_id" = i32, Path, description = "Owned custom CBL identifier")),
    responses(
        (status = 200, description = "Saved overlap decisions and version token", body = OverlapDecisionSetResponse),
        (status = 401, description = "Not authenticated"),
        (status = 404, description = "Reading List not found"),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
pub async fn get_overlap_decisions(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Path(list_id): Path<i32>,
) -> Result<Json<OverlapDecisionSetResponse>, ApiError> {
    let mut conn = db::checkout(&state).await?;
    let tx = conn
        .build_transaction()
        .isolation_level(tokio_postgres::IsolationLevel::ReadCommitted)
        .start()
        .await
        .map_err(db::query_error)?;

    // Verify ownership and get version token
    let row = tx
        .query_opt(
            "SELECT overlap_decisions_updated_at::text FROM custom_cbl_lists
             WHERE id = $1 AND user_id = $2 FOR SHARE",
            &[&list_id, &user.id()],
        )
        .await
        .map_err(db::query_error)?
        .ok_or_else(|| ApiError::NotFound("Reading List not found".to_string()))?;
    let updated_at: String = row.get(0);

    let decisions = load_list_overlap_decisions(&tx, user.id(), list_id).await?;
    let candidates = load_thread_volume_candidates(&tx, user.id()).await?;

    tx.commit().await.map_err(db::query_error)?;

    Ok(Json(OverlapDecisionSetResponse {
        list_id,
        updated_at,
        decisions,
        candidate_volumes: candidates,
    }))
}

/// Save one overlap decision against the version token the client last read.
#[utoipa::path(
    put,
    path = "/api/v2/reading-lists/{list_id}/overlap-decisions",
    tag = "reading-lists",
    params(("list_id" = i32, Path, description = "Owned custom CBL identifier")),
    request_body = OverlapDecisionWrite,
    responses(
        (status = 200, description = "Updated overlap decisions and version token", body = OverlapDecisionSetResponse),
        (status = 401, description = "Not authenticated"),
        (status = 404, description = "Reading List not found"),
        (status = 409, description = "Stale version token"),
        (status = 422, description = "Unusable or cyclic choice"),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
pub async fn save_overlap_decision(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Path(list_id): Path<i32>,
    Json(request): Json<OverlapDecisionWrite>,
) -> Result<Json<OverlapDecisionSetResponse>, ApiError> {
    let mut conn = db::checkout(&state).await?;
    let tx = conn
        .build_transaction()
        .isolation_level(tokio_postgres::IsolationLevel::ReadCommitted)
        .start()
        .await
        .map_err(db::query_error)?;
    lock_reader(&tx, user.id()).await?;

    // Verify ownership and get current token
    let row = tx
        .query_opt(
            "SELECT overlap_decisions_updated_at::text FROM custom_cbl_lists
             WHERE id = $1 AND user_id = $2 FOR SHARE",
            &[&list_id, &user.id()],
        )
        .await
        .map_err(db::query_error)?
        .ok_or_else(|| ApiError::NotFound("Reading List not found".to_string()))?;
    let current_token: String = row.get(0);
    guard_version(&current_token, request.expected_updated_at.as_deref())?;

    // Validate volume keys
    let continuing_key = normalized_volume_key(&request.continuing_volume_id).ok_or_else(|| {
        ApiError::structured(
            StatusCode::UNPROCESSABLE_ENTITY,
            json!({
                "code": "reading_overlap_invalid_volume",
                "message": "An overlap decision must name two exact Comic Vine volumes"
            }),
        )
    })?;
    let waiting_key = normalized_volume_key(&request.waiting_volume_id).ok_or_else(|| {
        ApiError::structured(
            StatusCode::UNPROCESSABLE_ENTITY,
            json!({
                "code": "reading_overlap_invalid_volume",
                "message": "An overlap decision must name two exact Comic Vine volumes"
            }),
        )
    })?;

    if continuing_key == waiting_key {
        return Err(ApiError::structured(
            StatusCode::UNPROCESSABLE_ENTITY,
            json!({
                "code": "reading_overlap_same_volume",
                "message": "An overlap decision must name two distinct volumes"
            }),
        ));
    }

    // Resolve identity IDs
    let resolved =
        resolve_volume_identity_ids(&tx, &[continuing_key.clone(), waiting_key.clone()]).await?;
    let continuing_identity_id = resolved.get(&continuing_key).ok_or_else(|| {
        ApiError::structured(
            StatusCode::UNPROCESSABLE_ENTITY,
            json!({
                "code": "reading_overlap_unknown_volume",
                "message": "An overlap decision must name two known Comic Vine volumes"
            }),
        )
    })?;
    let waiting_identity_id = resolved.get(&waiting_key).ok_or_else(|| {
        ApiError::structured(
            StatusCode::UNPROCESSABLE_ENTITY,
            json!({
                "code": "reading_overlap_unknown_volume",
                "message": "An overlap decision must name two known Comic Vine volumes"
            }),
        )
    })?;

    // Load all decisions for projection validation
    let all_decisions = load_overlap_decisions(&tx, user.id()).await?;
    let mut projected: std::collections::HashMap<i32, Vec<(String, String)>> =
        std::collections::HashMap::new();
    for d in &all_decisions {
        projected
            .entry(d.list_id)
            .or_default()
            .push((d.continuing_volume_id.clone(), d.waiting_volume_id.clone()));
    }
    // Add the new decision, superseding opposite direction
    let list_decisions = projected.entry(list_id).or_default();
    list_decisions.retain(|(c, w)| {
        !((c == &continuing_key && w == &waiting_key)
            || (c == &waiting_key && w == &continuing_key))
    });
    list_decisions.push((continuing_key.clone(), waiting_key.clone()));

    validate_projection(&tx, &user, &projected).await?;

    // Upsert the decision
    let now = chrono::Utc::now();

    // Delete opposite direction
    tx.execute(
        "DELETE FROM custom_cbl_overlap_decisions
         WHERE list_id = $1 AND user_id = $2
           AND continuing_external_identity_id = $3
           AND waiting_external_identity_id = $4",
        &[
            &list_id,
            &user.id(),
            waiting_identity_id,
            continuing_identity_id,
        ],
    )
    .await
    .map_err(db::query_error)?;

    // Upsert
    let existing = tx
        .query_opt(
            "SELECT id FROM custom_cbl_overlap_decisions
             WHERE list_id = $1 AND user_id = $2
               AND continuing_external_identity_id = $3
               AND waiting_external_identity_id = $4",
            &[
                &list_id,
                &user.id(),
                continuing_identity_id,
                waiting_identity_id,
            ],
        )
        .await
        .map_err(db::query_error)?;

    if let Some(row) = existing {
        let id: i32 = row.get(0);
        tx.execute(
            "UPDATE custom_cbl_overlap_decisions SET updated_at = $2
             WHERE id = $1",
            &[&id, &now],
        )
        .await
        .map_err(db::query_error)?;
    } else {
        tx.execute(
            "INSERT INTO custom_cbl_overlap_decisions
             (user_id, list_id, continuing_external_identity_id, waiting_external_identity_id, created_at, updated_at)
             VALUES ($1,$2,$3,$4,$5,$5)",
            &[&user.id(), &list_id, continuing_identity_id, waiting_identity_id, &now],
        )
        .await
        .map_err(db::query_error)?;
    }

    // Advance version token
    let updated_row = tx
        .query_opt(
            "UPDATE custom_cbl_lists
             SET overlap_decisions_updated_at = $3,
                 updated_at = updated_at
             WHERE id = $1 AND user_id = $2
             RETURNING overlap_decisions_updated_at::text",
            &[&list_id, &user.id(), &now],
        )
        .await
        .map_err(db::query_error)?
        .ok_or_else(|| ApiError::NotFound("Reading List not found".to_string()))?;
    let advanced_token: String = updated_row.get(0);

    // Load decisions for response before committing
    let decisions = load_list_overlap_decisions(&tx, user.id(), list_id).await?;
    let candidates = load_thread_volume_candidates(&tx, user.id()).await?;

    tx.commit().await.map_err(db::query_error)?;

    Ok(Json(OverlapDecisionSetResponse {
        list_id,
        updated_at: advanced_token,
        decisions,
        candidate_volumes: candidates,
    }))
}

/// Remove one overlap decision against the version token the client last read.
#[utoipa::path(
    delete,
    path = "/api/v2/reading-lists/{list_id}/overlap-decisions/{decision_id}",
    tag = "reading-lists",
    params(
        ("list_id" = i32, Path, description = "Owned custom CBL identifier"),
        ("decision_id" = i32, Path, description = "Overlap decision identifier"),
        ("expected_updated_at" = Option<String>, Query, description = "Decision version token the client last read")
    ),
    responses(
        (status = 200, description = "Updated overlap decisions and version token", body = OverlapDecisionSetResponse),
        (status = 401, description = "Not authenticated"),
        (status = 404, description = "Reading List not found"),
        (status = 409, description = "Stale version token"),
        (status = 422, description = "Cycle conflict"),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
pub async fn delete_overlap_decision(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Path((list_id, decision_id)): Path<(i32, i32)>,
    Query(params): Query<DeleteOverlapParams>,
) -> Result<Json<OverlapDecisionSetResponse>, ApiError> {
    let mut conn = db::checkout(&state).await?;
    let tx = conn
        .build_transaction()
        .isolation_level(tokio_postgres::IsolationLevel::ReadCommitted)
        .start()
        .await
        .map_err(db::query_error)?;
    lock_reader(&tx, user.id()).await?;

    // Verify ownership and get current token
    let row = tx
        .query_opt(
            "SELECT overlap_decisions_updated_at::text FROM custom_cbl_lists
             WHERE id = $1 AND user_id = $2 FOR SHARE",
            &[&list_id, &user.id()],
        )
        .await
        .map_err(db::query_error)?
        .ok_or_else(|| ApiError::NotFound("Reading List not found".to_string()))?;
    let current_token: String = row.get(0);
    guard_version(&current_token, params.expected_updated_at.as_deref())?;

    // Verify decision exists and belongs to this list
    tx.query_opt(
        "SELECT id FROM custom_cbl_overlap_decisions
         WHERE id = $1 AND list_id = $2 AND user_id = $3",
        &[&decision_id, &list_id, &user.id()],
    )
    .await
    .map_err(db::query_error)?
    .ok_or_else(|| ApiError::NotFound(format!("Overlap decision {} not found", decision_id)))?;

    // Load all decisions for projection validation
    let all_decisions = load_overlap_decisions(&tx, user.id()).await?;
    let mut projected: std::collections::HashMap<i32, Vec<(String, String)>> =
        std::collections::HashMap::new();
    projected.entry(list_id).or_default();
    for d in &all_decisions {
        if d.id != decision_id {
            projected
                .entry(d.list_id)
                .or_default()
                .push((d.continuing_volume_id.clone(), d.waiting_volume_id.clone()));
        }
    }

    validate_projection(&tx, &user, &projected).await?;

    // Delete the decision
    tx.execute(
        "DELETE FROM custom_cbl_overlap_decisions WHERE id = $1",
        &[&decision_id],
    )
    .await
    .map_err(db::query_error)?;

    // Advance version token
    let now = chrono::Utc::now();
    let updated_row = tx
        .query_opt(
            "UPDATE custom_cbl_lists
             SET overlap_decisions_updated_at = $3,
                 updated_at = updated_at
             WHERE id = $1 AND user_id = $2
             RETURNING overlap_decisions_updated_at::text",
            &[&list_id, &user.id(), &now],
        )
        .await
        .map_err(db::query_error)?
        .ok_or_else(|| ApiError::NotFound("Reading List not found".to_string()))?;
    let advanced_token: String = updated_row.get(0);

    // Load decisions for response before committing
    let decisions = load_list_overlap_decisions(&tx, user.id(), list_id).await?;
    let candidates = load_thread_volume_candidates(&tx, user.id()).await?;

    tx.commit().await.map_err(db::query_error)?;

    Ok(Json(OverlapDecisionSetResponse {
        list_id,
        updated_at: advanced_token,
        decisions,
        candidate_volumes: candidates,
    }))
}

#[derive(Deserialize)]
pub struct DeleteOverlapParams {
    pub expected_updated_at: Option<String>,
}

// ========================================================================
// Schemas for the same-path native contract. Every surviving custom-CBL
// operation is published from its handler by `contract_routes` (#6760); the
// Reading Plan application was retired with Reading Plans (#6958), so this
// document carries schemas only.
// ========================================================================

/// Same-path native contract document for the custom CBL endpoints.
#[derive(utoipa::OpenApi)]
#[openapi(
    info(
        title = "ComicPile native Custom CBL API",
        version = "1.0.0",
        description = "Generated contract for operations served by the native Rust router at the original custom-CBL URLs."
    ),
    components(schemas(
        CustomCBLEntryIntent,
        CustomCBLEntryResponse,
        CustomCBLListItem,
        CustomCBLResponse,
        CustomCBLPredecessorChange,
        CustomCBLIssueSearchResult,
        CustomCBLWrite,
        OverlapDecisionItem,
        OverlapVolumeCandidate,
        OverlapDecisionSetResponse,
        OverlapDecisionWrite,
        crate::reading_list::ReadingListReader,
        crate::reading_list::ReadingListReaderEntry,
        crate::reading_list::ReadingListDependency,
        crate::reading_list::ReadingListBlockerExplanation,
    )),
    modifiers(&CustomCblSecurityAddon)
)]
pub(crate) struct CustomCblApi;

/// Mounts the five surviving custom-CBL operations from their annotated
/// handlers, so the served route and the published contract are one
/// declaration (#6760).
pub(crate) fn contract_routes() -> utoipa_axum::router::OpenApiRouter<Arc<AppState>> {
    utoipa_axum::router::OpenApiRouter::new()
        .routes(utoipa_axum::routes!(search_custom_cbl_issues))
        .routes(utoipa_axum::routes!(export_custom_cbl))
        .routes(utoipa_axum::routes!(
            get_overlap_decisions,
            save_overlap_decision
        ))
        .routes(utoipa_axum::routes!(delete_overlap_decision))
}

struct CustomCblSecurityAddon;

impl utoipa::Modify for CustomCblSecurityAddon {
    fn modify(&self, openapi: &mut utoipa::openapi::OpenApi) {
        if let Some(components) = openapi.components.as_mut() {
            components.add_security_scheme(
                "HTTPBearer",
                utoipa::openapi::security::SecurityScheme::Http(
                    utoipa::openapi::security::Http::new(
                        utoipa::openapi::security::HttpAuthScheme::Bearer,
                    ),
                ),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn surviving_operations_are_registered_from_their_handlers() {
        let doc = serde_json::to_value(contract_routes().into_openapi()).expect("contract json");
        let mut found = Vec::new();
        for (path, item) in doc["paths"].as_object().expect("paths") {
            for (method, op) in item.as_object().expect("path item") {
                assert_eq!(
                    op["security"],
                    json!([{"HTTPBearer": []}]),
                    "{method} {path}"
                );
                found.push(format!(
                    "{} {path} {}",
                    method.to_uppercase(),
                    op["operationId"]
                ));
            }
        }
        found.sort();
        let lists = "/api/v2/reading-lists";
        assert_eq!(
            found,
            [
                format!("DELETE {lists}/{{list_id}}/overlap-decisions/{{decision_id}} \"delete_overlap_decision\""),
                format!("GET {lists}/issue-candidates \"search_custom_cbl_issues\""),
                format!("GET {lists}/{{list_id}}/export \"export_custom_cbl\""),
                format!("GET {lists}/{{list_id}}/overlap-decisions \"get_overlap_decisions\""),
                format!("PUT {lists}/{{list_id}}/overlap-decisions \"save_overlap_decision\""),
            ]
        );
    }

    #[test]
    fn normalized_volume_key_accepts_comicvine_ids() {
        assert_eq!(
            normalized_volume_key("comicvine:12345"),
            Some("comicvine:12345".to_string())
        );
        assert_eq!(
            normalized_volume_key("comicvine:4050-12345"),
            Some("comicvine:12345".to_string())
        );
        assert_eq!(
            normalized_volume_key("comicvine:0"),
            Some("comicvine:0".to_string())
        );
        assert_eq!(
            normalized_volume_key("comicvine:abc"),
            Some("comicvine:abc".to_string())
        );
        assert_eq!(
            normalized_volume_key("comicvine:my-vol_1.2"),
            Some("comicvine:my-vol_1.2".to_string())
        );
        assert_eq!(normalized_volume_key("marvel:12345"), None);
        assert_eq!(normalized_volume_key("comicvine:"), None);
        assert_eq!(normalized_volume_key("comicvine: bad"), None);
        assert_eq!(normalized_volume_key(""), None);
    }

    #[test]
    fn validate_name_rejects_empty_and_long() {
        assert!(validate_name("").is_err());
        assert!(validate_name("   ").is_err());
        assert!(validate_name(&"a".repeat(201)).is_err());
        assert_eq!(validate_name(" Valid Name ").unwrap(), "Valid Name");
    }
}
