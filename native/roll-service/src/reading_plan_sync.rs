//! Release subscription sync (#4851, parent #4335).
//!
//! The public operations are owned by Reading Lists:
//!
//! * `GET /api/v2/releases/sync/status`
//! * `POST /api/v2/releases/sync/runs`
//!
//! Status is a direct read of persisted release-source state. The sync POST
//! mirrors the user-triggered `sync_released_issues` behavior: evaluate only
//! the authenticated user's enabled sources, adopt released ComicVine issues,
//! and preserve Python wire/auth/ownership/SQL/transaction semantics.
//! Full parity, authenticated production Rust-execution proof, and Python
//! handler/mount cleanup remain tracked under #4851 acceptance gates.

#![forbid(unsafe_code)]

use crate::{
    auth::AuthenticatedUser,
    db,
    outbound::{OutboundHttp, OutboundRequest},
    thread_issues::natural_issue_order,
    ApiError, AppState,
};
use axum::{
    extract::State,
    http::{HeaderMap, HeaderValue},
    response::{IntoResponse, Response},
    Json,
};
use bytes::Bytes;
use chrono::{DateTime, SecondsFormat, Utc};
use http_body_util::BodyExt;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

mod release_sync_graph;

use self::release_sync_graph::load_release_exclusions;

const COMICVINE_HOST: &str = "comicvine.gamespot.com";
const PROVIDER_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_BODY: usize = 2_000_000;

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct SyncRequest {
    #[schema(value_type = String, format = "date-time")]
    pub as_of: String,
    #[serde(default = "default_refresh")]
    pub refresh: bool,
}

