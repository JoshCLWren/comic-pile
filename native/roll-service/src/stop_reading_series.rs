//! Transactional stop-reading-series for one exact publishing series (#6744).
//!
//! Stopping a series is one owner-scoped transaction under the per-reader
//! queue advisory lock: a durable collection exclusion (confirmed volume when
//! the thread's volume identity is unambiguous, otherwise the exact thread),
//! personal per-list skips for the abandoned unread entries only, and queue
//! removal of the affected active threads. Dependencies are never rewritten:
//! the canonical evaluator bypasses abandoned prerequisite nodes while
//! retaining incoming-to-outgoing ordering (`excluded_bypass`), so stopping
//! Ultimate Black Panther leaves the other Ultimate series readable in order
//! with no fabricated reads or ratings and no history touched. The projected
//! graph is validated strictly before commit; a cycle or any other failure
//! rolls the whole operation back. Resume removes only the exclusion rows
//! attributable to the requested thread and restores only that thread.

use crate::{
    auth::AuthenticatedUser,
    db,
    option_inputs,
    queue,
    queue_exclusions::{renormalize_active_queue, restore_locked_excluded_ids},
    reading_constraints::ValidatedReadingInputs,
    ApiError, AppState,
};
use axum::{extract::State, Json};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct StopReadingSeriesRequest {
    /// Exact owned thread whose publishing series stops.
    pub thread_id: i32,
    /// `auto` (default), `volume`, or `thread`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>,
    /// Explicit ComicVine volume identity; must match the thread's sole
    /// confirmed volume exactly when present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comicvine_volume_id: Option<String>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct StopReadingSeriesResponse {
    pub thread_id: i32,
    /// Effective durable scope: `volume` or `thread`.
    pub scope: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub external_volume_id: Option<String>,
    pub collection_exclusion_id: i32,
    pub already_stopped: bool,
    /// Every owned thread inside the effective scope (completed historical
    /// threads included for transparency; their status is never changed).
    pub affected_thread_ids: Vec<i32>,
    /// Threads moved from active to excluded by this call.
    pub excluded_thread_ids: Vec<i32>,
    /// Unread issues abandoned in the affected threads, sorted.
    pub abandoned_issue_ids: Vec<i32>,
    /// Owned lists containing at least one abandoned entry.
    pub affected_list_ids: Vec<i32>,
    /// List entries flipped to personally skipped by this call.
    pub newly_skipped_entry_count: usize,
    /// Stored authoritative prerequisites leaving an abandoned issue for a
    /// remaining issue. Rows are preserved; the evaluator bypasses them.
    pub bypassed_prerequisite_ids: Vec<i32>,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ResumeReadingSeriesRequest {
    /// Exact owned thread whose series reading resumes.
    pub thread_id: i32,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ResumeReadingSeriesResponse {
    pub thread_id: i32,
    /// Exclusion scopes actually removed (`volume` and/or `thread`).
    pub removed_scopes: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub external_volume_id: Option<String>,
    /// True when several confirmed volumes make a volume row unattributable;
    /// it is deliberately retained.
    pub volume_exclusion_retained: bool,
    pub restored_thread_ids: Vec<i32>,
    /// Personal list skips are never undone by resume: a skip recorded before
    /// (or by) stopping may be an independent earlier intent.
    pub list_skips_preserved: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ScopeRequest {
    Auto,
    Volume,
    Thread,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum EffectiveScope {
    Volume((String, String)),
    Thread,
}

fn bad_request(detail: &str) -> ApiError {
    ApiError::BadRequest(detail.to_string())
}

fn conflict(detail: String) -> ApiError {
    ApiError::Conflict(detail)
}

fn parse_scope(raw: Option<&str>) -> Result<ScopeRequest, ApiError> {
    match raw.map(str::trim) {
        None | Some("" | "auto") => Ok(ScopeRequest::Auto),
        Some("volume") => Ok(ScopeRequest::Volume),
        Some("thread") => Ok(ScopeRequest::Thread),
        Some(other) => Err(bad_request(&format!(
            "scope must be auto, volume, or thread (got {other:?})"
        ))),
    }
}

fn describe_volumes(volumes: &BTreeSet<(String, String)>) -> String {
    if volumes.is_empty() {
        "none confirmed".to_string()
    } else {
        volumes
            .iter()
            .map(|(provider, value)| format!("{provider}:{value}"))
            .collect::<Vec<_>>()
            .join(", ")
    }
}

/// Pure scope resolution: exact identities only, no title inference. A volume
/// exclusion is created only when the thread's confirmed volume set is the
/// singleton matching any explicit caller-supplied volume.
fn resolve_scope(
    requested: &ScopeRequest,
    supplied: Option<&(String, String)>,
    volumes: &BTreeSet<(String, String)>,
) -> Result<EffectiveScope, String> {
    if let Some(key) = supplied {
        if volumes.len() != 1 || !volumes.contains(key) {
            return Err(format!(
                "ComicVine volume {}:{} does not match the thread's confirmed volume identity ({})",
                key.0,
                key.1,
                describe_volumes(volumes)
            ));
        }
    }
    match requested {
        ScopeRequest::Thread => Ok(EffectiveScope::Thread),
        ScopeRequest::Volume => {
            if volumes.len() == 1 {
                Ok(EffectiveScope::Volume(
                    supplied.cloned().unwrap_or_else(|| {
                        volumes.iter().next().expect("singleton volume").clone()
                    }),
                ))
            } else if volumes.len() > 1 {
                Err(format!(
                    "Thread has multiple confirmed volumes ({}); pass scope=thread or one exact comicvine_volume_id",
                    describe_volumes(volumes)
                ))
            } else {
                Err("Thread has no confirmed volume; a volume exclusion cannot be created".into())
            }
        }
        ScopeRequest::Auto => {
            if let Some(key) = supplied {
                return Ok(EffectiveScope::Volume(key.clone()));
            }
            match volumes.len() {
                0 => Ok(EffectiveScope::Thread),
                1 => Ok(EffectiveScope::Volume(
                    volumes.iter().next().expect("singleton volume").clone(),
                )),
                _ => Err(format!(
                    "Thread has multiple confirmed volumes ({}); pass scope=thread to exclude only this thread",
                    describe_volumes(volumes)
                )),
            }
        }
    }
}

struct ExistingExclusion {
    id: i32,
    volume: Option<(String, String)>,
    thread_id: Option<i32>,
}

async fn load_existing_exclusions(
    tx: &deadpool_postgres::Transaction<'_>,
    user_id: i32,
) -> Result<Vec<ExistingExclusion>, ApiError> {
    let rows = tx
        .query(
            "SELECT id, provider, external_volume_id, thread_id \
             FROM collection_exclusions WHERE user_id = $1 ORDER BY id",
            &[&user_id],
        )
        .await
        .map_err(db::query_error)?;
    let mut out = Vec::with_capacity(rows.len());
    for row in &rows {
        let provider: Option<String> = row.get(1);
        let volume: Option<String> = row.get(2);
        let normalized = match (provider, volume) {
            (Some(p), Some(v)) => Some(option_inputs::normalize_volume(&p, &v)),
            _ => None,
        };
        out.push(ExistingExclusion {
            id: row.get(0),
            volume: normalized,
            thread_id: row.get(3),
        });
    }
    Ok(out)
}

/// Confirmed/catalog volume evidence per owned thread, normalized exactly as
/// the canonical snapshot loader normalizes it.
async fn load_thread_volumes(
    tx: &deadpool_postgres::Transaction<'_>,
    user_id: i32,
) -> Result<BTreeMap<i32, BTreeSet<(String, String)>>, ApiError> {
    let rows = tx
        .query(
            "SELECT t.id, e.provider, e.external_id FROM threads t \
             JOIN thread_external_series_mappings m \
               ON m.thread_id = t.id AND m.status = 'confirmed' \
             JOIN external_identities e \
               ON e.id = m.external_identity_id AND e.entity_type = 'series' \
             WHERE t.user_id = $1 \
             UNION \
             SELECT t.id, e.provider, e.external_id FROM threads t \
             JOIN catalog_series cs ON cs.id = t.catalog_series_id \
             JOIN external_identities e ON e.id = cs.canonical_external_identity_id \
             WHERE t.user_id = $1",
            &[&user_id],
        )
        .await
        .map_err(db::query_error)?;
    let mut out: BTreeMap<i32, BTreeSet<(String, String)>> = BTreeMap::new();
    for row in &rows {
        let thread_id: i32 = row.get(0);
        let provider: String = row.get(1);
        let external_id: String = row.get(2);
        out.entry(thread_id)
            .or_default()
            .insert(option_inputs::normalize_volume(&provider, &external_id));
    }
    Ok(out)
}

async fn lock_thread(
    tx: &deadpool_postgres::Transaction<'_>,
    user_id: i32,
    thread_id: i32,
) -> Result<Option<String>, ApiError> {
    let row = tx
        .query_opt(
            "SELECT status FROM threads WHERE id = $1 AND user_id = $2 FOR UPDATE",
            &[&thread_id, &user_id],
        )
        .await
        .map_err(db::query_error)?;
    Ok(row.map(|row| row.get::<_, String>(0)))
}

async fn lock_threads(
    tx: &deadpool_postgres::Transaction<'_>,
    user_id: i32,
    thread_ids: &[i32],
) -> Result<BTreeMap<i32, String>, ApiError> {
    let rows = tx
        .query(
            "SELECT id, status FROM threads \
             WHERE user_id = $1 AND id = ANY($2::int[]) ORDER BY id FOR UPDATE",
            &[&user_id, &thread_ids],
        )
        .await
        .map_err(db::query_error)?;
    Ok(rows
        .iter()
        .map(|row| (row.get::<_, i32>(0), row.get::<_, String>(1)))
        .collect())
}

/// Strictly validate the projected graph inside the write transaction and
/// refresh the denormalized blocked flags from the canonical evaluator.
async fn validate_and_refresh_blocked(
    tx: &deadpool_postgres::Transaction<'_>,
    user: AuthenticatedUser,
) -> Result<(), ApiError> {
    let inputs = option_inputs::load_inputs_in_transaction(tx, user).await?;
    let names: BTreeMap<i32, String> = inputs
        .lists
        .iter()
        .map(|list| (list.list_id, list.name.clone()))
        .collect();
    let validated = ValidatedReadingInputs::new(inputs.clone(), &names)
        .map_err(|error| crate::reading_graph::cycle_conflict(error, &inputs))?;
    let blockers = validated
        .frontier_blockers()
        .map_err(|error| crate::reading_graph::cycle_conflict(error, &inputs))?;
    let blocked_thread_ids: Vec<i32> = blockers
        .iter()
        .filter(|frontier| !frontier.unsatisfied.is_empty())
        .map(|frontier| frontier.thread_id)
        .collect();
    tx.execute(
        "UPDATE threads t SET is_blocked = (t.id = ANY($2::int[])) \
         WHERE t.user_id = $1 AND t.status = 'active' \
           AND t.is_blocked IS DISTINCT FROM (t.id = ANY($2::int[]))",
        &[&user.id(), &blocked_thread_ids],
    )
    .await
    .map_err(db::query_error)?;
    Ok(())
}

fn validate_thread_id(thread_id: i32) -> Result<(), ApiError> {
    if thread_id <= 0 {
        return Err(bad_request("thread_id must be positive"));
    }
    Ok(())
}

/// `POST /api/v2/queue-exclusions:stopReadingSeries` — atomically stop
/// reading one exact series while every other series continues.
pub async fn stop_reading_series(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Json(request): Json<StopReadingSeriesRequest>,
) -> Result<Json<StopReadingSeriesResponse>, ApiError> {
    validate_thread_id(request.thread_id)?;
    let scope_request = parse_scope(request.scope.as_deref())?;
    let supplied_volume = match request.comicvine_volume_id.as_deref() {
        Some(raw) if raw.trim().is_empty() => {
            return Err(bad_request("comicvine_volume_id must not be empty"))
        }
        Some(raw) => Some(option_inputs::normalize_volume("comicvine", raw)),
        None => None,
    };

    let mut connection = db::checkout(&state).await?;
    let tx = connection.transaction().await.map_err(db::query_error)?;
    queue::lock_queue(&tx, user.id()).await?;

    if lock_thread(&tx, user.id(), request.thread_id)
        .await?
        .is_none()
    {
        return Err(ApiError::NotFound(
            "Requested thread not found".to_string(),
        ));
    }

    let evidence = load_thread_volumes(&tx, user.id()).await?;
    let target_volumes = evidence
        .get(&request.thread_id)
        .cloned()
        .unwrap_or_default();
    let effective = resolve_scope(&scope_request, supplied_volume.as_ref(), &target_volumes)
        .map_err(conflict)?;

    let (scope_name, volume_key, affected_thread_ids) = match &effective {
        EffectiveScope::Thread => ("thread".to_string(), None, vec![request.thread_id]),
        EffectiveScope::Volume(key) => {
            let ids: Vec<i32> = evidence
                .iter()
                .filter(|(_, volumes)| volumes.contains(key))
                .map(|(thread_id, _)| *thread_id)
                .collect();
            ("volume".to_string(), Some(key.clone()), ids)
        }
    };
    let locked = lock_threads(&tx, user.id(), &affected_thread_ids).await?;
    if !locked.contains_key(&request.thread_id) {
        return Err(ApiError::NotFound(
            "Requested thread not found".to_string(),
        ));
    }

    let existing = load_existing_exclusions(&tx, user.id()).await?;
    let existing_volume_id = volume_key.as_ref().and_then(|key| {
        existing
            .iter()
            .find(|row| row.volume.as_ref() == Some(key))
            .map(|row| row.id)
    });
    let existing_thread_row = existing
        .iter()
        .find(|row| row.thread_id == Some(request.thread_id))
        .map(|row| row.id);
    let already_stopped = existing_volume_id.is_some() || existing_thread_row.is_some();

    let collection_exclusion_id = match &effective {
        EffectiveScope::Volume((provider, value)) => {
            if let Some(id) = existing_volume_id {
                id
            } else {
                tx.query_one(
                    "INSERT INTO collection_exclusions \
                         (user_id, provider, external_volume_id, created_at) \
                     VALUES ($1, $2, $3, NOW()) RETURNING id",
                    &[&user.id(), provider, value],
                )
                .await
                .map_err(db::query_error)?
                .get(0)
            }
        }
        EffectiveScope::Thread => {
            if let Some(id) = existing_thread_row {
                id
            } else {
                tx.query_one(
                    "INSERT INTO collection_exclusions (user_id, thread_id, created_at) \
                     VALUES ($1, $2, NOW()) RETURNING id",
                    &[&user.id(), &request.thread_id],
                )
                .await
                .map_err(db::query_error)?
                .get(0)
            }
        }
    };

    let abandoned_issue_ids: Vec<i32> = tx
        .query(
            "SELECT id FROM issues \
             WHERE thread_id = ANY($1::int[]) AND status = 'unread' \
               AND merged_into_issue_id IS NULL ORDER BY id",
            &[&affected_thread_ids],
        )
        .await
        .map_err(db::query_error)?
        .iter()
        .map(|row| row.get(0))
        .collect();

    let bypassed_prerequisite_ids: Vec<i32> = if abandoned_issue_ids.is_empty() {
        Vec::new()
    } else {
        tx.query(
            "SELECT d.id FROM dependencies d \
             JOIN issues si ON si.id = d.source_issue_id \
             JOIN threads st ON st.id = si.thread_id \
             JOIN issues ti ON ti.id = d.target_issue_id \
             JOIN threads tt ON tt.id = ti.thread_id \
             WHERE st.user_id = $1 AND tt.user_id = $1 \
               AND d.source_issue_id = ANY($2::int[]) \
               AND NOT (d.target_issue_id = ANY($2::int[])) \
               AND (d.origin = 'reader' \
                    OR (d.origin IS NULL \
                        AND (d.note IS NULL \
                             OR (d.note NOT LIKE 'cbl-order:%' \
                                 AND d.note NOT LIKE 'canonical:rule:%')))) \
             ORDER BY d.id",
            &[&user.id(), &abandoned_issue_ids],
        )
        .await
        .map_err(db::query_error)?
        .iter()
        .map(|row| row.get(0))
        .collect()
    };

    let affected_list_ids: Vec<i32> = if abandoned_issue_ids.is_empty() {
        Vec::new()
    } else {
        tx.query(
            "SELECT DISTINCT e.list_id FROM custom_cbl_entries e \
             JOIN custom_cbl_lists l ON l.id = e.list_id \
             WHERE l.user_id = $1 AND e.issue_id = ANY($2::int[]) ORDER BY e.list_id",
            &[&user.id(), &abandoned_issue_ids],
        )
        .await
        .map_err(db::query_error)?
        .iter()
        .map(|row| row.get(0))
        .collect()
    };
    let newly_skipped_entry_count = if abandoned_issue_ids.is_empty() {
        0
    } else {
        tx.execute(
            "WITH affected AS ( \
                 SELECT e.id FROM custom_cbl_entries e \
                 JOIN custom_cbl_lists l ON l.id = e.list_id \
                 WHERE l.user_id = $1 AND e.issue_id = ANY($2::int[]) AND NOT e.skipped \
             ) \
             UPDATE custom_cbl_entries e SET skipped = true \
             FROM affected a WHERE e.id = a.id",
            &[&user.id(), &abandoned_issue_ids],
        )
        .await
        .map_err(db::query_error)? as usize
    };

    let excluded_thread_ids: Vec<i32> = locked
        .iter()
        .filter(|(_, status)| status.as_str() == "active")
        .map(|(thread_id, _)| *thread_id)
        .collect();
    if !excluded_thread_ids.is_empty() {
        tx.execute(
            "UPDATE threads SET status = 'excluded', queue_position = 0, \
                    queue_position_is_manual = false, queue_exclusion_group_id = NULL \
             WHERE user_id = $1 AND id = ANY($2::int[]) AND status = 'active'",
            &[&user.id(), &excluded_thread_ids],
        )
        .await
        .map_err(db::query_error)?;
        renormalize_active_queue(&tx, user.id()).await?;
    }

    validate_and_refresh_blocked(&tx, user).await?;
    tx.commit().await.map_err(db::query_error)?;

    Ok(Json(StopReadingSeriesResponse {
        thread_id: request.thread_id,
        scope: scope_name,
        provider: volume_key.as_ref().map(|key| key.0.clone()),
        external_volume_id: volume_key.as_ref().map(|key| key.1.clone()),
        collection_exclusion_id,
        already_stopped,
        affected_thread_ids,
        excluded_thread_ids,
        abandoned_issue_ids,
        affected_list_ids,
        newly_skipped_entry_count,
        bypassed_prerequisite_ids,
    }))
}

/// `POST /api/v2/queue-exclusions:resumeReadingSeries` — remove the durable
/// exclusion attributable to one exact thread and restore only that thread.
/// List skips and history are preserved.
pub async fn resume_reading_series(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Json(request): Json<ResumeReadingSeriesRequest>,
) -> Result<Json<ResumeReadingSeriesResponse>, ApiError> {
    validate_thread_id(request.thread_id)?;

    let mut connection = db::checkout(&state).await?;
    let tx = connection.transaction().await.map_err(db::query_error)?;
    queue::lock_queue(&tx, user.id()).await?;

    let Some(status) = lock_thread(&tx, user.id(), request.thread_id).await? else {
        return Err(ApiError::NotFound(
            "Requested thread not found".to_string(),
        ));
    };

    let evidence = load_thread_volumes(&tx, user.id()).await?;
    let target_volumes = evidence
        .get(&request.thread_id)
        .cloned()
        .unwrap_or_default();
    let sole_volume = (target_volumes.len() == 1)
        .then(|| target_volumes.iter().next().cloned())
        .flatten();

    let existing = load_existing_exclusions(&tx, user.id()).await?;
    let mut remove_ids: Vec<i32> = Vec::new();
    let mut removed_scopes: Vec<String> = Vec::new();
    let mut removed_volume: Option<(String, String)> = None;
    let mut volume_exclusion_retained = false;
    if let Some(key) = &sole_volume {
        let matched: Vec<i32> = existing
            .iter()
            .filter(|row| row.volume.as_ref() == Some(key))
            .map(|row| row.id)
            .collect();
        if !matched.is_empty() {
            removed_volume = Some(key.clone());
            removed_scopes.push("volume".to_string());
            remove_ids.extend(matched);
        }
    } else if target_volumes.len() > 1
        && existing
            .iter()
            .any(|row| row.volume.as_ref().is_some_and(|v| target_volumes.contains(v)))
    {
        volume_exclusion_retained = true;
    }
    let thread_rows: Vec<i32> = existing
        .iter()
        .filter(|row| row.thread_id == Some(request.thread_id))
        .map(|row| row.id)
        .collect();
    if !thread_rows.is_empty() {
        removed_scopes.push("thread".to_string());
        remove_ids.extend(thread_rows);
    }
    if !remove_ids.is_empty() {
        tx.execute(
            "DELETE FROM collection_exclusions WHERE user_id = $1 AND id = ANY($2::int[])",
            &[&user.id(), &remove_ids],
        )
        .await
        .map_err(db::query_error)?;
    }

    let restored_thread_ids = if status == "excluded" {
        restore_locked_excluded_ids(&tx, user.id(), &[request.thread_id]).await?
    } else {
        Vec::new()
    };

    validate_and_refresh_blocked(&tx, user).await?;
    tx.commit().await.map_err(db::query_error)?;

    Ok(Json(ResumeReadingSeriesResponse {
        thread_id: request.thread_id,
        removed_scopes,
        provider: removed_volume.as_ref().map(|key| key.0.clone()),
        external_volume_id: removed_volume.as_ref().map(|key| key.1.clone()),
        volume_exclusion_retained,
        restored_thread_ids,
        list_skips_preserved: true,
    }))
}

/// Documentation-only operation for the stop-reading-series custom method.
#[utoipa::path(
    post,
    path = "/api/v2/queue-exclusions:stopReadingSeries",
    tag = "queue-exclusions",
    operation_id = "stop_reading_series",
    request_body = StopReadingSeriesRequest,
    responses(
        (status = 200, description = "Series stopped; affected scopes and bypassed prerequisites", body = StopReadingSeriesResponse),
        (status = 400, description = "Invalid thread, scope, or volume identity"),
        (status = 401, description = "Not authenticated"),
        (status = 404, description = "Requested thread not found for this reader"),
        (status = 409, description = "Ambiguous volume identity or projected reading cycle; nothing was changed"),
        (status = 422, description = "Projected snapshot is invalid; nothing was changed"),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
fn stop_reading_series_documentation() {}

/// Documentation-only operation for the resume-reading-series custom method.
#[utoipa::path(
    post,
    path = "/api/v2/queue-exclusions:resumeReadingSeries",
    tag = "queue-exclusions",
    operation_id = "resume_reading_series",
    request_body = ResumeReadingSeriesRequest,
    responses(
        (status = 200, description = "Series resumed for the requested thread only", body = ResumeReadingSeriesResponse),
        (status = 400, description = "Invalid thread identity"),
        (status = 401, description = "Not authenticated"),
        (status = 404, description = "Requested thread not found for this reader"),
        (status = 409, description = "Projected reading cycle after resume; nothing was changed"),
        (status = 422, description = "Projected snapshot is invalid; nothing was changed"),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
fn resume_reading_series_documentation() {}

/// Generated contract for the stop/resume reading-series operations.
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(stop_reading_series_documentation, resume_reading_series_documentation),
    components(schemas(
        StopReadingSeriesRequest,
        StopReadingSeriesResponse,
        ResumeReadingSeriesRequest,
        ResumeReadingSeriesResponse
    ))
)]
pub struct StopReadingSeriesApi;

#[cfg(test)]
mod tests {
    use super::*;

    fn volumes(values: &[(&str, &str)]) -> BTreeSet<(String, String)> {
        values
            .iter()
            .map(|(p, v)| ((*p).to_string(), (*v).to_string()))
            .collect()
    }

    #[test]
    fn auto_scope_uses_sole_volume_or_falls_back_to_thread() {
        let sole = volumes(&[("comicvine", "156647")]);
        assert_eq!(
            resolve_scope(&ScopeRequest::Auto, None, &sole).expect("sole volume"),
            EffectiveScope::Volume(("comicvine".into(), "156647".into()))
        );
        assert_eq!(
            resolve_scope(&ScopeRequest::Auto, None, &BTreeSet::new()).expect("unmapped"),
            EffectiveScope::Thread
        );
    }

    #[test]
    fn auto_scope_rejects_ambiguous_mixed_volumes() {
        let mixed = volumes(&[("comicvine", "156647"), ("comicvine", "999001")]);
        let error = resolve_scope(&ScopeRequest::Auto, None, &mixed).expect_err("ambiguous");
        assert!(error.contains("multiple confirmed volumes"), "{error}");
        assert_eq!(
            resolve_scope(&ScopeRequest::Thread, None, &mixed).expect("thread scope"),
            EffectiveScope::Thread
        );
    }

    #[test]
    fn supplied_volume_must_match_the_sole_confirmed_volume_exactly() {
        let sole = volumes(&[("comicvine", "156647")]);
        let supplied = ("comicvine".to_string(), "999001".to_string());
        let error =
            resolve_scope(&ScopeRequest::Auto, Some(&supplied), &sole).expect_err("mismatch");
        assert!(error.contains("does not match"), "{error}");
        let exact = ("comicvine".to_string(), "156647".to_string());
        assert_eq!(
            resolve_scope(&ScopeRequest::Volume, Some(&exact), &sole).expect("exact"),
            EffectiveScope::Volume(exact)
        );
        let error =
            resolve_scope(&ScopeRequest::Volume, None, &BTreeSet::new()).expect_err("unmapped");
        assert!(error.contains("no confirmed volume"), "{error}");
    }

    #[test]
    fn scope_and_thread_validation_are_explicit() {
        assert_eq!(parse_scope(None).expect("default"), ScopeRequest::Auto);
        assert_eq!(
            parse_scope(Some(" volume ")).expect("volume"),
            ScopeRequest::Volume
        );
        assert_eq!(parse_scope(Some("title")).expect_err("bad").status(), axum::http::StatusCode::BAD_REQUEST);
        assert_eq!(
            validate_thread_id(0).expect_err("zero").status(),
            axum::http::StatusCode::BAD_REQUEST
        );
    }
}
