//! Canonical continuity-plan reader.
//!
//! A linked custom Reading List is the sole authority for effective Reading List order.
//! Historic plan membership and provenance are never projected as authority.
//! Reads share the exact Rust Reading List evaluation used by Roll and Queue.
//!
//! Plans that never had an authoritative Reading List open as editable legacy
//! plans, including after issues are authored into them. A plan whose owned
//! List link was removed still requires explicit owner recovery.

use crate::{auth::AuthenticatedUser, db, reading_list, ApiError, AppState};
use axum::{
    extract::{Path, State},
    Json,
};
use serde::Serialize;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct PlanReaderBlocker {
    pub issue_id: i32,
    pub thread_id: i32,
    pub thread_title: String,
    pub issue_number: String,
    pub explanation: String,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct PlanReaderIssue {
    pub occurrence_id: String,
    pub issue_id: i32,
    pub lane_id: String,
    pub display_position: i32,
    pub issue_number: String,
    pub thread_id: i32,
    pub thread_title: String,
    pub status: String,
    pub is_checkpoint: bool,
    pub availability: String,
    pub blockers: Vec<PlanReaderBlocker>,
    pub source_paths: Vec<String>,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct PlanReaderLane {
    pub id: String,
    pub name: String,
    pub order: i32,
    pub issues: Vec<PlanReaderIssue>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct PlanReaderProgress {
    pub total_issues: usize,
    pub read_issues: usize,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct PlanReaderSource {
    pub id: i32,
    pub raw_source_path: String,
    pub display_name: Option<String>,
    pub repository: Option<String>,
    pub source_path: Option<String>,
    pub revision_sha: Option<String>,
    pub content_hash: Option<String>,
    pub adopted_at: Option<String>,
    pub recorded_at: String,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct PlanReleaseSourceStatus {
    pub source_id: i32,
    pub thread_id: i32,
    pub external_identity_id: i32,
    pub provider_volume_id: String,
    pub provider_title: Option<String>,
    pub provider_publisher: Option<String>,
    pub provider_start_year: Option<i32>,
    pub provider_issue_count: Option<i32>,
    pub enabled: bool,
    pub last_synced_at: Option<String>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct PlanReleaseCandidate {
    pub thread_id: i32,
    pub thread_title: String,
    pub mapping_state: String,
    pub external_identity_id: Option<i32>,
    pub provider_volume_id: Option<String>,
    pub provider_title: Option<String>,
    pub provider_publisher: Option<String>,
    pub provider_start_year: Option<i32>,
    pub provider_issue_count: Option<i32>,
    pub mapping_status: Option<String>,
    pub enableable: bool,
    pub followed: bool,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct PlanReaderResponse {
    /// The single authoritative Reading List this Plan follows; `null` for a
    /// Plan that never had one and stays editable in the Plan editor.
    pub reading_list_id: Option<i32>,
    pub plan_id: i32,
    pub name: String,
    pub ordering_mode: String,
    pub progress: PlanReaderProgress,
    pub available_now: Vec<PlanReaderIssue>,
    pub blocked_next: Vec<PlanReaderIssue>,
    pub lanes: Vec<PlanReaderLane>,
    pub sources: Vec<PlanReaderSource>,
    pub release_sources: Vec<PlanReleaseSourceStatus>,
    pub release_candidates: Vec<PlanReleaseCandidate>,
}

fn str_meta(meta: &Value, key: &str) -> Option<String> {
    meta.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}
fn number_meta(meta: &Value, keys: &[&str]) -> Option<i32> {
    keys.iter()
        .find_map(|key| {
            meta.get(*key).and_then(|value| {
                value
                    .as_i64()
                    .or_else(|| value.as_str().and_then(|s| s.trim().parse().ok()))
            })
        })
        .and_then(|number| i32::try_from(number).ok())
}
fn display_meta(meta: &Value) -> (Option<String>, Option<String>, Option<i32>, Option<i32>) {
    let title = str_meta(meta, "name").or_else(|| str_meta(meta, "title"));
    let publisher = str_meta(meta, "publisher")
        .or_else(|| meta.get("publisher").and_then(|p| str_meta(p, "name")));
    let year = number_meta(meta, &["start_year"]);
    let count = number_meta(meta, &["count_of_issues", "issue_count"]);
    (title, publisher, year, count)
}
fn parse_meta(raw: &str) -> Value {
    serde_json::from_str(raw).unwrap_or(Value::Null)
}

/// Normalize an issue number for display when CBL source data stored a raw label
/// (e.g. "Alpha flight annual 1") instead of a parsed issue number. Strips an
/// embedded series title prefix and normalizes annual/special tokens so the
/// reader shows "Annual 1" rather than echoing the raw label.
pub(crate) fn normalize_issue_number_display(raw: &str, series_title: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return trimmed.to_string();
    }

    let raw_tokens: Vec<&str> = trimmed.split_whitespace().collect();
    let series_tokens: Vec<&str> = series_title.split_whitespace().collect();
    let mut candidate = trimmed.to_string();
    if !series_tokens.is_empty() && raw_tokens.len() >= series_tokens.len() {
        let prefix_matches = raw_tokens[..series_tokens.len()]
            .iter()
            .zip(series_tokens.iter())
            .all(|(raw_token, series_token)| {
                raw_token.to_lowercase() == series_token.to_lowercase()
            });
        if prefix_matches {
            candidate = raw_tokens[series_tokens.len()..].join(" ");
        }
    }

    if candidate.trim().is_empty() {
        return trimmed.to_string();
    }

    // Normalize "annual 1", "annual #1", "special 1" etc. to title case.
    let collapsed = candidate.split_whitespace().collect::<Vec<_>>().join(" ");
    let lower = collapsed.to_lowercase();
    for prefix in ["annual", "special", "one-shot", "one shot"] {
        if lower == prefix {
            return capitalize_first(&collapsed);
        }
        let rest = lower.strip_prefix(prefix).unwrap_or("");
        if !rest.is_empty() {
            let rest_trimmed = rest.trim_start_matches([' ', '#', '-', ':']).trim();
            if !rest_trimmed.is_empty()
                && rest_trimmed
                    .chars()
                    .all(|c| c.is_ascii_digit() || c == '.' || c.is_ascii_alphabetic())
            {
                return format!("{} {}", capitalize_first(prefix), rest_trimmed);
            }
        }
    }

    collapsed
}

fn capitalize_first(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        None => String::new(),
        Some(c) => c.to_uppercase().collect::<String>() + chars.as_str(),
    }
}

/// GET /api/v2/continuity-plans/{plan_id}/reader
pub async fn read(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Path(plan_id): Path<i32>,
) -> Result<Json<PlanReaderResponse>, ApiError> {
    let conn = db::checkout(&state).await?;
    let plan = conn
        .query_opt(
            "SELECT p.name, p.ordering_mode, p.lanes_json::text, p.nodes_json::text
             FROM continuity_plans p WHERE p.id=$1 AND p.user_id=$2",
            &[&plan_id, &user.id()],
        )
        .await
        .map_err(db::query_error)?
        .ok_or_else(|| ApiError::NotFound("Reading Plan not found".to_string()))?;
    let plan_name: String = plan.get(0);
    let plan_ordering_mode: String = plan.get(1);
    let plan_lanes_json: String = plan.get(2);
    let plan_nodes_json: String = plan.get(3);

    let source_rows = conn
        .query(
            "SELECT s.id,s.raw_source_path,s.repository,s.source_path,s.revision_sha,
                s.content_hash,s.adopted_at::text,s.recorded_at::text,
                s.custom_cbl_list_id,l.name
         FROM reading_plan_sources s
         LEFT JOIN custom_cbl_lists l ON l.id=s.custom_cbl_list_id AND l.user_id=$2
         WHERE s.plan_id=$1 ORDER BY s.id",
            &[&plan_id, &user.id()],
        )
        .await
        .map_err(db::query_error)?;
    let mut source_list_ids = BTreeSet::new();
    // An owned Reading List is recorded as `custom-cbl:<id>`. When that List is
    // deleted the FK sets custom_cbl_list_id to NULL but the raw path survives,
    // so this marker distinguishes a plan that once had an authority (recovery)
    // from an authored plan that never had one (editable legacy mode).
    let mut had_authoritative_list_source = false;
    let mut sources = Vec::new();
    for row in source_rows {
        let raw_source_path: String = row.get(1);
        let link: Option<i32> = row.get(8);
        if raw_source_path.starts_with("custom-cbl:") || link.is_some() {
            had_authoritative_list_source = true;
        }
        let resolved: Option<String> = row.get(9);
        if let (Some(id), Some(_)) = (link, resolved.as_ref()) {
            source_list_ids.insert(id);
        }
        sources.push(PlanReaderSource {
            id: row.get(0),
            raw_source_path,
            repository: row.get(2),
            source_path: row.get(3),
            revision_sha: row.get(4),
            content_hash: row.get(5),
            adopted_at: row.get(6),
            recorded_at: row.get(7),
            display_name: resolved,
        });
    }
    let mut source_ids = source_list_ids.iter().copied();
    let (Some(list_id), None) = (source_ids.next(), source_ids.next()) else {
        if !source_list_ids.is_empty() {
            return Err(ApiError::Conflict(
                "Ambiguous Reading List association. No Plan membership was changed.".to_string(),
            ));
        }
        if had_authoritative_list_source {
            return Err(ApiError::Conflict(
                "Reading Plan has no linked authoritative Reading List. Open recovery to relink."
                    .to_string(),
            ));
        }

        // This plan never recorded an owned Reading List. It is authored state,
        // so keep it open and editable even after issues are saved into it.
        // Retained membership is shown as a reference with no hard blockers:
        // only a real Reading List drives availability in Reading List.
        let retained = conn
            .query(
                "SELECT r.occurrence_id, r.issue_id, r.lane_id, r.display_position,
                        r.is_checkpoint, COALESCE(i.issue_number::text, '#' || r.issue_id::text),
                        COALESCE(i.status::text, 'unread'), COALESCE(t.id, 0),
                        COALESCE(t.title, 'Unknown series')
                 FROM reading_plan_issues r
                 LEFT JOIN issues i ON i.id = r.issue_id
                 LEFT JOIN threads t ON t.id = i.thread_id AND t.user_id = $2
                 WHERE r.plan_id = $1
                 ORDER BY r.lane_id, r.display_position, r.occurrence_id",
                &[&plan_id, &user.id()],
            )
            .await
            .map_err(db::query_error)?;
        let steps = if retained.is_empty() {
            legacy_steps_from_nodes(&conn, user.id(), &plan_nodes_json).await?
        } else {
            legacy_steps_from_retained(&conn, plan_id, &retained).await?
        };
        let total_issues = steps.len();
        let read_issues = steps.iter().filter(|step| step.status == "read").count();
        let mut by_lane: BTreeMap<String, Vec<PlanReaderIssue>> = BTreeMap::new();
        for step in steps {
            by_lane.entry(step.lane_id.clone()).or_default().push(step);
        }
        let mut lane_meta: Vec<(String, String, i32)> =
            serde_json::from_str::<Vec<serde_json::Value>>(&plan_lanes_json)
                .unwrap_or_default()
                .iter()
                .filter_map(|value| {
                    Some((
                        value.get("id")?.as_str()?.to_string(),
                        value
                            .get("name")
                            .and_then(|name| name.as_str())
                            .unwrap_or_default()
                            .to_string(),
                        i32::try_from(
                            value
                                .get("order")
                                .and_then(|order| order.as_i64())
                                .unwrap_or(0),
                        )
                        .unwrap_or(0),
                    ))
                })
                .collect();
        lane_meta.sort_by_key(|(_, _, order)| *order);
        let mut lanes = Vec::new();
        for (id, name, order) in lane_meta {
            if let Some(issues) = by_lane.remove(&id) {
                lanes.push(PlanReaderLane {
                    id,
                    name,
                    order,
                    issues,
                });
            }
        }
        for (id, issues) in by_lane {
            lanes.push(PlanReaderLane {
                id: id.clone(),
                name: id,
                order: i32::MAX,
                issues,
            });
        }

        drop(conn);
        return Ok(Json(PlanReaderResponse {
            reading_list_id: None,
            plan_id,
            name: plan_name,
            ordering_mode: plan_ordering_mode,
            progress: PlanReaderProgress {
                total_issues,
                read_issues,
            },
            available_now: Vec::new(),
            blocked_next: Vec::new(),
            lanes,
            sources,
            release_sources: Vec::new(),
            release_candidates: Vec::new(),
        }));
    };
    drop(conn);

    // The list reader is the actual authoritative Reading List read evaluator.
    // Never run an independent projection that can diverge from Roll/Queue.
    let mut list = reading_list::read_reading_list(State(state.clone()), user, Path(list_id))
        .await?
        .0;
    // #6126: a pre-#5523 CBL adoption could commit `nodes_json` while the
    // linked authoritative Reading List stayed empty, so the list reader
    // returned 0 issues even though the Plan still named the adopted issues.
    // Reconstruct the missing list entries from that retained projection once.
    if list.entries.is_empty()
        && repair_empty_linked_list_from_nodes(
            &state,
            user,
            plan_id,
            list_id,
            &plan_lanes_json,
            &plan_nodes_json,
        )
        .await?
    {
        list = reading_list::read_reading_list(State(state.clone()), user, Path(list_id))
            .await?
            .0;
    }
    let path = format!("custom-cbl:{list_id}");
    let mut steps = Vec::new();
    for entry in list.entries {
        let blockers = entry
            .explanation
            .as_ref()
            .map_or_else(Vec::new, |explanation| {
                explanation
                    .blocking_dependencies
                    .iter()
                    .filter_map(|dep| {
                        dep.issue_id.map(|issue_id| PlanReaderBlocker {
                            issue_id,
                            thread_id: dep.thread_id,
                            thread_title: dep.thread_title.clone(),
                            issue_number: normalize_issue_number_display(
                                &dep.issue_number,
                                &dep.thread_title,
                            ),
                            explanation: dep.label.clone(),
                        })
                    })
                    .collect()
            });
        steps.push(PlanReaderIssue {
            occurrence_id: format!("reading-list:{list_id}:{}", entry.issue_id),
            issue_id: entry.issue_id,
            lane_id: "reading-list".to_string(),
            display_position: entry.position,
            issue_number: normalize_issue_number_display(&entry.issue_number, &entry.series_name),
            thread_id: entry.thread_id,
            thread_title: entry.series_name,
            status: entry.status,
            is_checkpoint: entry.is_checkpoint,
            availability: entry.availability,
            blockers,
            source_paths: vec![path.clone()],
        });
    }

    let conn = db::checkout(&state).await?;
    let follow_rows = conn
        .query(
            "SELECT r.id,r.thread_id,r.external_identity_id,e.external_id,
                e.metadata_json::text,r.enabled,r.last_synced_at::text
         FROM reading_plan_release_sources r
         JOIN external_identities e ON e.id=r.external_identity_id
         WHERE r.plan_id=$1 ORDER BY r.created_at,r.id",
            &[&plan_id],
        )
        .await
        .map_err(db::query_error)?;
    let mut release_sources = Vec::new();
    for row in follow_rows {
        let raw: String = row.get(4);
        let (title, publisher, year, count) = display_meta(&parse_meta(&raw));
        release_sources.push(PlanReleaseSourceStatus {
            source_id: row.get(0),
            thread_id: row.get(1),
            external_identity_id: row.get(2),
            provider_volume_id: row.get(3),
            provider_title: title,
            provider_publisher: publisher,
            provider_start_year: year,
            provider_issue_count: count,
            enabled: row.get(5),
            last_synced_at: row.get(6),
        });
    }
    let candidate_rows = conn
        .query(
            "WITH plan_threads AS (
             SELECT DISTINCT i.thread_id
             FROM reading_plan_issues r JOIN issues i ON i.id=r.issue_id
             WHERE r.plan_id=$1
             UNION
             SELECT (n->>'ref_id')::int FROM continuity_plans p
             CROSS JOIN LATERAL jsonb_array_elements(p.nodes_json::jsonb) n
             WHERE p.id=$1 AND p.user_id=$2 AND n->>'node_type'='thread'
         )
         SELECT t.id,t.title,m.status,e.id,e.external_id,e.metadata_json::text,
                EXISTS(SELECT 1 FROM reading_plan_release_sources r
                       WHERE r.plan_id=$1 AND r.thread_id=t.id
                         AND r.external_identity_id=e.id)
         FROM plan_threads pt
         JOIN threads t ON t.id=pt.thread_id AND t.user_id=$2
         LEFT JOIN thread_external_series_mappings m ON m.thread_id=t.id
             AND m.status != 'rejected'
         LEFT JOIN external_identities e ON e.id=m.external_identity_id
             AND e.provider='comicvine' AND e.entity_type='series'
         WHERE m.id IS NULL OR e.id IS NOT NULL
         ORDER BY t.id,m.id",
            &[&plan_id, &user.id()],
        )
        .await
        .map_err(db::query_error)?;
    let mut candidates = Vec::new();
    let confirmed_threads: BTreeSet<i32> = candidate_rows
        .iter()
        .filter(|row| row.get::<_, Option<String>>(2).as_deref() == Some("confirmed"))
        .map(|row| row.get(0))
        .collect();
    for row in candidate_rows {
        let thread_id: i32 = row.get(0);
        let title: String = row.get(1);
        let status: Option<String> = row.get(2);
        let identity: Option<i32> = row.get(3);
        let external: Option<String> = row.get(4);
        let metadata: Option<String> = row.get(5);
        let followed: bool = row.get(6);
        if confirmed_threads.contains(&thread_id) && status.as_deref() != Some("confirmed") {
            continue;
        }
        if followed && status.as_deref() == Some("confirmed") {
            continue;
        }
        let (provider_title, provider_publisher, provider_start_year, provider_issue_count) =
            display_meta(&parse_meta(metadata.as_deref().unwrap_or("null")));
        let mapping_state = if status.as_deref() == Some("confirmed") {
            "confirmed"
        } else if status.is_none() {
            "unmapped"
        } else {
            "ambiguous"
        };
        candidates.push(PlanReleaseCandidate {
            thread_id,
            thread_title: title,
            mapping_state: mapping_state.to_string(),
            external_identity_id: identity,
            provider_volume_id: external,
            provider_title,
            provider_publisher,
            provider_start_year,
            provider_issue_count,
            mapping_status: status,
            enableable: mapping_state == "confirmed" && !followed,
            followed,
        });
    }

    let progress = PlanReaderProgress {
        total_issues: steps.len(),
        read_issues: steps.iter().filter(|step| step.status == "read").count(),
    };
    let available_now = steps
        .iter()
        .filter(|step| step.availability == "available")
        .cloned()
        .collect();
    let blocked_next = steps
        .iter()
        .filter(|step| step.availability == "blocked")
        .cloned()
        .collect();
    Ok(Json(PlanReaderResponse {
        reading_list_id: Some(list_id),
        plan_id,
        name: plan_name,
        // The order mode is the plan's explicit saved intent, also shown by the
        // plans index and the planner editor. Deriving it from the linked List's
        // mode here silently downgraded a saved `strict_sequential` plan to
        // `informational` whenever the List was loose or stale (#4724). The
        // List remains the sole authority for the *effective* execution
        // (availability, blockers and explanations come from the shared Rust
        // Reading List evaluator above), not for this display field.
        ordering_mode: plan_ordering_mode,
        progress,
        available_now,
        blocked_next,
        lanes: vec![PlanReaderLane {
            id: "reading-list".to_string(),
            name: "Reading order".to_string(),
            order: 0,
            issues: steps,
        }],
        sources,
        release_sources,
        release_candidates: candidates,
    }))
}

#[rustfmt::skip]
async fn legacy_steps_from_nodes(conn: &tokio_postgres::Client, user_id: i32, plan_nodes_json: &str) -> Result<Vec<PlanReaderIssue>, ApiError> {
    // #6126: project legacy nodes_json when reading_plan_issues rows are missing.
    let issue_nodes: Vec<(String, i32, String, i32, bool, Vec<String>)> = serde_json::from_str::<Vec<Value>>(plan_nodes_json).unwrap_or_default().iter()
        .filter(|n| n.get("node_type").and_then(Value::as_str) == Some("issue"))
        .filter_map(|n| {
            let issue_id = i32::try_from(n.get("ref_id")?.as_i64()?).ok().filter(|id| *id > 0)?;
            Some((n.get("id").and_then(Value::as_str).unwrap_or_default().to_string(), issue_id, n.get("lane_id").and_then(Value::as_str).unwrap_or("default").to_string(), n.get("position").and_then(Value::as_i64).and_then(|v| i32::try_from(v).ok()).unwrap_or(0), n.get("is_checkpoint").and_then(Value::as_bool).unwrap_or(false), n.get("source_paths").and_then(Value::as_array).map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect()).unwrap_or_default()))
        }).collect();
    if issue_nodes.is_empty() { return Ok(Vec::new()); }
    let issue_ids: Vec<i32> = issue_nodes.iter().map(|(_, id, _, _, _, _)| *id).collect();
    let rows = conn.query("SELECT i.id, COALESCE(i.issue_number::text, '#' || i.id::text), COALESCE(i.status::text, 'unread'), COALESCE(t.id, 0), COALESCE(t.title, 'Unknown series') FROM issues i LEFT JOIN threads t ON t.id=i.thread_id AND t.user_id=$2 WHERE i.id = ANY($1::int[])", &[&issue_ids, &user_id]).await.map_err(db::query_error)?;
    let mut by_id: BTreeMap<i32, (String, String, i32, String)> = BTreeMap::new();
    for row in &rows { by_id.insert(row.get(0), (row.get(1), row.get(2), row.get(3), row.get(4))); }
    let mut steps: Vec<PlanReaderIssue> = issue_nodes.into_iter().map(|(occurrence, issue_id, lane_id, display_position, is_checkpoint, paths)| {
        let (raw_issue_number, status, thread_id, thread_title) = by_id.get(&issue_id).cloned().unwrap_or_else(|| (format!("#{issue_id}"), "unread".to_string(), 0, "Unknown series".to_string()));
        PlanReaderIssue { occurrence_id: occurrence, issue_id, lane_id, display_position, issue_number: normalize_issue_number_display(&raw_issue_number, &thread_title), thread_id, thread_title, status: status.clone(), is_checkpoint, availability: if status == "read" { "read" } else { "later" }.to_string(), blockers: Vec::new(), source_paths: paths }
    }).collect();
    steps.sort_by(|a, b| a.lane_id.cmp(&b.lane_id).then(a.display_position.cmp(&b.display_position)).then(a.occurrence_id.cmp(&b.occurrence_id)));
    Ok(steps)
}

#[rustfmt::skip]
async fn legacy_steps_from_retained(conn: &tokio_postgres::Client, plan_id: i32, retained: &[tokio_postgres::Row]) -> Result<Vec<PlanReaderIssue>, ApiError> {
    let placements = conn.query("SELECT sp.occurrence_id, s.raw_source_path FROM reading_plan_source_placements sp JOIN reading_plan_sources s ON s.id = sp.plan_source_id WHERE sp.plan_id = $1 ORDER BY sp.occurrence_id, sp.source_position NULLS LAST, s.id", &[&plan_id]).await.map_err(db::query_error)?;
    let mut source_paths: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for row in &placements { source_paths.entry(row.get(0)).or_default().push(row.get(1)); }
    Ok(retained.iter().map(|row| {
        let (occurrence, status, thread_title, raw_issue_number): (String, String, String, String) = (row.get(0), row.get(6), row.get(8), row.get(5));
        PlanReaderIssue { occurrence_id: occurrence.clone(), issue_id: row.get(1), lane_id: row.get(2), display_position: row.get(3), issue_number: normalize_issue_number_display(&raw_issue_number, &thread_title), thread_id: row.get(7), thread_title, status: status.clone(), is_checkpoint: row.get(4), availability: if status == "read" { "read" } else { "later" }.to_string(), blockers: Vec::new(), source_paths: source_paths.get(&occurrence).cloned().unwrap_or_default() }
    }).collect())
}

struct RepairIssueNode {
    issue_id: i32,
    lane_id: String,
    position: i32,
    is_checkpoint: bool,
    input_order: usize,
}

/// Issue nodes retained in a legacy Plan snapshot, in the order the Plan
/// displays them. Duplicate issue ids keep the first occurrence because a
/// Reading List may contain each issue only once.
fn repair_issue_nodes(plan_lanes_json: &str, plan_nodes_json: &str) -> Vec<RepairIssueNode> {
    let lane_orders: BTreeMap<String, i32> = serde_json::from_str::<Vec<Value>>(plan_lanes_json)
        .unwrap_or_default()
        .iter()
        .filter_map(|lane| {
            Some((
                lane.get("id")?.as_str()?.to_string(),
                i32::try_from(lane.get("order").and_then(Value::as_i64)?).ok()?,
            ))
        })
        .collect();
    let mut nodes: Vec<RepairIssueNode> = serde_json::from_str::<Vec<Value>>(plan_nodes_json)
        .unwrap_or_default()
        .into_iter()
        .enumerate()
        .filter_map(|(input_order, node)| {
            if node.get("node_type").and_then(Value::as_str) != Some("issue") {
                return None;
            }
            let issue_id = i32::try_from(node.get("ref_id")?.as_i64()?)
                .ok()
                .filter(|id| *id > 0)?;
            Some(RepairIssueNode {
                issue_id,
                lane_id: node
                    .get("lane_id")
                    .and_then(Value::as_str)
                    .unwrap_or("default")
                    .to_string(),
                position: node
                    .get("position")
                    .and_then(Value::as_i64)
                    .and_then(|value| i32::try_from(value).ok())
                    .unwrap_or(0),
                is_checkpoint: node
                    .get("is_checkpoint")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                input_order,
            })
        })
        .collect();
    nodes.sort_by(|a, b| {
        lane_orders
            .get(&a.lane_id)
            .copied()
            .unwrap_or(i32::MAX)
            .cmp(&lane_orders.get(&b.lane_id).copied().unwrap_or(i32::MAX))
            .then(a.position.cmp(&b.position))
            .then(a.input_order.cmp(&b.input_order))
    });
    let mut seen = BTreeSet::new();
    nodes.retain(|node| seen.insert(node.issue_id));
    nodes
}

/// #6126: repair a linked authoritative Reading List that has no entries while
/// the compatibility Plan still retains issue nodes.
///
/// The repair only fills an empty list. It never replaces, reorders or deletes
/// an existing entry. A canonical source link that records an explicit
/// "no adopted issues" decision is the owner's current authority, so its empty
/// list is left alone; only the pre-#4022 state, where no such decision exists,
/// is reconstructed. All writes happen in one transaction under the same
/// reader and Plan locks adoption uses, and the normalized Plan membership is
/// rebuilt from the same snapshot so detail, membership and reader agree.
async fn repair_empty_linked_list_from_nodes(
    state: &Arc<AppState>,
    user: AuthenticatedUser,
    plan_id: i32,
    list_id: i32,
    plan_lanes_json: &str,
    plan_nodes_json: &str,
) -> Result<bool, ApiError> {
    let nodes = repair_issue_nodes(plan_lanes_json, plan_nodes_json);
    if nodes.is_empty() {
        return Ok(false);
    }

    let mut conn = db::checkout(state).await?;
    let tx = conn
        .build_transaction()
        .start()
        .await
        .map_err(db::query_error)?;

    // Same lock adoption takes, so a concurrent commit cannot interleave with
    // this reconstruction. Plan precedes list, matching adoption's order.
    tx.execute(
        "SELECT 1 FROM users WHERE id = $1 FOR UPDATE",
        &[&user.id()],
    )
    .await
    .map_err(db::query_error)?;
    let plan = tx
        .query_opt(
            "SELECT id FROM continuity_plans WHERE id = $1 AND user_id = $2 FOR UPDATE",
            &[&plan_id, &user.id()],
        )
        .await
        .map_err(db::query_error)?;
    let list = tx
        .query_opt(
            "SELECT id FROM custom_cbl_lists WHERE id = $1 AND user_id = $2 FOR UPDATE",
            &[&list_id, &user.id()],
        )
        .await
        .map_err(db::query_error)?;
    if plan.is_none() || list.is_none() {
        tx.rollback().await.map_err(db::query_error)?;
        return Ok(false);
    }

    let has_entries: bool = tx
        .query_one(
            "SELECT EXISTS(SELECT 1 FROM custom_cbl_entries WHERE list_id = $1)",
            &[&list_id],
        )
        .await
        .map_err(db::query_error)?
        .get(0);
    if has_entries {
        tx.rollback().await.map_err(db::query_error)?;
        return Ok(false);
    }

    // #4022 records the committed adoption decision on the canonical source
    // link. An explicit empty `adopted_issue_ids` means the owner excluded
    // every source issue, so the empty list is intentional, not a lost
    // pre-#5523 projection. A missing link or NULL selections is the legacy
    // state this repair exists for.
    let explicitly_empty: bool = tx
        .query_opt(
            "SELECT COALESCE(selections_json -> 'adopted_issue_ids' = '[]'::jsonb, false)
             FROM custom_cbl_source_links
             WHERE user_id = $1 AND custom_cbl_list_id = $2",
            &[&user.id(), &list_id],
        )
        .await
        .map_err(db::query_error)?
        .is_some_and(|row| row.get(0));
    if explicitly_empty {
        tx.rollback().await.map_err(db::query_error)?;
        return Ok(false);
    }

    let issue_ids: Vec<i32> = nodes.iter().map(|node| node.issue_id).collect();
    let owned_rows = tx
        .query(
            "SELECT i.id FROM issues i
             JOIN threads t ON t.id = i.thread_id
             WHERE t.user_id = $1 AND i.id = ANY($2::int[])",
            &[&user.id(), &issue_ids],
        )
        .await
        .map_err(db::query_error)?;
    let owned: BTreeSet<i32> = owned_rows.iter().map(|row| row.get(0)).collect();
    let nodes: Vec<RepairIssueNode> = nodes
        .into_iter()
        .filter(|node| owned.contains(&node.issue_id))
        .collect();
    if nodes.is_empty() {
        tx.rollback().await.map_err(db::query_error)?;
        return Ok(false);
    }

    let issue_ids: Vec<i32> = nodes.iter().map(|node| node.issue_id).collect();
    let checkpoints: Vec<bool> = nodes.iter().map(|node| node.is_checkpoint).collect();
    tx.execute(
        r#"
        INSERT INTO custom_cbl_entries
          (list_id, issue_id, position, created_at, is_checkpoint,
           checkpoint_target_issue_ids, gate, skipped)
        SELECT $1, ids.issue_id, (ids.ord - 1)::int, NOW(), ids.is_checkpoint,
               '[]'::json, 'none', false
        FROM unnest($2::int[], $3::boolean[]) WITH ORDINALITY
             AS ids(issue_id, is_checkpoint, ord)
        ON CONFLICT DO NOTHING
        "#,
        &[&list_id, &issue_ids, &checkpoints],
    )
    .await
    .map_err(db::query_error)?;
    tx.execute(
        "UPDATE custom_cbl_lists SET updated_at = NOW() WHERE id = $1",
        &[&list_id],
    )
    .await
    .map_err(db::query_error)?;

    let has_membership: bool = tx
        .query_one(
            "SELECT EXISTS(SELECT 1 FROM reading_plan_issues WHERE plan_id = $1)",
            &[&plan_id],
        )
        .await
        .map_err(db::query_error)?
        .get(0);
    if !has_membership {
        crate::reading_plan_sync::rebuild_plan_issues_from_nodes_json(&tx, plan_id).await?;
    }

    tx.commit().await.map_err(db::query_error)?;
    Ok(true)
}

#[utoipa::path(
    get,
    path = "/api/v2/continuity-plans/{plan_id}/reader",
    tag = "continuity-plans",
    params(("plan_id" = i32, Path, description = "Owned Reading Plan identifier")),
    responses(
        (status = 200, description = "Reading List plan projected from its authoritative Reading List", body = PlanReaderResponse),
        (status = 401, description = "Not authenticated"),
        (status = 404, description = "Reading Plan not found"),
        (status = 409, description = "Plan missing its authoritative Reading List")
    ),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
pub fn read_documentation() {}

#[cfg(test)]
mod tests {
    use super::normalize_issue_number_display;

    #[test]
    fn normalizes_raw_cbl_annual_label_embedded_as_issue_number() {
        assert_eq!(
            normalize_issue_number_display("Alpha flight annual 1", "Alpha Flight"),
            "Annual 1"
        );
    }

    #[test]
    fn preserves_ordinary_issue_numbers() {
        assert_eq!(normalize_issue_number_display("1", "Alpha Flight"), "1");
        assert_eq!(
            normalize_issue_number_display("Annual 2", "Alpha Flight Annual"),
            "Annual 2"
        );
    }

    #[test]
    fn strips_series_prefix_from_embedded_label() {
        assert_eq!(
            normalize_issue_number_display("Alpha Flight Annual 1", "Alpha Flight Annual"),
            "1"
        );
    }
}