fn default_refresh() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct SourceSyncFailure {
    pub source_id: i32,
    pub reading_list_id: Option<i32>,
    pub thread_id: i32,
    pub volume_id: i32,
    pub error: String,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct SyncReport {
    pub total_sources: i64,
    pub enabled_sources: i64,
    pub checked_sources: i64,
    pub successful_sources: i64,
    pub failed_sources: i64,
    pub issues_checked: i64,
    pub created_issues: i64,
    pub reused_issues: i64,
    pub future_skips: i64,
    pub unknown_date_skips: i64,
    pub conflicts: i64,
    pub issue_failures: i64,
    #[serde(default)]
    pub excluded_sources: i64,
    #[serde(default)]
    pub excluded_issues: i64,
    #[serde(default)]
    pub skipped_sources: i64,
    pub failures: Vec<SourceSyncFailure>,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct SyncResponse {
    pub success: bool,
    pub message: String,
    pub result: SyncReport,
}

const STATUS_SQL: &str = "SELECT rps.id, rps.custom_cbl_list_id, rps.thread_id, \
     rps.external_identity_id, ei.external_id, rps.enabled, rps.last_synced_at \
     FROM reading_plan_release_sources rps \
     JOIN custom_cbl_lists l ON l.id = rps.custom_cbl_list_id \
     JOIN external_identities ei ON ei.id = rps.external_identity_id \
     WHERE l.user_id = $1 \
     ORDER BY rps.created_at";

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct SyncStatusSource {
    pub id: i32,
    pub reading_list_id: Option<i32>,
    pub thread_id: i32,
    pub external_identity_id: i32,
    pub provider_volume_id: String,
    pub enabled: bool,
    pub last_synced_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct SyncStatusResponse {
    pub total_sources: i64,
    pub enabled_sources: i64,
    pub sources: Vec<SyncStatusSource>,
}

/// Wire parity with Python `SyncStatusSource.last_synced_at`
/// (`app/schemas/reading_plan_sync.py`): Pydantic v2 renders a UTC
/// `datetime` as RFC 3339 with a `Z` suffix and omits fractional seconds
/// when they are zero, so the native response must match byte for byte.
fn format_synced_at(value: DateTime<Utc>) -> String {
    let precision = if value.timestamp_subsec_micros() == 0 {
        SecondsFormat::Secs
    } else {
        SecondsFormat::Micros
    };
    value.to_rfc3339_opts(precision, true)
}

pub async fn get_sync_status(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
) -> Result<Json<SyncStatusResponse>, ApiError> {
    let connection = db::checkout(&state).await?;
    let rows = connection
        .query(STATUS_SQL, &[&user.id()])
        .await
        .map_err(db::query_error)?;
    let mut sources = Vec::with_capacity(rows.len());
    let mut enabled: i64 = 0;
    for row in &rows {
        let enabled_flag: bool = row.get(5);
        if enabled_flag {
            enabled += 1;
        }
        sources.push(SyncStatusSource {
            id: row.get(0),
            reading_list_id: row.get(1),
            thread_id: row.get(2),
            external_identity_id: row.get(3),
            provider_volume_id: row.get(4),
            enabled: enabled_flag,
            last_synced_at: row.get::<_, Option<DateTime<Utc>>>(6).map(format_synced_at),
        });
    }
    Ok(Json(SyncStatusResponse {
        total_sources: rows.len() as i64,
        enabled_sources: enabled,
        sources,
    }))
}

fn report_message(report: &SyncReport) -> String {
    format!(
        "Sync completed: {} successful, {} failed, {} created, {} reused, {} sources and {} issues excluded",
        report.successful_sources,
        report.failed_sources,
        report.created_issues,
        report.reused_issues,
        report.excluded_sources,
        report.excluded_issues
    )
}

fn parse_as_of(value: &str) -> Result<DateTime<Utc>, ApiError> {
    if let Ok(dt) = DateTime::parse_from_rfc3339(value) {
        return Ok(dt.with_timezone(&Utc));
    }
    if let Ok(naive) = chrono::NaiveDateTime::parse_from_str(value, "%Y-%m-%dT%H:%M:%S%.f") {
        return Ok(DateTime::<Utc>::from_naive_utc_and_offset(naive, Utc));
    }
    if let Ok(naive) = chrono::NaiveDateTime::parse_from_str(value, "%Y-%m-%dT%H:%M:%S") {
        return Ok(DateTime::<Utc>::from_naive_utc_and_offset(naive, Utc));
    }
    if let Ok(naive) = chrono::NaiveDateTime::parse_from_str(value, "%Y-%m-%d %H:%M:%S%.f") {
        return Ok(DateTime::<Utc>::from_naive_utc_and_offset(naive, Utc));
    }
    if let Ok(naive) = chrono::NaiveDateTime::parse_from_str(value, "%Y-%m-%d %H:%M:%S") {
        return Ok(DateTime::<Utc>::from_naive_utc_and_offset(naive, Utc));
    }
    Err(ApiError::Unprocessable(
        "as_of must be a valid datetime".to_string(),
    ))
}

/// Parse a ComicVine `store_date` exactly as release-sync intake does
/// (#6660): eligibility reuses this parser so a provider date the intake
/// gate understands is the same date the snapshot gates on.
pub(crate) fn parse_store_date(value: Option<&Value>) -> Option<DateTime<Utc>> {
    let value = value?;
    if value.is_null() {
        return None;
    }
    let text = value.as_str()?.trim();
    if text.is_empty() {
        return None;
    }
    let normalized = if text.ends_with(['Z', 'z']) {
        format!("{}+00:00", &text[..text.len() - 1])
    } else {
        text.to_string()
    };
    if let Ok(dt) = DateTime::parse_from_rfc3339(&normalized) {
        return Some(dt.with_timezone(&Utc));
    }
    if normalized.len() == 10
        && normalized.chars().nth(4) == Some('-')
        && normalized.chars().nth(7) == Some('-')
    {
        if let Ok(date) = chrono::NaiveDate::parse_from_str(&normalized, "%Y-%m-%d") {
            return date
                .and_hms_opt(0, 0, 0)
                .map(|naive| DateTime::<Utc>::from_naive_utc_and_offset(naive, Utc));
        }
    }
    None
}

#[derive(Debug, Clone)]
struct EnabledSourceRow {
    source_id: i32,
    custom_cbl_list_id: Option<i32>,
    thread_id: i32,
    external_identity_id: i32,
    provider_volume_id: String,
}

fn issue_identity(row: &Value) -> Option<String> {
    let raw = row.get("id")?;
    if raw.is_null() {
        return None;
    }
    let text = if let Some(s) = raw.as_str() {
        s.trim().to_string()
    } else {
        raw.to_string().trim_matches('"').trim().to_string()
    };
    if text.is_empty() {
        None
    } else {
        Some(text)
    }
}

fn issue_number_from_row(row: &Value) -> Option<String> {
    let raw = row.get("issue_number")?;
    if raw.is_null() {
        return None;
    }
    let text = if let Some(s) = raw.as_str() {
        s.trim().to_string()
    } else {
        raw.to_string().trim_matches('"').trim().to_string()
    };
    if text.is_empty() {
        None
    } else {
        Some(text)
    }
}

fn external_url_from_row(row: &Value, issue_id: &str) -> Option<String> {
    let raw = row.get("site_detail_url");
    if let Some(s) = raw.and_then(Value::as_str) {
        let trimmed = s.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
    }
    Some(format!(
        "https://comicvine.gamespot.com/issue/4000-{issue_id}/"
    ))
}

fn issue_metadata_from_row(row: &Value) -> Value {
    let mut map = serde_json::Map::new();
    for key in [
        "name",
        "issue_number",
        "cover_date",
        "store_date",
        "date_last_updated",
    ] {
        if let Some(value) = row.get(key) {
            if !value.is_null() {
                map.insert(key.to_string(), value.clone());
            }
        }
    }
    if let Some(volume) = row.get("volume").and_then(Value::as_object) {
        if let Some(name) = volume.get("name").and_then(Value::as_str) {
            let trimmed = name.trim();
            if !trimmed.is_empty() {
                map.insert(
                    "volume_name".to_string(),
                    Value::String(trimmed.to_string()),
                );
            }
        }
    }
    Value::Object(map)
}

async fn upsert_external_issue_identity(
    tx: &tokio_postgres::Transaction<'_>,
    external_id: &str,
    external_url: Option<&str>,
    metadata: &Value,
) -> Result<i32, ApiError> {
    let row = tx
        .query_opt(
            "SELECT id, metadata_json FROM external_identities \
             WHERE provider = 'comicvine' AND entity_type = 'issue' AND external_id = $1 \
             FOR UPDATE",
            &[&external_id],
        )
        .await
        .map_err(db::query_error)?;
    if let Some(existing) = row {
        let id: i32 = existing.get(0);
        // Merge the fresh roster metadata into the stored identity instead of
        // freezing the first observation (#6660): a provider postponement
        // (`store_date` moving later) must reach the eligibility snapshot,
        // while deep-hydration fields the roster patch does not carry
        // (`raw_provider_payload`, credits, artwork) survive the `||` merge.
        // Keys the roster row omits stay as stored, so an idempotent retry
        // never erases a known date.
        tx.execute(
            "UPDATE external_identities SET external_url = COALESCE($1, external_url), \
             metadata_json = COALESCE(metadata_json::jsonb, '{}'::jsonb) || $2::jsonb, \
             updated_at = NOW() WHERE id = $3",
            &[&external_url, &metadata, &id],
        )
        .await
        .map_err(db::query_error)?;
        return Ok(id);
    }
    let created = tx
        .query_one(
            "INSERT INTO external_identities (provider, entity_type, external_id, external_url, metadata_json, created_at, updated_at) \
             VALUES ('comicvine', 'issue', $1, $2, $3::jsonb, NOW(), NOW()) RETURNING id",
            &[&external_id, &external_url, &metadata],
        )
        .await
        .map_err(db::query_error)?;
    Ok(created.get(0))
}

async fn ensure_confirmed_issue_mapping(
    tx: &tokio_postgres::Transaction<'_>,
    issue_id: i32,
    external_identity_id: i32,
) -> Result<(), ApiError> {
    // Avoid conflicting confirmed mapping for a different identity on same issue in a way that breaks uniqueness;
    // best-effort upsert matching Python link semantics.
    tx.execute(
        "INSERT INTO issue_external_identity_mappings \
         (issue_id, external_identity_id, status, evidence_source, evidence_json, confidence, created_at, updated_at) \
         VALUES ($1, $2, 'confirmed', 'comicvine_issue_adoption', '{}'::jsonb, 1.0, NOW(), NOW()) \
         ON CONFLICT (issue_id, external_identity_id) DO UPDATE \
         SET status = 'confirmed', evidence_source = COALESCE(issue_external_identity_mappings.evidence_source, EXCLUDED.evidence_source), \
             confidence = COALESCE(issue_external_identity_mappings.confidence, EXCLUDED.confidence), updated_at = NOW()",
        &[&issue_id, &external_identity_id],
    )
    .await
    .map_err(db::query_error)?;
    Ok(())
}

async fn recalculate_thread_tracking(
    tx: &tokio_postgres::Transaction<'_>,
    thread_id: i32,
    user_id: i32,
    created_any: bool,
) -> Result<(), ApiError> {
    // Derive counters from issue rows (Issue.status/position). Mirror Python's apply_thread_issue_tracking_state behavior.
    let rows = tx
        .query(
            "SELECT id, status FROM issues WHERE thread_id = $1 AND merged_into_issue_id IS NULL ORDER BY position, id",
            &[&thread_id],
        )
        .await
        .map_err(db::query_error)?;
    let total = rows.len() as i32;
    let mut unread = 0_i32;
    let mut next_unread: Option<i32> = None;
    let mut read_count = 0_i32;
    for row in &rows {
        let status: String = row.get(1);
        if status == "unread" {
            unread += 1;
            if next_unread.is_none() {
                next_unread = Some(row.get(0));
            }
        } else if status == "read" {
            read_count += 1;
        }
    }
    let progress = if total <= 0 || read_count == 0 {
        "unread"
    } else if unread == 0 {
        "completed"
    } else {
        "in_progress"
    };

    let thread_row = tx
        .query_one(
            "SELECT total_issues, next_unread_issue_id, status FROM threads WHERE id = $1 AND user_id = $2 FOR UPDATE",
            &[&thread_id, &user_id],
        )
        .await
        .map_err(db::query_error)?;
    let was_unmigrated: bool = thread_row
        .try_get::<_, Option<i32>>(0)
        .ok()
        .flatten()
        .is_none();
    let had_next: bool = thread_row
        .try_get::<_, Option<i32>>(1)
        .ok()
        .flatten()
        .is_some();
    let old_status: String = thread_row.get(2);

    let mut new_status = old_status.clone();
    let mut reseat_to_front = false;
    if next_unread.is_none() {
        new_status = "completed".to_string();
    } else if was_unmigrated || !had_next {
        if !was_unmigrated && old_status == "completed" {
            reseat_to_front = true;
        }
        new_status = "active".to_string();
    }

    if reseat_to_front {
        tx.execute(
            "UPDATE threads SET queue_position = queue_position + 1 WHERE user_id = $1 AND status = 'active' AND id <> $2",
            &[&user_id, &thread_id],
        )
        .await
        .map_err(db::query_error)?;
    }

    tx.execute(
        "UPDATE threads SET total_issues = $1, issues_remaining = $2, next_unread_issue_id = $3, reading_progress = $4, status = $5, queue_position = CASE WHEN $6 THEN 1 ELSE queue_position END WHERE id = $7",
        &[&total, &unread, &next_unread, &progress, &new_status, &reseat_to_front, &thread_id],
    )
    .await
    .map_err(db::query_error)?;

    if created_any {
        tx.execute(
            "INSERT INTO events (type, timestamp, thread_id) VALUES ('issues_created', NOW(), $1)",
            &[&thread_id],
        )
        .await
        .map_err(db::query_error)?;
    }
    Ok(())
}

async fn create_issues_in_natural_order_tx(
    tx: &tokio_postgres::Transaction<'_>,
    thread_id: i32,
    new_issue_numbers: &[String],
) -> Result<Vec<(i32, String, i32)>, ApiError> {
    if new_issue_numbers.is_empty() {
        return Ok(Vec::new());
    }

    let rows = tx
        .query(
            "SELECT id, issue_number, position FROM issues WHERE thread_id = $1 \
             ORDER BY position, id FOR UPDATE",
            &[&thread_id],
        )
        .await
        .map_err(db::query_error)?;
    let existing: Vec<(i32, String, i32)> = rows
        .iter()
        .map(|r| (r.get(0), r.get::<_, String>(1), r.get(2)))
        .collect();
    let existing_numbers: Vec<String> = existing.iter().map(|(_, n, _)| n.clone()).collect();

    let natural = natural_issue_order(&existing_numbers, new_issue_numbers);
    if let Some(order) = natural {
        let target_positions: HashMap<String, i32> = order
            .iter()
            .enumerate()
            .map(|(idx, n)| (n.clone(), (idx + 1) as i32))
            .collect();

        let mut updates: Vec<(i32, i32)> = Vec::new();
        for (id, number, position) in &existing {
            if let Some(&target) = target_positions.get(number) {
                if target != *position {
                    updates.push((*id, target));
                }
            }
        }
        if !updates.is_empty() {
            tx.execute("SET CONSTRAINTS uq_issue_thread_position DEFERRED", &[])
                .await
                .map_err(db::query_error)?;
            for (id, pos) in &updates {
                tx.execute("UPDATE issues SET position = $1 WHERE id = $2", &[pos, id])
                    .await
                    .map_err(db::query_error)?;
            }
        }

        let mut created = Vec::new();
        for number in new_issue_numbers {
            if let Some(&pos) = target_positions.get(number) {
                let row = tx
                    .query_one(
                        "INSERT INTO issues (thread_id, issue_number, position, status, read_at, created_at) \
                         VALUES ($1, $2, $3, 'unread', NULL, NOW()) RETURNING id",
                        &[&thread_id, number, &pos],
                    )
                    .await
                    .map_err(db::query_error)?;
                let id: i32 = row.get(0);
                created.push((id, number.clone(), pos));
            }
        }
        created.sort_by_key(|(_, _, pos)| *pos);
        return Ok(created);
    }

    let max_pos = existing.iter().map(|(_, _, p)| *p).max().unwrap_or(0);
    let mut created = Vec::new();
    for (idx, number) in new_issue_numbers.iter().enumerate() {
        let pos = max_pos + (idx as i32) + 1;
        let row = tx
            .query_one(
                "INSERT INTO issues (thread_id, issue_number, position, status, read_at, created_at) \
                 VALUES ($1, $2, $3, 'unread', NULL, NOW()) RETURNING id",
                &[&thread_id, number, &pos],
            )
            .await
            .map_err(db::query_error)?;
        let id: i32 = row.get(0);
        created.push((id, number.clone(), pos));
    }
    Ok(created)
}

fn parse_volume_id(raw: &str, source_id: i32) -> Result<i32, String> {
    let trimmed = raw.trim();
    let numeric = if trimmed.chars().all(|c| c.is_ascii_digit()) {
        trimmed
    } else if trimmed.contains('-') && trimmed.rsplit('-').next().is_some_and(|s| !s.is_empty()) {
        trimmed.rsplit('-').next().unwrap_or(trimmed)
    } else {
        trimmed
    };
    numeric.parse::<i32>().map_err(|_| {
        format!("Release source {source_id} has a non-numeric ComicVine volume id: {raw:?}")
    })
}

/// Fetch one ComicVine page through the app's outbound seam (#5339): the
/// real HTTPS client in production, a recording fake in test contexts.
async fn comicvine_get(
    outbound: &Arc<dyn OutboundHttp>,
    path_and_query: &str,
) -> Result<Value, String> {
    let request = OutboundRequest {
        method: http::Method::GET,
        path: path_and_query.to_string(),
        headers: vec![
            ("accept".to_string(), "application/json".to_string()),
            ("user-agent".to_string(), "ComicPile/1.0".to_string()),
        ],
        body: Bytes::new(),
    };
    let exchange = async {
        let response = outbound
            .send(COMICVINE_HOST, request)
            .await
            .map_err(|e| e.to_string())?;
        let status = response.status;
        if !status.is_success() {
            return Err(format!("HTTP {}", status));
        }
        let mut body = Vec::new();
        let mut response_body = response.body;
        while let Some(frame) = response_body.frame().await {
            let frame = frame.map_err(|e| e.to_string())?;
            if let Ok(data) = frame.into_data() {
                body.extend_from_slice(&data);
                if body.len() > MAX_BODY {
                    return Err("response too large".to_string());
                }
            }
        }
        serde_json::from_slice::<Value>(&body).map_err(|e| e.to_string())
    };
    tokio::time::timeout(PROVIDER_TIMEOUT, exchange)
        .await
        .map_err(|_| "provider timeout".to_string())?
}

#[allow(dead_code)]
async fn fetch_volume_issues(
    outbound: &Arc<dyn OutboundHttp>,
    api_key: &str,
    volume_id: i32,
) -> Result<Vec<Value>, String> {
    if api_key.is_empty() || !api_key.bytes().all(|c| c.is_ascii_alphanumeric()) {
        return Err("COMICVINE_API_KEY is required".to_string());
    }
    let mut rows = Vec::new();
    let mut offset = 0_usize;
    let mut expected_total: Option<usize> = None;
    loop {
        let path = format!(
            "/api/issues/?api_key={api_key}&format=json&filter=volume:{volume_id}&limit=100&offset={offset}"
        );
        let payload = comicvine_get(outbound, &path).await?;
        let status_code = payload
            .get("status_code")
            .and_then(Value::as_i64)
            .unwrap_or(1);
        if status_code != 1 {
            return Err(format!("ComicVine API error: {:?}", payload.get("error")));
        }
        let results = payload
            .get("results")
            .and_then(Value::as_array)
            .ok_or_else(|| {
                "ComicVine /issues response did not contain a results list".to_string()
            })?;
        if expected_total.is_none() {
            expected_total = payload
                .get("number_of_total_results")
                .and_then(Value::as_u64)
                .and_then(|n| usize::try_from(n).ok());
        }
        for row in results {
            if let Some(vol) = row.get("volume").and_then(Value::as_object) {
                if let Some(id) = vol.get("id").and_then(Value::as_i64) {
                    if id != i64::from(volume_id) {
                        return Err(
                            "ComicVine /issues ignored the requested volume filter; refusing mixed data"
                                .to_string(),
                        );
                    }
                }
            }
            if row.is_object() {
                rows.push(row.clone());
            }
        }
        if results.len() < 100 || expected_total.is_some_and(|n| offset + results.len() >= n) {
            break;
        }
        offset += results.len();
        if offset >= 10_000 {
            break;
        }
    }
    Ok(rows)
}

async fn extend_adopted_issues_to_subscribed_lists(
    tx: &tokio_postgres::Transaction<'_>,
    user_id: i32,
    thread_id: i32,
    external_identity_id: i32,
    issue_ids: &[i32],
) -> Result<bool, ApiError> {
    if issue_ids.is_empty() {
        return Ok(false);
    }
    let mut seen_issue_ids = std::collections::HashSet::new();
    let deduped: Vec<i32> = issue_ids
        .iter()
        .copied()
        .filter(|issue_id| seen_issue_ids.insert(*issue_id))
        .collect();
    // The provider roster is not guaranteed to be in reading order. Append in
    // the thread's natural issue order so the canonical list stays a reading
    // order instead of echoing ComicVine response order.
    let ordered: Vec<i32> = tx
        .query(
            "SELECT id FROM issues \
             WHERE thread_id = $1 AND id = ANY($2) ORDER BY position, id",
            &[&thread_id, &deduped],
        )
        .await
        .map_err(db::query_error)?
        .iter()
        .map(|row| row.get(0))
        .collect();
    let ordered = if ordered.len() == deduped.len() {
        ordered
    } else {
        deduped
    };
    let issue_ids = ordered.as_slice();

    // Only canonical owned Reading Lists receive released issues.
    let source_rows = tx
        .query(
            "SELECT DISTINCT rps.custom_cbl_list_id \
             FROM reading_plan_release_sources rps \
             JOIN custom_cbl_lists l ON l.id = rps.custom_cbl_list_id \
             WHERE rps.thread_id = $1 AND rps.external_identity_id = $2 \
               AND rps.enabled = TRUE AND l.user_id = $3 \
             ORDER BY rps.custom_cbl_list_id",
            &[&thread_id, &external_identity_id, &user_id],
        )
        .await
        .map_err(db::query_error)?;

    let list_ids: std::collections::BTreeSet<i32> =
        source_rows.iter().map(|row| row.get(0)).collect();
    let mut appended_any = false;

    if !list_ids.is_empty() {
        let candidate_list_ids: Vec<i32> = list_ids.into_iter().collect();
        // The caller already holds the per-reader advisory lock. Lock every owned
        // target list in one deterministic statement before reading membership.
        let locked_rows = tx
            .query(
                "SELECT id FROM custom_cbl_lists \
                 WHERE id = ANY($1) AND user_id = $2 ORDER BY id FOR UPDATE",
                &[&candidate_list_ids, &user_id],
            )
            .await
            .map_err(db::query_error)?;
        let locked_list_ids: Vec<i32> = locked_rows.iter().map(|row| row.get(0)).collect();

        if !locked_list_ids.is_empty() {
            let membership_rows = tx
                .query(
                    "SELECT list_id, issue_id FROM custom_cbl_entries \
                     WHERE list_id = ANY($1) AND issue_id = ANY($2)",
                    &[&locked_list_ids, &issue_ids],
                )
                .await
                .map_err(db::query_error)?;
            let existing_membership: std::collections::HashSet<(i32, i32)> = membership_rows
                .iter()
                .map(|row| (row.get(0), row.get(1)))
                .collect();

            let max_rows = tx
                .query(
                    "SELECT list_id, COALESCE(MAX(position), -1)::int \
                     FROM custom_cbl_entries WHERE list_id = ANY($1) GROUP BY list_id",
                    &[&locked_list_ids],
                )
                .await
                .map_err(db::query_error)?;
            let max_positions: std::collections::BTreeMap<i32, i32> = max_rows
                .iter()
                .map(|row| (row.get(0), row.get(1)))
                .collect();

            let mut appended = Vec::new();
            let mut appended_lists: std::collections::BTreeSet<i32> = Default::default();
            for list_id in locked_list_ids {
                let mut position = *max_positions.get(&list_id).unwrap_or(&-1);
                for issue_id in issue_ids {
                    if existing_membership.contains(&(list_id, *issue_id)) {
                        continue;
                    }
                    position = position.checked_add(1).ok_or_else(|| {
                        ApiError::Unprocessable(format!(
                            "Reading List {list_id} has no append position"
                        ))
                    })?;
                    appended_lists.insert(list_id);
                    appended.push(serde_json::json!({
                        "list_id": list_id,
                        "issue_id": issue_id,
                        "position": position,
                    }));
                }
            }

            if !appended.is_empty() {
                appended_any = true;
                // #6509: backfill legacy (source-linked, unlinked) lists BEFORE
                // the append INSERT so the fingerprint covers pre-release
                // entries only; released issues never enter the definition.
                for list_id in &appended_lists {
                    let link = tx
                        .query_opt(
                            "SELECT cbl_source_list_id, source_revision_sha, source_content_hash \
                             FROM custom_cbl_source_links \
                             WHERE user_id = $1 AND custom_cbl_list_id = $2 \
                             ORDER BY id LIMIT 1",
                            &[&user_id, list_id],
                        )
                        .await
                        .map_err(db::query_error)?;
                    if let Some(link) = link {
                        crate::global_cbl::source_adoption::integrate_shared_definition_adoption(
                            tx,
                            user_id,
                            link.get(0),
                            *list_id,
                            &link.get::<_, String>(1),
                            &link.get::<_, String>(2),
                        )
                        .await?;
                    }
                }
                // Append only. Existing positions, gates, checkpoints, skips and
                // reading progress are never rewritten.
                tx.execute(
                    "INSERT INTO custom_cbl_entries \
                       (list_id, issue_id, position, created_at, is_checkpoint, gate, skipped) \
                     SELECT list_id, issue_id, position, NOW(), FALSE, 'none', FALSE \
                     FROM jsonb_to_recordset($1::jsonb) AS appended(\
                       list_id integer, issue_id integer, position integer)",
                    &[&Value::Array(appended)],
                )
                .await
                .map_err(db::query_error)?;
            }
        }
    }

    Ok(appended_any)
}

type SourceTxOutcome = Result<(i64, i64, i64, i64, i64, i64, i64, i64, bool, bool), ApiError>;

pub async fn sync_released_issues_endpoint(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Json(payload): Json<SyncRequest>,
) -> Result<Json<SyncResponse>, ApiError> {
    let as_of = parse_as_of(&payload.as_of)?;
    let _refresh = payload.refresh;
    let report = sync_released_issues_for_user(&state, user.id(), as_of).await?;
    Ok(Json(SyncResponse {
        success: report.failed_sources == 0 && report.issue_failures == 0,
        message: report_message(&report),
        result: report,
    }))
}

/// Core per-owner release sync shared by the authenticated HTTP endpoint and
/// the multi-owner scheduled cron path. The caller supplies the owner id and
/// release boundary; ownership checks, collection exclusions, provider gating,
/// and per-source transaction isolation are identical to the HTTP endpoint.
pub async fn sync_released_issues_for_user(
    state: &Arc<AppState>,
    user_id: i32,
    as_of: DateTime<Utc>,
) -> Result<SyncReport, ApiError> {
    let mock_rosters = std::env::var("RUST_ROLL_SYNC_MOCK_ROSTER_JSON")
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok());
    sync_released_issues_for_user_with_rosters(state, user_id, as_of, mock_rosters).await
}

async fn sync_released_issues_for_user_with_rosters(
    state: &Arc<AppState>,
    user_id: i32,
    as_of: DateTime<Utc>,
    mock_rosters: Option<Value>,
) -> Result<SyncReport, ApiError> {
    let mut connection = db::checkout(state).await?;

    let all_rows = connection
        .query(
            "SELECT rps.id, rps.custom_cbl_list_id, rps.thread_id, rps.external_identity_id, ei.external_id, rps.enabled \
             FROM reading_plan_release_sources rps \
             JOIN custom_cbl_lists l ON l.id = rps.custom_cbl_list_id \
             JOIN external_identities ei ON ei.id = rps.external_identity_id \
             WHERE l.user_id = $1 \
             ORDER BY rps.created_at",
            &[&user_id],
        )
        .await
        .map_err(db::query_error)?;
    let total_sources = all_rows.len() as i64;

    let mut enabled_rows = Vec::new();
    for row in &all_rows {
        let enabled: bool = row.get(5);
        if enabled {
            enabled_rows.push(EnabledSourceRow {
                source_id: row.get(0),
                custom_cbl_list_id: row.get(1),
                thread_id: row.get(2),
                external_identity_id: row.get(3),
                provider_volume_id: row.get(4),
            });
        }
    }
    let enabled_sources = enabled_rows.len() as i64;

    let exclusions = load_release_exclusions(&connection, user_id).await?;

    if enabled_sources == 0 {
        let report = SyncReport {
            total_sources,
            enabled_sources,
            checked_sources: 0,
            successful_sources: 0,
            failed_sources: 0,
            issues_checked: 0,
            created_issues: 0,
            reused_issues: 0,
            future_skips: 0,
            unknown_date_skips: 0,
            conflicts: 0,
            issue_failures: 0,
            excluded_sources: 0,
            excluded_issues: 0,
            skipped_sources: 0,
            failures: Vec::new(),
        };
        return Ok(report);
    }

    // Match Python: missing API key fails all enabled sources with the
    // client-construction error message (unless test mocks are injected).
    let api_key = match crate::comicvine_provider::provider_api_key() {
        Some(key) => key,
        None if mock_rosters.is_some() => String::new(),
        None => {
            let error = "COMICVINE_API_KEY is required".to_string();
            let mut failures = Vec::with_capacity(enabled_rows.len());
            for source in &enabled_rows {
                let volume_id =
                    parse_volume_id(&source.provider_volume_id, source.source_id).unwrap_or(-1);
                failures.push(SourceSyncFailure {
                    source_id: source.source_id,
                    reading_list_id: source.custom_cbl_list_id,
                    thread_id: source.thread_id,
                    volume_id,
                    error: error.clone(),
                });
            }
            let report = SyncReport {
                total_sources,
                enabled_sources,
                checked_sources: 0,
                successful_sources: 0,
                failed_sources: enabled_sources,
                issues_checked: 0,
                created_issues: 0,
                reused_issues: 0,
                future_skips: 0,
                unknown_date_skips: 0,
                conflicts: 0,
                issue_failures: 0,
                excluded_sources: 0,
                excluded_issues: 0,
                skipped_sources: 0,
                failures,
            };
            return Ok(report);
        }
    };

    let mut report = SyncReport {
        total_sources,
        enabled_sources,
        checked_sources: 0,
        successful_sources: 0,
        failed_sources: 0,
        issues_checked: 0,
        created_issues: 0,
        reused_issues: 0,
        future_skips: 0,
        unknown_date_skips: 0,
        conflicts: 0,
        issue_failures: 0,
        excluded_sources: 0,
        excluded_issues: 0,
        skipped_sources: 0,
        failures: Vec::new(),
    };

    // Group by provider volume; isolate corrupt volume IDs as per-source failures.
    let mut volume_groups: HashMap<i32, Vec<EnabledSourceRow>> = HashMap::new();
    for source in enabled_rows {
        match parse_volume_id(&source.provider_volume_id, source.source_id) {
            Ok(volume_id) => volume_groups.entry(volume_id).or_default().push(source),
            Err(error) => {
                report.failed_sources += 1;
                report.failures.push(SourceSyncFailure {
                    source_id: source.source_id,
                    reading_list_id: source.custom_cbl_list_id,
                    thread_id: source.thread_id,
                    volume_id: -1,
                    error,
                });
            }
        }
    }

    let mut synced_source_ids: Vec<i32> = Vec::new();

    for (volume_id, sources) in volume_groups {
        let roster = if let Some(ref mocks) = mock_rosters {
            let fail_key = format!("_fail_{volume_id}");
            if let Some(msg) = mocks.get(&fail_key).and_then(Value::as_str) {
                Err(msg.to_string())
            } else if let Some(rows) = mocks.get(volume_id.to_string()).and_then(Value::as_array) {
                Ok(rows
                    .iter()
                    .filter(|r| r.is_object())
                    .cloned()
                    .collect::<Vec<Value>>())
            } else {
                Ok(Vec::new())
            }
        } else {
            fetch_volume_issues(&state.outbound, &api_key, volume_id).await
        };
        let roster = match roster {
            Ok(roster) => roster,
            Err(error) => {
                let message = format!("Volume sync failed: {error}");
                for source in &sources {
                    report.failed_sources += 1;
                    report.failures.push(SourceSyncFailure {
                        source_id: source.source_id,
                        reading_list_id: source.custom_cbl_list_id,
                        thread_id: source.thread_id,
                        volume_id,
                        error: message.clone(),
                    });
                }
                continue;
            }
        };

        report.checked_sources += sources.len() as i64;
        for source in &sources {
            if exclusions.excludes_source(source.thread_id, volume_id) {
                report.successful_sources += 1;
                report.excluded_sources += 1;
                report.skipped_sources += 1;
                continue;
            }

            let tx = connection
                .build_transaction()
                .start()
                .await
                .map_err(db::query_error)?;

            let source_result: SourceTxOutcome = async {
                // Serialize with every authored Reading List/dependency/issue
                // writer before taking any thread, issue, or list row lock.
                crate::issue_mutation::lock_reader(&tx, user_id).await?;
                tx.execute(
                    "SELECT id FROM users WHERE id = $1 FOR UPDATE",
                    &[&user_id],
                )
                .await
                .map_err(db::query_error)?;

                let confirmed = tx
                    .query_opt(
                        "SELECT 1 FROM thread_external_series_mappings \
                         WHERE thread_id = $1 AND external_identity_id = $2 AND status = 'confirmed' LIMIT 1",
                        &[&source.thread_id, &source.external_identity_id],
                    )
                    .await
                    .map_err(db::query_error)?
                    .is_some();
                let identity_ok = if confirmed {
                    tx.query_opt(
                        "SELECT 1 FROM external_identities \
                         WHERE id = $1 AND provider = 'comicvine' AND entity_type = 'series' LIMIT 1",
                        &[&source.external_identity_id],
                    )
                    .await
                    .map_err(db::query_error)?
                    .is_some()
                } else {
                    false
                };
                if !confirmed || !identity_ok {
                    return Err(ApiError::Unprocessable(format!(
                        "Volume {volume_id} is no longer a confirmed ComicVine mapping for thread {}",
                        source.thread_id
                    )));
                }

                let thread_ok = if let Some(list_id) = source.custom_cbl_list_id {
                    tx.query_opt(
                        "SELECT 1 FROM threads t JOIN custom_cbl_lists l ON l.id = $2 \
                         WHERE t.id = $1 AND t.user_id = $3 AND l.user_id = $3 FOR UPDATE OF t",
                        &[&source.thread_id, &list_id, &user_id],
                    )
                    .await
                    .map_err(db::query_error)?
                    .is_some()
                } else {
                    false
                };
                if !thread_ok {
                    return Err(ApiError::Unprocessable(format!(
                        "Thread {} is not owned by the source's user",
                        source.thread_id
                    )));
                }

                // Re-check source is still enabled/current.
                let source_current = tx
                    .query_opt(
                        "SELECT rps.enabled FROM reading_plan_release_sources rps \
                         JOIN custom_cbl_lists l ON l.id = rps.custom_cbl_list_id \
                         WHERE rps.id = $1 AND rps.custom_cbl_list_id = $2 \
                           AND rps.thread_id = $3 AND rps.external_identity_id = $4 \
                           AND l.user_id = $5",
                        &[
                            &source.source_id,
                            &source.custom_cbl_list_id,
                            &source.thread_id,
                            &source.external_identity_id,
                            &user_id,
                        ],
                    )
                    .await
                    .map_err(db::query_error)?
                    .and_then(|r| r.get::<_, Option<bool>>(0))
                    .unwrap_or(false);
                if !source_current {
                    return Ok((0, 0, 0, 0, 0, 0, 0, 0, true, false)); // skipped
                }

                // Re-read durable collection exclusions under the per-reader
                // lock. A stop-reading or explicit collection exclusion committed
                // after the pre-lock fast check above must never let this source
                // create issues or extend its lists. Manual Queue shelving writes
                // no collection_exclusions row and is not covered by this guard.
                let tx_exclusions = load_release_exclusions(&tx, user_id).await?;
                if tx_exclusions.excludes_source(source.thread_id, volume_id) {
                    return Ok((0, 0, 0, 0, 0, 0, 0, 0, true, true));
                }
                let before_graph = crate::option_inputs::load_inputs_in_transaction(
                    &tx,
                    AuthenticatedUser::from_id(user_id),
                )
                .await?;

                let mut source_issues_checked: i64 = 0;
                let mut source_future_skips: i64 = 0;
                let mut source_unknown_date_skips: i64 = 0;
                let mut source_excluded_issues: i64 = 0;
                let mut source_issue_failures: i64 = 0;
                let mut source_created: i64 = 0;
                let mut source_reused: i64 = 0;
                let mut source_conflicts: i64 = 0;
                let mut created_any = false;
                let mut mapping_changed = false;

                #[derive(Clone)]
                struct ReleasableIssue {
                    cv_issue_id: String,
                    issue_number: String,
                    row: Value,
                }
                let mut to_create: Vec<ReleasableIssue> = Vec::new();
                let mut releasable_existing: Vec<(i32, bool)> = Vec::new(); // (issue_id, excluded)
                let mut adopted_for_extension: Vec<i32> = Vec::new();

                for row in &roster {
                    source_issues_checked += 1;
                    let Some(issue_id_str) = issue_identity(row) else {
                        source_issue_failures += 1;
                        continue;
                    };
                    let store_date = parse_store_date(row.get("store_date"));
                    let issue_number = issue_number_from_row(row);

                    let existing_by_identity: Option<(i32, i32)> = tx
                        .query_opt(
                            "SELECT i.id, i.thread_id \
                             FROM issues i \
                             JOIN threads t ON t.id = i.thread_id \
                             JOIN issue_external_identity_mappings m ON m.issue_id = i.id \
                             JOIN external_identities e ON e.id = m.external_identity_id \
                             WHERE t.user_id = $1 AND m.status = 'confirmed' \
                               AND e.provider = 'comicvine' AND e.entity_type = 'issue' \
                               AND e.external_id = $2 \
                             ORDER BY i.id LIMIT 1",
                            &[&user_id, &issue_id_str],
                        )
                        .await
                        .map_err(db::query_error)?
                        .map(|r| (r.get(0), r.get(1)));

                    let (existing_issue_id, existing_thread_id) = if let Some(found) = existing_by_identity {
                        (Some(found.0), Some(found.1))
                    } else if let Some(number) = issue_number.as_deref() {
                        let in_thread: Option<i32> = tx
                            .query_opt(
                                "SELECT id FROM issues WHERE thread_id = $1 AND issue_number = $2 FOR UPDATE",
                                &[&source.thread_id, &number],
                            )
                            .await
                            .map_err(db::query_error)?
                            .map(|r| r.get(0));
                        (in_thread, in_thread.map(|_| source.thread_id))
                    } else {
                        (None, None)
                    };

                    if let Some(eid) = existing_issue_id {
                        if existing_thread_id == Some(source.thread_id) {
                            // Reconcile first (#6660): an already-queued manual
                            // issue maps onto the same canonical row the moment
                            // ComicVine lists it, even while its store_date is
                            // still future or unknown, and an already-mapped
                            // issue absorbs the freshest roster metadata (a
                            // provider postponement). The date gate below
                            // still owns creation and sibling-plan adoption,
                            // so future/unknown rows are reported as skips,
                            // never created or extended here.
                            let ext_url = external_url_from_row(row, &issue_id_str);
                            let metadata = issue_metadata_from_row(row);
                            let identity_id = upsert_external_issue_identity(&tx, &issue_id_str, ext_url.as_deref(), &metadata).await?;
                            mapping_changed = true;
                            if existing_by_identity.is_none() {
                                ensure_confirmed_issue_mapping(&tx, eid, identity_id).await?;
                            }
                            match store_date {
                                None => {
                                    source_unknown_date_skips += 1;
                                    continue;
                                }
                                Some(date) if date > as_of => {
                                    source_future_skips += 1;
                                    continue;
                                }
                                Some(_) => {}
                            }
                            let excluded = tx_exclusions.excludes_issue(eid, source.thread_id);
                            if excluded {
                                source_excluded_issues += 1;
                            } else {
                                source_reused += 1;
                                adopted_for_extension.push(eid);
                            }
                            releasable_existing.push((eid, excluded));
                        } else {
                            source_conflicts += 1;
                        }
                        continue;
                    }

                    // No existing canonical row: the intake gate owns
                    // creation exactly as before — future/unknown provider
                    // rows are skipped and never created.
                    match store_date {
                        None => {
                            source_unknown_date_skips += 1;
                            continue;
                        }
                        Some(date) if date > as_of => {
                            source_future_skips += 1;
                            continue;
                        }
                        Some(_) => {}
                    }
                    let Some(issue_number) = issue_number else {
                        source_issue_failures += 1;
                        continue;
                    };
                    to_create.push(ReleasableIssue { cv_issue_id: issue_id_str, issue_number, row: row.clone() });
                }

                if !to_create.is_empty() {
                    let new_numbers: Vec<String> = to_create.iter().map(|i| i.issue_number.clone()).collect();
                    let created = create_issues_in_natural_order_tx(&tx, source.thread_id, &new_numbers).await?;
                    source_created += created.len() as i64;
                    created_any = !created.is_empty();
                    let mut by_number: HashMap<String, &ReleasableIssue> = HashMap::new();
                    for item in &to_create {
                        by_number.entry(item.issue_number.clone()).or_insert(item);
                    }
                    for (issue_id, number, _pos) in &created {
                        if let Some(item) = by_number.get(number) {
                            let ext_url = external_url_from_row(&item.row, &item.cv_issue_id);
                            let metadata = issue_metadata_from_row(&item.row);
                            let identity_id = upsert_external_issue_identity(&tx, &item.cv_issue_id, ext_url.as_deref(), &metadata).await?;
                            ensure_confirmed_issue_mapping(&tx, *issue_id, identity_id).await?;
                            mapping_changed = true;
                            adopted_for_extension.push(*issue_id);
                        }
                    }
                }

                let appended_any = if !adopted_for_extension.is_empty() {
                    // Extend every enabled sibling source in one bounded, set-based
                    // pass so roster size does not multiply source/list/graph queries.
                    extend_adopted_issues_to_subscribed_lists(
                        &tx,
                        user_id,
                        source.thread_id,
                        source.external_identity_id,
                        &adopted_for_extension,
                    )
                    .await?
                } else {
                    false
                };

                if created_any || appended_any || mapping_changed {
                    // Validate the actual before/after graph: a newly introduced
                    // cycle rejects and rolls back this source, while an unrelated
                    // historical cycle already present does not veto the sync.
                    // Identity-mapping updates can change volume-exclusion
                    // evidence even when no issue is created or appended.
                    if let Err(error) = crate::reading_graph::write_guard::validate_transition(
                        &tx,
                        AuthenticatedUser::from_id(user_id),
                        Some(before_graph),
                    )
                    .await
                    {
                        return Err(match error {
                            ApiError::Conflict(msg) => ApiError::Unprocessable(format!(
                                "cycle validation failed: {msg}"
                            )),
                            other => other,
                        });
                    }
                }

                if created_any || source_reused > 0 {
                    recalculate_thread_tracking(&tx, source.thread_id, user_id, created_any).await?;
                }
                if created_any || source_reused > 0 || mapping_changed {
                    crate::stop_reading_support::refresh_blocked_containing_cycles(
                        &tx,
                        AuthenticatedUser::from_id(user_id),
                    )
                    .await?;
                }

                Ok((source_issues_checked, source_created, source_reused, source_future_skips, source_unknown_date_skips, source_conflicts, source_issue_failures, source_excluded_issues, false, false))
            }
            .await;

            match source_result {
                Ok((
                    issues_checked,
                    created,
                    reused,
                    future_skips,
                    unknown_date_skips,
                    conflicts,
                    issue_failures,
                    excluded_issues,
                    skipped,
                    excluded_source_skip,
                )) => {
                    report.issues_checked += issues_checked;
                    report.created_issues += created;
                    report.reused_issues += reused;
                    report.future_skips += future_skips;
                    report.unknown_date_skips += unknown_date_skips;
                    report.conflicts += conflicts;
                    report.issue_failures += issue_failures;
                    report.excluded_issues += excluded_issues;
                    if skipped {
                        report.successful_sources += 1;
                        report.skipped_sources += 1;
                        if excluded_source_skip {
                            report.excluded_sources += 1;
                        }
                        tx.rollback().await.map_err(db::query_error)?;
                        continue;
                    }
                    tx.commit().await.map_err(db::query_error)?;
                    report.successful_sources += 1;
                    synced_source_ids.push(source.source_id);
                }
                Err(ApiError::Unprocessable(msg)) => {
                    tx.rollback().await.map_err(db::query_error)?;
                    report.failed_sources += 1;
                    report.failures.push(SourceSyncFailure {
                        source_id: source.source_id,
                        reading_list_id: source.custom_cbl_list_id,
                        thread_id: source.thread_id,
                        volume_id,
                        error: msg,
                    });
                }
                Err(e) => {
                    tx.rollback().await.map_err(db::query_error)?;
                    return Err(e);
                }
            }
        }
    }

    let synced_at = Utc::now();
    if !synced_source_ids.is_empty() {
        let _ = connection
            .execute(
                "UPDATE reading_plan_release_sources SET last_synced_at = $1 WHERE id = ANY($2)",
                &[&synced_at, &synced_source_ids],
            )
            .await;
    }

    Ok(report)
}

/// Documentation-only operation for the secret-gated scheduled cron moved to
/// canonical v2 by #5958. The handler and `CRON_SECRET` gate are unchanged.
#[utoipa::path(
    get,
    path = "/api/v2/cron/release-sync",
    tag = "release-subscriptions",
    operation_id = "scheduled_release_sync_cron",
    responses(
        (status = 200, description = "Multi-owner release sync report"),
        (status = 401, description = "Missing or invalid CRON_SECRET bearer"),
        (status = 503, description = "Cron secret not configured or database unavailable")
    ),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
pub fn scheduled_release_sync_documentation() {}

#[utoipa::path(
    post,
    path = "/api/v2/releases/sync/runs",
    tag = "release-subscriptions",
    operation_id = "release_sync",
    request_body = SyncRequest,
    responses(
        (status = 200, description = "User-triggered sync report", body = SyncResponse),
        (status = 401, description = "Not authenticated"),
        (status = 422, description = "Invalid request"),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
pub fn sync_released_issues_documentation() {}

#[utoipa::path(
    get,
    path = "/api/v2/releases/sync/status",
    tag = "release-subscriptions",
    operation_id = "release_sync_status",
    responses(
        (status = 200, description = "Sync state for every release source owned by the caller", body = SyncStatusResponse),
        (status = 401, description = "Not authenticated"),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
pub fn get_sync_status_documentation() {}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(
        scheduled_release_sync_documentation,
        sync_released_issues_documentation,
        get_sync_status_documentation
    ),
    components(schemas(SyncRequest, SyncResponse, SyncReport, SourceSyncFailure, SyncStatusSource, SyncStatusResponse)),
    modifiers(&ReadingPlanSyncSecurityAddon)
)]
pub struct ReadingPlanSyncApi;

struct ReadingPlanSyncSecurityAddon;
impl utoipa::Modify for ReadingPlanSyncSecurityAddon {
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

// ---------------------------------------------------------------------------
// Scheduled (Vercel Cron) multi-owner release sync
// ---------------------------------------------------------------------------

/// Transaction-scoped advisory-lock key shared with the Python scheduled path.
/// A fixed global key keeps overlapping cron invocations on independent
/// serverless instances from double-adopting the same releases.
const RELEASE_SYNC_CRON_LOCK_KEY: i64 = 1_065_200_001;

/// Wall-clock budget for starting new owners in one scheduled run. Owners left
/// over are reported as deferred for the next daily run via a 200
/// `ScheduledSyncResponse{truncated: true, users_deferred: N}`, matching the
/// Python contract. The ingress timeout in `crate::bound_request` is derived
/// from this value with a margin so this budget always elapses first and the
/// truncated report can actually be returned instead of a 503.
pub(crate) const CRON_MAX_DURATION: Duration = Duration::from_secs(50);

/// One owner whose sync failed during a scheduled run.
#[derive(Debug, Clone, Serialize)]
pub struct ScheduledUserFailure {
    pub user_id: i32,
    pub error: String,
}

/// Aggregate, secret-free metrics for one scheduled release-sync run.
#[derive(Debug, Clone, Serialize)]
pub struct ScheduledSyncReport {
    pub status: &'static str,
    pub as_of: String,
    pub users_total: i32,
    pub users_processed: i32,
    pub users_failed: i32,
    pub users_deferred: i32,
    pub truncated: bool,
    pub duration_ms: i64,
    pub total_sources: i64,
    pub enabled_sources: i64,
    pub checked_sources: i64,
    pub successful_sources: i64,
    pub failed_sources: i64,
    pub issues_checked: i64,
    pub created_issues: i64,
    pub reused_issues: i64,
    pub future_skips: i64,
    pub unknown_date_skips: i64,
    pub conflicts: i64,
    pub issue_failures: i64,
    pub excluded_sources: i64,
    pub skipped_sources: i64,
    pub excluded_issues: i64,
    pub failures: Vec<SourceSyncFailure>,
    pub user_failures: Vec<ScheduledUserFailure>,
}

impl ScheduledSyncReport {
    fn new(status: &'static str, as_of: String, users_total: i32) -> Self {
        Self {
            status,
            as_of,
            users_total,
            users_processed: 0,
            users_failed: 0,
            users_deferred: 0,
            truncated: false,
            duration_ms: 0,
            total_sources: 0,
            enabled_sources: 0,
            checked_sources: 0,
            successful_sources: 0,
            failed_sources: 0,
            issues_checked: 0,
            created_issues: 0,
            reused_issues: 0,
            future_skips: 0,
            unknown_date_skips: 0,
            conflicts: 0,
            issue_failures: 0,
            excluded_sources: 0,
            skipped_sources: 0,
            excluded_issues: 0,
            failures: Vec::new(),
            user_failures: Vec::new(),
        }
    }

    fn merge(&mut self, user: &SyncReport) {
        self.total_sources += user.total_sources;
        self.enabled_sources += user.enabled_sources;
        self.checked_sources += user.checked_sources;
        self.successful_sources += user.successful_sources;
        self.failed_sources += user.failed_sources;
        self.issues_checked += user.issues_checked;
        self.created_issues += user.created_issues;
        self.reused_issues += user.reused_issues;
        self.future_skips += user.future_skips;
        self.unknown_date_skips += user.unknown_date_skips;
        self.conflicts += user.conflicts;
        self.issue_failures += user.issue_failures;
        self.excluded_sources += user.excluded_sources;
        self.skipped_sources += user.skipped_sources;
        self.excluded_issues += user.excluded_issues;
        self.failures.extend(user.failures.iter().cloned());
    }

    fn success(&self) -> bool {
        if self.status == "already_running" {
            return true;
        }
        !self.truncated
            && self.users_failed == 0
            && self.failed_sources == 0
            && self.issue_failures == 0
    }
}

/// Wire response of the machine-triggered scheduled release-sync run.
#[derive(Debug, Serialize)]
pub struct ScheduledSyncResponse {
    pub success: bool,
    pub status: &'static str,
    pub message: String,
    pub result: ScheduledSyncReport,
}

/// Fail-closed Vercel Cron secret gate, matching `require_cron_secret`: a
/// deployment without a usable secret returns 503, a missing or incorrect
/// bearer returns 401. The shared [`crate::cron_auth::authorize_cron_http`]
/// owns the placeholder rejection, case-insensitive `Bearer` scheme (RFC 6750,
/// Python's `scheme.lower()`), constant-time comparison and the 503/401 status
/// split, so every native cron route authorizes identically. Credentials are
/// never logged.
fn cron_authorize(headers: &HeaderMap, expected: Option<&str>) -> Result<(), ApiError> {
    crate::cron_auth::authorize_cron_http(headers, expected)
}

fn scheduled_response(payload: ScheduledSyncResponse) -> Response {
    let mut response = Json(payload).into_response();
    response
        .headers_mut()
        .insert("cache-control", HeaderValue::from_static("no-store"));
    response
}

/// Multi-owner Rust path for the daily Vercel Cron release sync
/// (`GET /api/v2/cron/release-sync`, #5958). Every owner with an enabled release
/// source is synced through the same per-user core as the authenticated HTTP
/// endpoint, with independent per-owner failure isolation, a transaction-scoped
/// advisory lock against overlapping invocations, and a wall-clock budget.
pub async fn scheduled_release_sync_cron(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let secret = std::env::var("CRON_SECRET").ok();
    run_scheduled_release_sync(&state, &headers, secret.as_deref(), CRON_MAX_DURATION).await
}

/// Scheduled run body with the secret and wall-clock budget injected, so tests
/// never mutate global environment state and can exercise the truncation
/// branch directly. The production handler supplies `CRON_SECRET` and
/// `CRON_MAX_DURATION`; the latter mirrors Python's `max_duration_seconds`.
async fn run_scheduled_release_sync(
    state: &Arc<AppState>,
    headers: &HeaderMap,
    secret: Option<&str>,
    max_duration: Duration,
) -> Result<Response, ApiError> {
    cron_authorize(headers, secret)?;

    let started = Instant::now();
    let as_of = Utc::now();
    let as_of_text = format_synced_at(as_of);

    // Hold the advisory lock on a dedicated connection for the entire run. The
    // per-owner syncs use their own pooled connections and transactions, so one
    // owner's failure cannot roll back work already committed for another.
    let mut lock_connection = db::checkout(state).await?;
    let lock_transaction = lock_connection
        .build_transaction()
        .start()
        .await
        .map_err(db::query_error)?;
    let acquired: bool = lock_transaction
        .query_one(
            "SELECT pg_try_advisory_xact_lock($1)",
            &[&RELEASE_SYNC_CRON_LOCK_KEY],
        )
        .await
        .map_err(db::query_error)?
        .get(0);

    if !acquired {
        lock_transaction.rollback().await.map_err(db::query_error)?;
        let mut result = ScheduledSyncReport::new("already_running", as_of_text, 0);
        result.duration_ms = started.elapsed().as_millis() as i64;
        return Ok(scheduled_response(ScheduledSyncResponse {
            success: result.success(),
            status: result.status,
            message: "Release sync skipped: another scheduled run is already active".to_string(),
            result,
        }));
    }

    let owner_rows = lock_transaction
        .query(
            "SELECT DISTINCT l.user_id \
             FROM reading_plan_release_sources rps \
             JOIN custom_cbl_lists l ON l.id = rps.custom_cbl_list_id \
             WHERE rps.enabled = TRUE ORDER BY l.user_id",
            &[],
        )
        .await
        .map_err(db::query_error)?;
    let owner_ids: Vec<i32> = owner_rows.iter().map(|row| row.get(0)).collect();

    let mut report = ScheduledSyncReport::new("completed", as_of_text, owner_ids.len() as i32);
    for (index, user_id) in owner_ids.into_iter().enumerate() {
        if started.elapsed() >= max_duration {
            report.truncated = true;
            report.users_deferred = report.users_total.saturating_sub(index as i32);
            break;
        }
        match sync_released_issues_for_user(state, user_id, as_of).await {
            Ok(user_report) => {
                report.users_processed += 1;
                report.merge(&user_report);
            }
            Err(error) => {
                report.users_failed += 1;
                report.user_failures.push(ScheduledUserFailure {
                    user_id,
                    error: format!("User sync failed: {}", error.detail()),
                });
            }
        }
    }
    lock_transaction.commit().await.map_err(db::query_error)?;
    report.duration_ms = started.elapsed().as_millis() as i64;

    let message = format!(
        "Scheduled release sync completed: {} users processed, {} created, {} reused, {} sources failed, {} users deferred",
        report.users_processed,
        report.created_issues,
        report.reused_issues,
        report.failed_sources,
        report.users_deferred
    );
    Ok(scheduled_response(ScheduledSyncResponse {
        success: report.success(),
        status: report.status,
        message,
        result: report,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{config::Config, test_support::DB_LOCK};
    use axum::{extract::State, http::StatusCode};
    use serde_json::Value;
    use std::sync::Arc;

    async fn test_state() -> Arc<AppState> {
        test_state_with_pool(2).await
    }

    async fn test_state_with_pool(pool_size: usize) -> Arc<AppState> {
        let url = crate::test_support::database_url().await;
        let config = Config::from_lookup(|name| match name {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some("synthetic-reading-plan-sync-test".into()),
            "RUST_ROLL_POOL_SIZE" => Some(pool_size.to_string()),
            _ => None,
        })
        .expect("reading-plan-sync test config");
        Arc::new(AppState::new(config).expect("reading-plan-sync test state"))
    }

    #[tokio::test]
    async fn get_sync_status_returns_empty_for_user_without_sources() {
        let _guard = DB_LOCK.lock().await;
        let state = test_state().await;
        crate::test_support::reset(&state).await;

        let connection = crate::db::checkout(&state).await.expect("seed connection");
        connection
            .execute(
                "INSERT INTO users (id, username) VALUES ($1, $2)",
                &[&77_i32, &"reader-77"],
            )
            .await
            .expect("seed user");
        drop(connection);

        let Json(response) = get_sync_status(State(state.clone()), AuthenticatedUser::for_test(77))
            .await
            .expect("get sync status");

        assert_eq!(response.total_sources, 0);
        assert_eq!(response.enabled_sources, 0);
        assert!(response.sources.is_empty());
    }

    #[test]
    fn format_synced_at_matches_python_datetime_json() {
        let whole_second = DateTime::from_timestamp(1_704_164_645, 0).expect("whole second");
        assert_eq!(format_synced_at(whole_second), "2024-01-02T03:04:05Z");

        let with_micros = DateTime::from_timestamp(1_704_164_645, 123_456_000).expect("micros");
        assert_eq!(format_synced_at(with_micros), "2024-01-02T03:04:05.123456Z");
    }

    fn cron_headers(secret: &str) -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert(
            "authorization",
            HeaderValue::from_str(&format!("Bearer {secret}")).expect("valid header"),
        );
        headers
    }

    #[test]
    fn cron_authorize_fails_closed_without_a_usable_secret() {
        assert_eq!(
            cron_authorize(&HeaderMap::new(), None)
                .expect_err("missing secret")
                .status(),
            StatusCode::SERVICE_UNAVAILABLE
        );
        assert_eq!(
            cron_authorize(&HeaderMap::new(), Some("a-very-secret-value"))
                .expect_err("missing header")
                .status(),
            StatusCode::UNAUTHORIZED
        );
        let mut wrong = HeaderMap::new();
        wrong.insert(
            "authorization",
            HeaderValue::from_static("Bearer not-the-secret"),
        );
        assert_eq!(
            cron_authorize(&wrong, Some("a-very-secret-value"))
                .expect_err("wrong secret")
                .status(),
            StatusCode::UNAUTHORIZED
        );
        cron_authorize(
            &cron_headers("a-very-secret-value"),
            Some("a-very-secret-value"),
        )
        .expect("matching secret");
    }

    #[test]
    fn cron_authorize_accepts_case_insensitive_bearer_scheme() {
        for header in [
            "bearer a-very-secret-value",
            "BEARER a-very-secret-value",
            "Bearer a-very-secret-value",
        ] {
            let mut headers = HeaderMap::new();
            headers.insert("authorization", HeaderValue::from_static(header));
            cron_authorize(&headers, Some("a-very-secret-value"))
                .expect("case-insensitive bearer scheme");
        }
    }

    #[test]
    fn cron_authorize_rejects_placeholder_secrets_as_unconfigured() {
        // Parity with Python `usable_cron_secret`: every placeholder (and its
        // case / whitespace variants) is "not configured" -> 503, never a
        // bearer rejection. See `app/config.py::_usable_secret`.
        for placeholder in [
            "",
            "   ",
            "[SENSITIVE]",
            "  [SENSITIVE]  ",
            "<redacted>",
            "<REDACTED>",
            "redacted",
            "REDACTED",
            "undefined",
            "UNDEFINED",
            "null",
            "NULL",
        ] {
            let headers = cron_headers("a-very-secret-value");
            assert_eq!(
                cron_authorize(&headers, Some(placeholder))
                    .expect_err("placeholder secret must be treated as unconfigured")
                    .status(),
                StatusCode::SERVICE_UNAVAILABLE,
                "placeholder: {placeholder:?}"
            );
        }
    }

    #[test]
    fn cron_authorize_accepts_valid_secret_and_rejects_wrong_bearer() {
        let secret = "a-very-secret-value";
        cron_authorize(&cron_headers(secret), Some(secret)).expect("valid bearer");
        assert_eq!(
            cron_authorize(&cron_headers("not-the-secret"), Some(secret))
                .expect_err("wrong bearer")
                .status(),
            StatusCode::UNAUTHORIZED
        );
    }

    async fn seed_cron_owner(connection: &deadpool_postgres::Client, user_id: i32) {
        let list_id = 1_000 + user_id;
        let thread_id = 2_000 + user_id;
        let identity_id = 3_000 + user_id;
        let source_id = 4_000 + user_id;
        let external_id = 7_400 + user_id;
        connection
            .batch_execute(&format!(
                "INSERT INTO users (id, username) VALUES ({user_id}, 'cron-owner-{user_id}');
                 INSERT INTO threads (id, title, issues_remaining, queue_position, status, user_id, created_at)
                 VALUES ({thread_id}, 'Cron thread', 0, 1, 'active', {user_id}, NOW());
                 INSERT INTO custom_cbl_lists
                   (id, user_id, name, mode, created_at, updated_at)
                 VALUES ({list_id}, {user_id}, 'Cron list', 'loose', NOW(), NOW());
                 INSERT INTO external_identities
                   (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
                 VALUES ({identity_id}, 'comicvine', 'series', '4050-{external_id}', '{{}}'::json, NOW(), NOW());
                 INSERT INTO reading_plan_release_sources
                   (id, custom_cbl_list_id, thread_id, external_identity_id, enabled, created_at, updated_at)
                 VALUES ({source_id}, {list_id}, {thread_id}, {identity_id}, TRUE, NOW(), NOW());"
            ))
            .await
            .expect("seed cron owner");
    }

    const LIST_SYNC_USER_ID: i32 = 3874;
    const LIST_SYNC_THREAD_ID: i32 = 387_400;
    const LIST_SYNC_PLAN_ID: i32 = 387_420;
    const LIST_SYNC_LIST_ID: i32 = 387_430;
    const LIST_SYNC_SOURCE_ID: i32 = 387_440;
    const LIST_SYNC_FIRST_ISSUE_ID: i32 = 387_401;
    const LIST_SYNC_SECOND_ISSUE_ID: i32 = 387_402;

    fn list_sync_rosters() -> Value {
        serde_json::json!({
            "3874": [
                {"id": "9001", "issue_number": "1", "store_date": "2024-01-01"},
                {"id": "9002", "issue_number": "2", "store_date": "2024-01-02"},
                {"id": "9003", "issue_number": "3", "store_date": "2024-01-03"}
            ]
        })
    }

    fn list_sync_as_of() -> DateTime<Utc> {
        DateTime::parse_from_rfc3339("2024-02-01T00:00:00Z")
            .expect("release boundary")
            .with_timezone(&Utc)
    }

    /// Full content of the three legacy Plan tables, ordered so any insert,
    /// update, reassignment or delete shows up as a changed snapshot.
    async fn legacy_plan_snapshot(
        connection: &deadpool_postgres::Client,
    ) -> (String, String, String) {
        let plans: String = connection
            .query_one(
                "SELECT COALESCE(jsonb_agg(to_jsonb(t) ORDER BY t.id), '[]'::jsonb)::text
                 FROM continuity_plans t",
                &[],
            )
            .await
            .expect("continuity_plans snapshot")
            .get(0);
        let issues: String = connection
            .query_one(
                "SELECT COALESCE(jsonb_agg(to_jsonb(t) ORDER BY t.plan_id, t.occurrence_id), '[]'::jsonb)::text
                 FROM reading_plan_issues t",
                &[],
            )
            .await
            .expect("reading_plan_issues snapshot")
            .get(0);
        let sources: String = connection
            .query_one(
                "SELECT COALESCE(jsonb_agg(to_jsonb(t) ORDER BY t.id), '[]'::jsonb)::text
                 FROM reading_plan_sources t",
                &[],
            )
            .await
            .expect("reading_plan_sources snapshot")
            .get(0);
        (plans, issues, sources)
    }

    async fn seed_list_sync_fixture(connection: &deadpool_postgres::Client, cycle: bool) {
        let first_position = if cycle { 2 } else { 1 };
        let first_gate = if cycle { "none" } else { "hold" };
        let first_skipped = !cycle;
        connection
            .batch_execute(&format!(
                "INSERT INTO users (id, username) VALUES ({LIST_SYNC_USER_ID}, 'list-sync-owner');
                 INSERT INTO threads
                   (id, user_id, title, issues_remaining, queue_position, status,
                    total_issues, next_unread_issue_id, reading_progress, last_rating)
                 VALUES ({LIST_SYNC_THREAD_ID}, {LIST_SYNC_USER_ID}, 'List sync',
                         0, 1, 'active', 1, NULL, 'completed', 4.5);
                 INSERT INTO issues (id, thread_id, issue_number, status, read_at, created_at, position)
                 VALUES ({LIST_SYNC_FIRST_ISSUE_ID}, {LIST_SYNC_THREAD_ID}, '1', 'read',
                         '2024-01-01T00:00:00Z', NOW(), {first_position});
                 INSERT INTO continuity_plans
                   (id, user_id, name, ordering_mode, nodes_json, lanes_json, created_at, updated_at)
                 VALUES ({LIST_SYNC_PLAN_ID}, {LIST_SYNC_USER_ID}, 'Legacy plan', 'informational',
                         '[{{\"id\":\"legacy-sentinel\",\"node_type\":\"thread\",\"ref_id\":{LIST_SYNC_THREAD_ID},\"lane_id\":\"legacy\",\"position\":0}}]'::json,
                         '[]'::json, NOW(), NOW());
                 INSERT INTO reading_plan_issues
                   (plan_id, occurrence_id, issue_id, lane_id, display_position, label)
                 VALUES ({LIST_SYNC_PLAN_ID}, 'legacy-occurrence', {LIST_SYNC_FIRST_ISSUE_ID},
                         'legacy', 0, 'Legacy membership');
                 INSERT INTO reading_plan_sources
                   (plan_id, raw_source_path, recorded_at)
                 VALUES ({LIST_SYNC_PLAN_ID}, 'custom-cbl:387430', NOW());
                 INSERT INTO custom_cbl_lists
                   (id, user_id, name, description, mode, created_at, updated_at)
                 VALUES ({LIST_SYNC_LIST_ID}, {LIST_SYNC_USER_ID}, 'Authoritative list', NULL,
                         'strict', NOW(), NOW());
                 INSERT INTO custom_cbl_entries
                   (list_id, issue_id, position, created_at, is_checkpoint, gate, skipped)
                 VALUES ({LIST_SYNC_LIST_ID}, {LIST_SYNC_FIRST_ISSUE_ID}, 7, NOW(), FALSE,
                         '{first_gate}', {first_skipped});
                 INSERT INTO external_identities
                   (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
                 VALUES (387410, 'comicvine', 'series', '4050-3874', '{{}}'::json, NOW(), NOW()),
                        (387411, 'comicvine', 'issue', '9001', '{{}}'::json, NOW(), NOW());
                 INSERT INTO thread_external_series_mappings
                   (thread_id, external_identity_id, status, created_at, updated_at)
                 VALUES ({LIST_SYNC_THREAD_ID}, 387410, 'confirmed', NOW(), NOW());
                 INSERT INTO issue_external_identity_mappings
                   (issue_id, external_identity_id, status, evidence_json, created_at, updated_at)
                 VALUES ({LIST_SYNC_FIRST_ISSUE_ID}, 387411, 'confirmed', '{{}}'::json, NOW(), NOW());
                 INSERT INTO reading_plan_release_sources
                   (id, plan_id, custom_cbl_list_id, thread_id, external_identity_id,
                    enabled, created_at, updated_at)
                 VALUES ({LIST_SYNC_SOURCE_ID}, NULL, {LIST_SYNC_LIST_ID},
                         {LIST_SYNC_THREAD_ID}, 387410, TRUE, NOW(), NOW());"
            ))
            .await
            .expect("seed list-sync fixture");

        if cycle {
            connection
                .batch_execute(&format!(
                    "INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
                     VALUES ({LIST_SYNC_SECOND_ISSUE_ID}, {LIST_SYNC_THREAD_ID}, '2', 'unread', NOW(), 1);
                     INSERT INTO external_identities
                       (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
                     VALUES (387412, 'comicvine', 'issue', '9002', '{{}}'::json, NOW(), NOW());
                     INSERT INTO issue_external_identity_mappings
                       (issue_id, external_identity_id, status, evidence_json, created_at, updated_at)
                     VALUES ({LIST_SYNC_SECOND_ISSUE_ID}, 387412, 'confirmed', '{{}}'::json, NOW(), NOW());
                     INSERT INTO dependencies
                       (source_issue_id, target_issue_id, origin, created_at)
                     VALUES ({LIST_SYNC_SECOND_ISSUE_ID}, {LIST_SYNC_FIRST_ISSUE_ID}, 'reader', NOW());"
                ))
                .await
                .expect("seed projected cycle");
        }
    }

    #[tokio::test]
    async fn linked_list_sync_appends_idempotently_without_rewriting_existing_membership() {
        let _guard = DB_LOCK.lock().await;
        let state = test_state().await;
        crate::test_support::reset(&state).await;
        let connection = crate::db::checkout(&state).await.expect("seed connection");
        seed_list_sync_fixture(&connection, false).await;
        let legacy_before = legacy_plan_snapshot(&connection).await;
        drop(connection);

        let report = sync_released_issues_for_user_with_rosters(
            &state,
            LIST_SYNC_USER_ID,
            list_sync_as_of(),
            Some(list_sync_rosters()),
        )
        .await
        .expect("linked list sync");
        assert_eq!(report.failed_sources, 0);
        assert_eq!(report.created_issues, 2);
        assert_eq!(report.reused_issues, 1);

        let connection = crate::db::checkout(&state)
            .await
            .expect("verify connection");
        let entries = connection
            .query(
                "SELECT issue_id, position, gate, skipped FROM custom_cbl_entries \
                 WHERE list_id = $1 ORDER BY position",
                &[&LIST_SYNC_LIST_ID],
            )
            .await
            .expect("list entries");
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0].get::<_, i32>(0), LIST_SYNC_FIRST_ISSUE_ID);
        assert_eq!(entries[0].get::<_, i32>(1), 7);
        assert_eq!(entries[0].get::<_, String>(2), "hold");
        assert!(entries[0].get::<_, bool>(3));
        assert_eq!(entries[1].get::<_, i32>(1), 8);
        assert_eq!(entries[1].get::<_, String>(2), "none");
        assert!(!entries[1].get::<_, bool>(3));
        assert_eq!(entries[2].get::<_, i32>(1), 9);
        assert_eq!(entries[2].get::<_, String>(2), "none");
        assert!(!entries[2].get::<_, bool>(3));
        let second_issue_id: i32 = connection
            .query_one(
                "SELECT id FROM issues WHERE thread_id = $1 AND issue_number = '2'",
                &[&LIST_SYNC_THREAD_ID],
            )
            .await
            .expect("created issue")
            .get(0);
        assert_eq!(entries[1].get::<_, i32>(0), second_issue_id);
        let third_issue_id: i32 = connection
            .query_one(
                "SELECT id FROM issues WHERE thread_id = $1 AND issue_number = '3'",
                &[&LIST_SYNC_THREAD_ID],
            )
            .await
            .expect("second created issue")
            .get(0);
        assert_eq!(entries[2].get::<_, i32>(0), third_issue_id);

        assert_eq!(
            legacy_plan_snapshot(&connection).await,
            legacy_before,
            "release sync must not create, update or reassign legacy Plan storage"
        );
        let preserved_read: bool = connection
            .query_one(
                "SELECT i.status = 'read' AND i.read_at = '2024-01-01T00:00:00Z' \
                        AND t.last_rating = 4.5 \
                 FROM issues i JOIN threads t ON t.id = i.thread_id WHERE i.id = $1",
                &[&LIST_SYNC_FIRST_ISSUE_ID],
            )
            .await
            .expect("existing read progress")
            .get(0);
        assert!(
            preserved_read,
            "sync must not change existing read progress or rating"
        );
        let issue_order: Vec<String> = connection
            .query(
                "SELECT issue_number FROM issues WHERE thread_id = $1 ORDER BY position, id",
                &[&LIST_SYNC_THREAD_ID],
            )
            .await
            .expect("thread issue order")
            .into_iter()
            .map(|row| row.get(0))
            .collect();
        assert_eq!(
            issue_order,
            vec!["1", "2", "3"],
            "released issues must stay in natural issue order"
        );
        let source_row = connection
            .query_one(
                "SELECT custom_cbl_list_id, last_synced_at IS NOT NULL \
                 FROM reading_plan_release_sources WHERE id = $1",
                &[&LIST_SYNC_SOURCE_ID],
            )
            .await
            .expect("release source provenance");
        assert_eq!(
            source_row.get::<_, i32>(0),
            LIST_SYNC_LIST_ID,
            "the subscription keeps its canonical list provenance"
        );
        assert!(source_row.get::<_, bool>(1));
        drop(connection);

        let mut retry_rosters = list_sync_rosters();
        retry_rosters["3874"]
            .as_array_mut()
            .expect("retry roster array")
            .push(serde_json::json!({
                "id": "9001",
                "issue_number": "1",
                "store_date": "2024-01-01"
            }));
        let retry = sync_released_issues_for_user_with_rosters(
            &state,
            LIST_SYNC_USER_ID,
            list_sync_as_of(),
            Some(retry_rosters),
        )
        .await
        .expect("idempotent retry");
        assert_eq!(retry.failed_sources, 0);
        assert_eq!(retry.created_issues, 0);
        assert_eq!(retry.reused_issues, 4);
        let connection = crate::db::checkout(&state).await.expect("retry connection");
        let entry_count: i64 = connection
            .query_one(
                "SELECT count(*) FROM custom_cbl_entries WHERE list_id = $1",
                &[&LIST_SYNC_LIST_ID],
            )
            .await
            .expect("retry entries")
            .get(0);
        let issue_count: i64 = connection
            .query_one(
                "SELECT count(*) FROM issues WHERE thread_id = $1",
                &[&LIST_SYNC_THREAD_ID],
            )
            .await
            .expect("retry issues")
            .get(0);
        assert_eq!((entry_count, issue_count), (3, 3));
    }

    /// #6509: release backfill fingerprints PRE-append entries only.
    /// Legacy list with 1 entry + 2 released -> definition holds the 1
    /// authored entry; empty legacy list -> no definition at all. Legacy
    /// Plan storage untouched in both phases.
    #[tokio::test]
    async fn release_append_backfills_shared_definition_link_6509() {
        let _guard = DB_LOCK.lock().await;
        let state = test_state().await;
        let link_sql = "INSERT INTO cbl_sources (id, repository, revision_sha, synced_at, created_at, updated_at) VALUES (387450, 'repo', 'rev-3874', NOW(), NOW(), NOW()); INSERT INTO cbl_source_lists (id, source_id, source_path, name, declared_issue_count, content_hash, revision_sha, active, created_at, updated_at) VALUES (387451, 387450, 'DC/Test/3874.cbl', 'Sync Source', 3, 'h-3874', 'rev-3874', TRUE, NOW(), NOW()); INSERT INTO custom_cbl_source_links (user_id, cbl_source_list_id, custom_cbl_list_id, source_revision_sha, source_content_hash, created_at, updated_at) VALUES (3874, 387451, 387430, 'rev-3874', 'h-3874', NOW(), NOW());";
        async fn count(conn: &deadpool_postgres::Client, sql: &str, list: Option<i32>) -> i64 {
            match list {
                Some(v) => conn.query_one(sql, &[&v]).await.expect("count").get(0),
                None => conn.query_one(sql, &[]).await.expect("count").get(0),
            }
        }
        async fn counts(conn: &deadpool_postgres::Client) -> (i64, i64, i64, i64) {
            (
                count(conn, "SELECT count(*) FROM custom_cbl_entries WHERE list_id = $1", Some(LIST_SYNC_LIST_ID)).await,
                count(conn, "SELECT count(*) FROM global_cbl_definitions WHERE source_cbl_source_list_id = 387451", None).await,
                count(conn, "SELECT count(*) FROM global_cbl_definition_adoptions WHERE custom_cbl_list_id = $1", Some(LIST_SYNC_LIST_ID)).await,
                count(conn, "SELECT count(*) FROM global_cbl_definition_entries e JOIN global_cbl_definition_adoptions a ON a.definition_id = e.definition_id WHERE a.custom_cbl_list_id = $1", Some(LIST_SYNC_LIST_ID)).await,
            )
        }
        // Phase 1: one pre-existing entry; two released appends stay personal.
        crate::test_support::reset(&state).await;
        let connection = crate::db::checkout(&state).await.expect("seed connection");
        seed_list_sync_fixture(&connection, false).await;
        connection
            .batch_execute(link_sql)
            .await
            .expect("legacy link");
        let legacy_before = legacy_plan_snapshot(&connection).await;
        drop(connection);
        for _ in 0..2 {
            let report = sync_released_issues_for_user_with_rosters(
                &state,
                LIST_SYNC_USER_ID,
                list_sync_as_of(),
                Some(list_sync_rosters()),
            )
            .await
            .expect("release sync");
            assert_eq!(report.failed_sources, 0, "{report:?}");
        }
        let connection = crate::db::checkout(&state)
            .await
            .expect("verify connection");
        assert_eq!(
            counts(&connection).await,
            (3, 1, 1, 1),
            "entries, definitions, links, def entries (authored only)"
        );
        assert_eq!(legacy_plan_snapshot(&connection).await, legacy_before);
        drop(connection);
        // Phase 2: empty receiving list -> appends land, no definition created.
        crate::test_support::reset(&state).await;
        let connection = crate::db::checkout(&state).await.expect("seed connection");
        seed_list_sync_fixture(&connection, false).await;
        connection
            .batch_execute(&format!(
                "DELETE FROM custom_cbl_entries WHERE list_id = {LIST_SYNC_LIST_ID}; {link_sql}"
            ))
            .await
            .expect("legacy link empty");
        let legacy_before = legacy_plan_snapshot(&connection).await;
        drop(connection);
        let report = sync_released_issues_for_user_with_rosters(
            &state,
            LIST_SYNC_USER_ID,
            list_sync_as_of(),
            Some(list_sync_rosters()),
        )
        .await
        .expect("release sync");
        assert_eq!(report.failed_sources, 0, "{report:?}");
        let connection = crate::db::checkout(&state)
            .await
            .expect("verify connection");
        assert_eq!(
            counts(&connection).await,
            (3, 0, 0, 0),
            "empty pre-append list stays unlinked"
        );
        assert_eq!(legacy_plan_snapshot(&connection).await, legacy_before);
    }

    /// A provider roster can arrive out of reading order. Reused released
    /// issues must still append to the subscribed canonical list in the
    /// thread's natural issue order.
    #[tokio::test]
    async fn linked_list_sync_appends_reused_issues_in_natural_order() {
        let _guard = DB_LOCK.lock().await;
        let state = test_state().await;
        crate::test_support::reset(&state).await;
        let connection = crate::db::checkout(&state).await.expect("seed connection");
        seed_list_sync_fixture(&connection, false).await;
        connection
            .batch_execute(&format!(
                "INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
                 VALUES ({LIST_SYNC_SECOND_ISSUE_ID}, {LIST_SYNC_THREAD_ID}, '2', 'unread', NOW(), 2),
                        (387403, {LIST_SYNC_THREAD_ID}, '3', 'unread', NOW(), 3);
                 INSERT INTO external_identities
                   (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
                 VALUES (387412, 'comicvine', 'issue', '9002', '{{}}'::json, NOW(), NOW()),
                        (387413, 'comicvine', 'issue', '9003', '{{}}'::json, NOW(), NOW());
                 INSERT INTO issue_external_identity_mappings
                   (issue_id, external_identity_id, status, evidence_json, created_at, updated_at)
                 VALUES ({LIST_SYNC_SECOND_ISSUE_ID}, 387412, 'confirmed', '{{}}'::json, NOW(), NOW()),
                        (387403, 387413, 'confirmed', '{{}}'::json, NOW(), NOW());"
            ))
            .await
            .expect("seed existing released issues");
        drop(connection);

        let mut rosters = list_sync_rosters();
        rosters["3874"] = serde_json::json!([
            {"id": "9003", "issue_number": "3", "store_date": "2024-01-03"},
            {"id": "9001", "issue_number": "1", "store_date": "2024-01-01"},
            {"id": "9002", "issue_number": "2", "store_date": "2024-01-02"}
        ]);
        let report = sync_released_issues_for_user_with_rosters(
            &state,
            LIST_SYNC_USER_ID,
            list_sync_as_of(),
            Some(rosters),
        )
        .await
        .expect("out-of-order roster sync");
        assert_eq!(report.failed_sources, 0);
        assert_eq!(report.created_issues, 0);
        assert_eq!(report.reused_issues, 3);

        let connection = crate::db::checkout(&state)
            .await
            .expect("verify connection");
        let list_order: Vec<String> = connection
            .query(
                "SELECT i.issue_number FROM custom_cbl_entries e \
                 JOIN issues i ON i.id = e.issue_id \
                 WHERE e.list_id = $1 ORDER BY e.position, e.id",
                &[&LIST_SYNC_LIST_ID],
            )
            .await
            .expect("list order")
            .into_iter()
            .map(|row| row.get(0))
            .collect();
        assert_eq!(list_order, vec!["1", "2", "3"]);
    }

    #[tokio::test]
    async fn detached_legacy_release_source_cannot_execute_or_mutate_plan() {
        let _guard = DB_LOCK.lock().await;
        let state = test_state().await;
        crate::test_support::reset(&state).await;
        let connection = crate::db::checkout(&state).await.expect("seed connection");
        seed_list_sync_fixture(&connection, false).await;
        connection
            .execute(
                "UPDATE reading_plan_release_sources SET custom_cbl_list_id = NULL WHERE id = $1",
                &[&LIST_SYNC_SOURCE_ID],
            )
            .await
            .expect("detach legacy source");
        let before = legacy_plan_snapshot(&connection).await;
        drop(connection);

        let report = sync_released_issues_for_user_with_rosters(
            &state,
            LIST_SYNC_USER_ID,
            list_sync_as_of(),
            Some(list_sync_rosters()),
        )
        .await
        .expect("detached sources are ignored");
        assert_eq!(report.total_sources, 0);
        assert_eq!(report.enabled_sources, 0);
        assert_eq!(report.created_issues, 0);
        assert_eq!(report.reused_issues, 0);
        let connection = crate::db::checkout(&state)
            .await
            .expect("verify connection");
        assert_eq!(
            legacy_plan_snapshot(&connection).await,
            before,
            "an ignored source must not touch legacy Plan storage"
        );
        let issue_count: i64 = connection
            .query_one(
                "SELECT count(*) FROM issues WHERE thread_id = $1",
                &[&LIST_SYNC_THREAD_ID],
            )
            .await
            .expect("issue count")
            .get(0);
        assert_eq!(issue_count, 1);
        let entry_count: i64 = connection
            .query_one(
                "SELECT count(*) FROM custom_cbl_entries WHERE list_id = $1",
                &[&LIST_SYNC_LIST_ID],
            )
            .await
            .expect("list entries")
            .get(0);
        assert_eq!(entry_count, 1);
        let unsynced: bool = connection
            .query_one(
                "SELECT last_synced_at IS NULL FROM reading_plan_release_sources WHERE id = $1",
                &[&LIST_SYNC_SOURCE_ID],
            )
            .await
            .expect("untouched source")
            .get(0);
        assert!(unsynced);
    }

    #[tokio::test]
    async fn linked_list_sync_serializes_with_sibling_list_writer() {
        let _guard = DB_LOCK.lock().await;
        let state = test_state_with_pool(4).await;
        crate::test_support::reset(&state).await;
        let connection = crate::db::checkout(&state).await.expect("seed connection");
        seed_list_sync_fixture(&connection, false).await;
        drop(connection);

        let mut holder = state.pool.get().await.expect("lock holder");
        let observer = state.pool.get().await.expect("lock observer");
        let hold = holder.transaction().await.expect("lock transaction");
        let queue_lock_namespace = 699001_i32;
        hold.execute(
            "SELECT pg_advisory_xact_lock($1, $2)",
            &[&queue_lock_namespace, &LIST_SYNC_USER_ID],
        )
        .await
        .expect("hold sibling reader lock");

        let sync = {
            let state = state.clone();
            tokio::spawn(async move {
                sync_released_issues_for_user_with_rosters(
                    &state,
                    LIST_SYNC_USER_ID,
                    list_sync_as_of(),
                    Some(list_sync_rosters()),
                )
                .await
            })
        };

        let sibling = {
            let state = state.clone();
            tokio::spawn(async move {
                let mut connection = state.pool.get().await.expect("sibling connection");
                let transaction = connection.transaction().await.expect("sibling transaction");
                transaction
                    .execute(
                        "SELECT pg_advisory_xact_lock($1, $2)",
                        &[&queue_lock_namespace, &LIST_SYNC_USER_ID],
                    )
                    .await
                    .expect("sibling reader lock");
                transaction
                    .execute(
                        "UPDATE custom_cbl_lists SET description = $1 WHERE id = $2",
                        &[&"concurrent sibling writer", &LIST_SYNC_LIST_ID],
                    )
                    .await
                    .expect("sibling list update");
                transaction.commit().await.expect("sibling commit");
            })
        };

        let mut observed_waiters = false;
        for _ in 0..1_000_000 {
            let waiters: i64 = observer
                .query_one(
                    "SELECT count(*) FROM pg_locks \
                     WHERE locktype = 'advisory' AND NOT granted \
                       AND classid::int = $1 AND objid::int = $2",
                    &[&queue_lock_namespace, &LIST_SYNC_USER_ID],
                )
                .await
                .expect("inspect reader lock waiters")
                .get(0);
            if waiters >= 2 {
                observed_waiters = true;
                break;
            }
            tokio::task::yield_now().await;
        }
        hold.commit().await.expect("release sibling reader lock");
        assert!(
            observed_waiters,
            "release sync and its sibling list writer must both take the reader lock first"
        );

        let (report, sibling) = tokio::join!(sync, sibling);
        sibling.expect("sibling writer task");
        let report = report
            .expect("sync task")
            .expect("serialized linked list sync");
        assert_eq!(report.failed_sources, 0);
        assert_eq!(report.created_issues, 2);
        let description: Option<String> = observer
            .query_one(
                "SELECT description FROM custom_cbl_lists WHERE id = $1",
                &[&LIST_SYNC_LIST_ID],
            )
            .await
            .expect("sibling update persisted")
            .get(0);
        assert_eq!(description.as_deref(), Some("concurrent sibling writer"));
    }

    #[tokio::test]
    async fn linked_list_sync_rolls_back_a_projected_cycle_and_preserves_plan_json() {
        let _guard = DB_LOCK.lock().await;
        let state = test_state().await;
        crate::test_support::reset(&state).await;
        let connection = crate::db::checkout(&state).await.expect("seed connection");
        seed_list_sync_fixture(&connection, true).await;
        let legacy_before = legacy_plan_snapshot(&connection).await;
        drop(connection);

        let report = sync_released_issues_for_user_with_rosters(
            &state,
            LIST_SYNC_USER_ID,
            list_sync_as_of(),
            Some(list_sync_rosters()),
        )
        .await
        .expect("cycle is isolated to its source");
        assert_eq!(report.failed_sources, 1);
        assert_eq!(report.successful_sources, 0);
        assert!(report.failures[0].error.contains("cycle validation failed"));

        let connection = crate::db::checkout(&state)
            .await
            .expect("verify connection");
        let entries = connection
            .query(
                "SELECT issue_id, position, gate, skipped FROM custom_cbl_entries \
                 WHERE list_id = $1 ORDER BY position",
                &[&LIST_SYNC_LIST_ID],
            )
            .await
            .expect("rolled-back entries");
        assert_eq!(entries.len(), 1, "the cyclic append must roll back");
        assert_eq!(entries[0].get::<_, i32>(0), LIST_SYNC_FIRST_ISSUE_ID);
        assert_eq!(entries[0].get::<_, i32>(1), 7);
        assert_eq!(
            legacy_plan_snapshot(&connection).await,
            legacy_before,
            "a rolled-back sync must not touch legacy Plan storage"
        );
        let unsynced: bool = connection
            .query_one(
                "SELECT last_synced_at IS NULL FROM reading_plan_release_sources WHERE id = $1",
                &[&LIST_SYNC_SOURCE_ID],
            )
            .await
            .expect("rollback sync timestamp")
            .get(0);
        assert!(
            unsynced,
            "a rolled-back source must not record a successful sync"
        );
    }

    #[tokio::test]
    async fn scheduled_sync_processes_every_enabled_owner() {
        let _guard = DB_LOCK.lock().await;
        let state = test_state().await;
        crate::test_support::reset(&state).await;
        let connection = crate::db::checkout(&state).await.expect("seed connection");
        seed_cron_owner(&connection, 1).await;
        seed_cron_owner(&connection, 2).await;
        drop(connection);

        let response = run_scheduled_release_sync(
            &state,
            &cron_headers("a-very-secret-value"),
            Some("a-very-secret-value"),
            CRON_MAX_DURATION,
        )
        .await
        .expect("scheduled sync response");

        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()["cache-control"], "no-store");
        let bytes = axum::body::to_bytes(response.into_body(), 2_000_000)
            .await
            .expect("response body");
        let payload: Value = serde_json::from_slice(&bytes).expect("json payload");
        assert_eq!(payload["status"], "completed");
        assert_eq!(payload["result"]["users_total"], 2);
        assert_eq!(payload["result"]["users_processed"], 2);
        assert_eq!(payload["result"]["users_failed"], 0);
    }

    #[tokio::test]
    async fn scheduled_sync_already_running_is_a_successful_noop() {
        let _guard = DB_LOCK.lock().await;
        let state = test_state().await;
        crate::test_support::reset(&state).await;
        let mut holder = crate::db::checkout(&state).await.expect("lock holder");
        let transaction = holder
            .build_transaction()
            .start()
            .await
            .expect("lock transaction");
        let acquired: bool = transaction
            .query_one(
                "SELECT pg_try_advisory_xact_lock($1)",
                &[&RELEASE_SYNC_CRON_LOCK_KEY],
            )
            .await
            .expect("acquire lock")
            .get(0);
        assert!(acquired);

        let response = run_scheduled_release_sync(
            &state,
            &cron_headers("a-very-secret-value"),
            Some("a-very-secret-value"),
            CRON_MAX_DURATION,
        )
        .await
        .expect("scheduled sync response");

        assert_eq!(response.status(), StatusCode::OK);
        let bytes = axum::body::to_bytes(response.into_body(), 2_000_000)
            .await
            .expect("response body");
        let payload: Value = serde_json::from_slice(&bytes).expect("json payload");
        assert_eq!(payload["status"], "already_running");
        assert_eq!(payload["success"], true);
        transaction.rollback().await.expect("release lock");
    }

    #[tokio::test]
    async fn scheduled_sync_reports_truncation_when_budget_exhausted() {
        let _guard = DB_LOCK.lock().await;
        let state = test_state().await;
        crate::test_support::reset(&state).await;
        let connection = crate::db::checkout(&state).await.expect("seed connection");
        seed_cron_owner(&connection, 1).await;
        seed_cron_owner(&connection, 2).await;
        drop(connection);

        // A zero budget is exhausted at the very first owner check, so the run
        // must return a 200 truncated report (never a 503) and defer every
        // owner, matching the Python cron contract. This is deterministic — no
        // wall-clock timing is involved.
        let response = run_scheduled_release_sync(
            &state,
            &cron_headers("a-very-secret-value"),
            Some("a-very-secret-value"),
            Duration::ZERO,
        )
        .await
        .expect("scheduled sync response");

        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()["cache-control"], "no-store");
        let bytes = axum::body::to_bytes(response.into_body(), 2_000_000)
            .await
            .expect("response body");
        let payload: Value = serde_json::from_slice(&bytes).expect("json payload");
        assert_eq!(payload["status"], "completed");
        assert_eq!(payload["success"], false);
        assert_eq!(payload["result"]["truncated"], true);
        assert_eq!(payload["result"]["users_total"], 2);
        assert_eq!(payload["result"]["users_deferred"], 2);
        assert_eq!(payload["result"]["users_processed"], 0);
        assert_eq!(
            payload["result"]["users_processed"]
                .as_i64()
                .expect("processed count")
                + payload["result"]["users_deferred"]
                    .as_i64()
                    .expect("deferred count"),
            payload["result"]["users_total"]
                .as_i64()
                .expect("total count")
        );
        assert!(payload["message"]
            .as_str()
            .expect("message")
            .contains("2 users deferred"));
    }
}

#[cfg(test)]
mod manual_future_issue_tests;
