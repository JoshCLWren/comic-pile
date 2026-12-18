//! Shared contracts and transaction helpers for stop/resume reading series
//! (#6744). Kept apart from the handlers so both modules stay reviewable.

use crate::{
    auth::AuthenticatedUser, db, option_inputs, reading_constraints::ValidatedReadingInputs,
    ApiError,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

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
    /// True when a matching volume row is deliberately retained: either
    /// several confirmed volumes make it unattributable, the row predates
    /// stop-reading (no originating stop thread recorded, so resume does not
    /// remove durable exclusions it did not create), or other owned threads
    /// sharing the sole volume are still excluded by the stop, so dropping
    /// the row would silently re-admit their issues. The requested thread is
    /// still restored; the shared volume row stays until the last excluded
    /// sibling resumes.
    pub volume_exclusion_retained: bool,
    pub restored_thread_ids: Vec<i32>,
    /// Personal list skips are never undone by resume: a skip recorded before
    /// (or by) stopping may be an independent earlier intent.
    pub list_skips_preserved: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ScopeRequest {
    Auto,
    Volume,
    Thread,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum EffectiveScope {
    Volume((String, String)),
    Thread,
}

pub(crate) fn bad_request(detail: &str) -> ApiError {
    ApiError::BadRequest(detail.to_string())
}

pub(crate) fn conflict(detail: String) -> ApiError {
    ApiError::Conflict(detail)
}

pub(crate) fn parse_scope(raw: Option<&str>) -> Result<ScopeRequest, ApiError> {
    match raw.map(str::trim) {
        None | Some("" | "auto") => Ok(ScopeRequest::Auto),
        Some("volume") => Ok(ScopeRequest::Volume),
        Some("thread") => Ok(ScopeRequest::Thread),
        Some(other) => Err(bad_request(&format!(
            "scope must be auto, volume, or thread (got {other:?})"
        ))),
    }
}

pub(crate) fn validate_thread_id(thread_id: i32) -> Result<(), ApiError> {
    if thread_id <= 0 {
        return Err(bad_request("thread_id must be positive"));
    }
    Ok(())
}

/// `collection_exclusions.provider` is `varchar(50)` and
/// `external_volume_id` is `varchar(100)`; an identity longer than its column
/// must be a client error (400), never a database error (500) at INSERT.
pub(crate) fn validate_volume_key(key: &(String, String)) -> Result<(), ApiError> {
    if key.0.chars().count() > 50 || key.1.chars().count() > 100 {
        return Err(bad_request(
            "comicvine volume identity is too long (provider at most 50 characters, volume id at most 100)",
        ));
    }
    Ok(())
}

/// Validate and normalize the caller-supplied ComicVine volume id before any
/// transaction opens. The provider is always the literal `comicvine`.
pub(crate) fn parse_supplied_volume(
    raw: Option<&str>,
) -> Result<Option<(String, String)>, ApiError> {
    match raw {
        None => Ok(None),
        Some(raw) if raw.trim().is_empty() => {
            Err(bad_request("comicvine_volume_id must not be empty"))
        }
        Some(raw) => {
            let key = option_inputs::normalize_volume("comicvine", raw);
            validate_volume_key(&key)?;
            Ok(Some(key))
        }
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
pub(crate) fn resolve_scope(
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
    let only_volume = if volumes.len() == 1 {
        volumes.iter().next().cloned()
    } else {
        None
    };
    match requested {
        ScopeRequest::Thread => Ok(EffectiveScope::Thread),
        ScopeRequest::Volume => {
            if let Some(only) = only_volume {
                Ok(EffectiveScope::Volume(supplied.cloned().unwrap_or(only)))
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
            match (volumes.len(), only_volume) {
                (_, Some(only)) => Ok(EffectiveScope::Volume(only)),
                (0, None) => Ok(EffectiveScope::Thread),
                _ => Err(format!(
                    "Thread has multiple confirmed volumes ({}); pass scope=thread to exclude only this thread",
                    describe_volumes(volumes)
                )),
            }
        }
    }
}

pub(crate) struct ExistingExclusion {
    pub(crate) id: i32,
    pub(crate) volume: Option<(String, String)>,
    pub(crate) thread_id: Option<i32>,
    /// Thread whose stop-reading call created a volume row (#6744, U1797215416).
    /// `None` marks a pre-existing durable exclusion that resume must not
    /// remove, because no stop created it.
    pub(crate) origin_thread_id: Option<i32>,
}

pub(crate) async fn load_existing_exclusions(
    tx: &deadpool_postgres::Transaction<'_>,
    user_id: i32,
) -> Result<Vec<ExistingExclusion>, ApiError> {
    let rows = tx
        .query(
            "SELECT id, provider, external_volume_id, thread_id, origin_thread_id \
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
            origin_thread_id: row.get(4),
        });
    }
    Ok(out)
}

/// Confirmed/catalog volume evidence per owned thread, normalized exactly as
/// the canonical snapshot loader normalizes it.
pub(crate) async fn load_thread_volumes(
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

pub(crate) async fn lock_thread(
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

pub(crate) async fn lock_threads(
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
pub(crate) async fn validate_and_refresh_blocked(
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
    refresh_blocked_from(tx, user, &validated).await
}

/// Refresh blocked flags for operations that intentionally contain a corrupt
/// graph: strict validation when the graph is valid, otherwise the canonical
/// read-path containment (same evaluator; only cyclic components isolated).
pub(crate) async fn refresh_blocked_containing_cycles(
    tx: &deadpool_postgres::Transaction<'_>,
    user: AuthenticatedUser,
) -> Result<(), ApiError> {
    let inputs = option_inputs::load_inputs_in_transaction(tx, user).await?;
    let names: BTreeMap<i32, String> = inputs
        .lists
        .iter()
        .map(|list| (list.list_id, list.name.clone()))
        .collect();
    let validated = match ValidatedReadingInputs::new(inputs.clone(), &names) {
        Ok(validated) => validated,
        Err(crate::reading_constraints::ValidationError::Cycle { .. }) => {
            ValidatedReadingInputs::contained(inputs, &names).map_err(|_| {
                ApiError::Internal("Reading constraint containment failed".to_string())
            })?
        }
        Err(error) => return Err(crate::reading_graph::cycle_conflict(error, &inputs)),
    };
    refresh_blocked_from(tx, user, &validated).await
}

/// Reject new cycles without requiring unrelated historical cycles to be repaired.
/// Used by reading plan sync after creating issues from roster data.
pub(crate) async fn validate_transition_and_refresh_blocked(
    tx: &deadpool_postgres::Transaction<'_>,
    user: AuthenticatedUser,
    before: &ValidatedReadingInputs,
) -> Result<(), ApiError> {
    let after = option_inputs::load_validated_contained_in_transaction(tx, user).await?;
    crate::reading_graph::write_guard::reject_new_cycles(before, &after)?;
    refresh_blocked_from(tx, user, &after).await
}

async fn refresh_blocked_from(
    tx: &deadpool_postgres::Transaction<'_>,
    user: AuthenticatedUser,
    validated: &ValidatedReadingInputs,
) -> Result<(), ApiError> {
    let blockers = validated
        .frontier_blockers()
        .map_err(|error| crate::reading_graph::cycle_conflict(error, validated.inputs()))?;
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
        assert_eq!(
            parse_scope(Some("title")).expect_err("bad").status(),
            axum::http::StatusCode::BAD_REQUEST
        );
        assert_eq!(
            validate_thread_id(0).expect_err("zero").status(),
            axum::http::StatusCode::BAD_REQUEST
        );
    }

    #[test]
    fn supplied_volume_is_bounded_before_any_transaction() {
        assert_eq!(parse_supplied_volume(None).expect("absent"), None);
        assert_eq!(
            parse_supplied_volume(Some(" 4050-0156647 ")).expect("normalized"),
            Some(("comicvine".to_string(), "156647".to_string()))
        );
        // Exactly at the varchar(100) limit is accepted; one past it is a
        // 400, not a database 500 at INSERT time.
        let at_limit = "9".repeat(100);
        assert!(parse_supplied_volume(Some(&at_limit)).is_ok());
        let over_limit = "9".repeat(101);
        assert_eq!(
            parse_supplied_volume(Some(&over_limit))
                .expect_err("over limit")
                .status(),
            axum::http::StatusCode::BAD_REQUEST
        );
        assert_eq!(
            parse_supplied_volume(Some("   "))
                .expect_err("blank")
                .status(),
            axum::http::StatusCode::BAD_REQUEST
        );
        // The provider column is varchar(50); a confirmed identity carried
        // by the thread must be bounded the same way.
        let long_provider = ("p".repeat(51), "156647".to_string());
        assert_eq!(
            validate_volume_key(&long_provider)
                .expect_err("provider over limit")
                .status(),
            axum::http::StatusCode::BAD_REQUEST
        );
    }
}
