//! The cheap Roll pool version and the eligible-ids validator built from it (#7501).
//!
//! Database triggers bump `roll_pool_versions` (one row for each reader) and
//! `roll_pool_catalog_version` (one row for shared catalog tables) whenever a
//! table the Roll pool reads changes. A reader's pool version is the sum of
//! the two rows. Both only grow, so the sum changes on every bump.
//!
//! The eligible-ids ETag hashes the pool version, the release date the
//! snapshot uses, the browser's snooze set and the build. A matching
//! `If-None-Match` therefore answers 304 after one small statement, and the
//! eligibility statement never runs.
use super::RollEligibleIssueIdsResponse;
use crate::{
    auth::{validate_folded_auth, FoldedAuthRow, VerifiedAccessClaims, FOLDED_AUTH_CTES},
    db, ApiError, AppState,
};
use axum::{
    http::{header, HeaderMap, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{collections::HashSet, sync::OnceLock};

#[cfg(test)]
thread_local! {
    /// Test-local count of pool-version statements, so parallel tests do not
    /// see each other's reads.
    static POOL_VERSION_STATEMENTS_ISSUED: std::cell::Cell<u64> =
        const { std::cell::Cell::new(0) };
}

/// Record one pool-version statement on the current test thread.
#[cfg(test)]
fn record_pool_version_statement() {
    POOL_VERSION_STATEMENTS_ISSUED.with(|count| count.set(count.get() + 1));
}

/// Number of pool-version statements recorded on the current test thread.
#[cfg(test)]
pub(super) fn pool_version_statements_issued() -> u64 {
    POOL_VERSION_STATEMENTS_ISSUED.with(|count| count.get())
}

/// The reader's pool version, for a statement that defines the `me` CTE.
pub(super) const POOL_VERSION_SQL: &str = "COALESCE((SELECT version FROM roll_pool_versions \
     WHERE user_id = (SELECT user_id FROM me)), 0) \
     + COALESCE((SELECT version FROM roll_pool_catalog_version), 0)";

/// The release date the Reading List snapshot uses (`release_context`).
pub(super) const AS_OF_SQL: &str =
    "to_char((now() AT TIME ZONE 'America/Chicago')::date, 'YYYY-MM-DD')";

/// One reader's pool version inside any open transaction or connection.
///
/// Mutation responses and pre-drawn rolls use this to share one version with
/// `GET /api/v2/roll/eligible-issue-ids`.
pub async fn roll_pool_version(
    client: &impl deadpool_postgres::GenericClient,
    user_id: i32,
) -> Result<i64, ApiError> {
    let row = client
        .query_one(
            "SELECT COALESCE((SELECT version FROM roll_pool_versions WHERE user_id = $1), 0) \
             + COALESCE((SELECT version FROM roll_pool_catalog_version), 0)",
            &[&user_id],
        )
        .await
        .map_err(db::query_error)?;
    row.try_get(0).map_err(db::query_error)
}

/// Pool version visible inside a transaction before it commits.
pub async fn roll_pool_version_in_transaction(
    tx: &tokio_postgres::Transaction<'_>,
    user_id: i32,
) -> Result<i64, ApiError> {
    let row = tx
        .query_one(
            "SELECT COALESCE((SELECT version FROM roll_pool_versions WHERE user_id = $1), 0) \
             + COALESCE((SELECT version FROM roll_pool_catalog_version), 0)",
            &[&user_id],
        )
        .await
        .map_err(db::query_error)?;
    row.try_get(0).map_err(db::query_error)
}

/// The deploy the response came from. A new deploy can change the answer for
/// the same data, so it is part of the validator.
fn build_id() -> &'static str {
    static BUILD: OnceLock<String> = OnceLock::new();
    BUILD.get_or_init(|| {
        std::env::var("VERCEL_GIT_COMMIT_SHA")
            .ok()
            .filter(|sha| !sha.is_empty())
            .unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_string())
    })
}

/// The weak validator for one eligible-ids representation.
pub(crate) fn etag(pool_version: i64, as_of: &str, snoozed: &HashSet<i32>) -> String {
    let mut snoozed: Vec<i32> = snoozed.iter().copied().collect();
    snoozed.sort_unstable();
    let snoozed = snoozed
        .iter()
        .map(i32::to_string)
        .collect::<Vec<_>>()
        .join(",");
    let digest = Sha256::digest(format!(
        "roll-pool-v1|{pool_version}|{as_of}|{snoozed}|{}",
        build_id()
    ));
    let hex: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
    format!("W/\"{hex}\"")
}

/// Mark a response as privately revalidated with the given validator.
fn set_validator(headers: &mut HeaderMap, etag: &str) -> Result<(), ApiError> {
    let value = HeaderValue::from_str(etag)
        .map_err(|_| ApiError::Internal("Invalid Roll pool validator".to_string()))?;
    headers.insert(header::ETAG, value);
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-cache"),
    );
    headers.append(
        header::VARY,
        HeaderValue::from_static("Authorization, Cookie"),
    );
    Ok(())
}

/// The full 200 answer, carrying the version-derived validator.
pub(super) fn ok_response(
    body: RollEligibleIssueIdsResponse,
    etag: &str,
) -> Result<Response, ApiError> {
    let mut response = Json(body).into_response();
    set_validator(response.headers_mut(), etag)?;
    Ok(response)
}

#[derive(Debug, Deserialize)]
struct VersionPayload {
    auth: Option<FoldedAuthRow>,
    user_id: Option<i32>,
    pool_version: Option<i64>,
    as_of: Option<String>,
    stale_boundary: Option<String>,
    snooze_version: Option<i64>,
}

/// One statement: the folded authentication, the pool version and the date.
pub(super) fn version_statement() -> &'static str {
    static SQL: OnceLock<String> = OnceLock::new();
    SQL.get_or_init(|| {
        format!(
            "WITH {FOLDED_AUTH_CTES}\nSELECT jsonb_build_object(\
             'auth', (SELECT jsonb_build_object('password_epoch', password_epoch, 'revoked', revoked) FROM auth),\
             'user_id', (SELECT user_id FROM me),\
             'pool_version', CASE WHEN EXISTS (SELECT 1 FROM me) THEN {POOL_VERSION_SQL} END,\
             'as_of', {AS_OF_SQL}, \
             'snooze_version', COALESCE((SELECT snooze_version FROM roll_pool_versions \
                 WHERE user_id = (SELECT user_id FROM me)), 0), \
             'stale_boundary', CASE WHEN $4::int IS NOT NULL THEN \
                 COALESCE((SELECT max(t.last_activity_at)::text FROM threads t \
                 WHERE t.user_id = (SELECT user_id FROM me) \
                 AND t.last_activity_at < NOW() - make_interval(days => $4::int)), '') \
                 END)::text"
        )
    })
}

/// Answer 304 when the browser's validator still matches the reader's pool.
///
/// Runs only when the request carries `If-None-Match`. The credential is
/// validated before any 304, so a revoked or unknown token still gets 401.
/// `None` means the full eligibility read must run.
pub(super) async fn not_modified(
    state: &AppState,
    claims: &VerifiedAccessClaims,
    request_headers: &HeaderMap,
    snoozed: &HashSet<i32>,
) -> Result<Option<Response>, ApiError> {
    if !request_headers.contains_key(header::IF_NONE_MATCH) {
        return Ok(None);
    }
    let (pool_version, as_of) = current(state, claims).await?;
    let etag = etag(pool_version, &as_of, snoozed);
    if !crate::http_cache::matches_validator(request_headers, &etag) {
        return Ok(None);
    }
    let mut response = StatusCode::NOT_MODIFIED.into_response();
    set_validator(response.headers_mut(), &etag)?;
    Ok(Some(response))
}

/// Authenticate and read the shared reader/catalog version and release day in
/// one small statement, without loading the library (#7634).
pub(crate) async fn current(
    state: &AppState,
    claims: &VerifiedAccessClaims,
) -> Result<(i64, String), ApiError> {
    let (_, version, day, _) = library_current(state, claims, None).await?;
    Ok((version, day))
}

/// The version device caches check (#8403): the pool version plus the reader's
/// snooze writes, which the pool validator covers by its snooze list instead.
pub(crate) async fn reader_library_version(
    state: &AppState,
    claims: &VerifiedAccessClaims,
) -> Result<(i64, String), ApiError> {
    let payload = version_payload(state, claims, None).await?;
    let (Some(version), Some(snoozes), Some(as_of)) = (
        payload.pool_version,
        payload.snooze_version,
        payload.as_of,
    ) else {
        return Err(super::invalid_projection());
    };
    Ok((version + snoozes, as_of))
}

/// Stale membership also changes when the rolling cutoff passes a stored
/// activity timestamp. Its greatest crossed timestamp identifies that frontier
/// without loading a list/graph. NULL activities are always stale; writes that
/// alter activities already bump the shared version.
pub(crate) async fn library_current(
    state: &AppState,
    claims: &VerifiedAccessClaims,
    stale_days: Option<i32>,
) -> Result<(i32, i64, String, Option<String>), ApiError> {
    let payload = version_payload(state, claims, stale_days).await?;
    let (Some(user_id), Some(pool_version), Some(as_of)) =
        (payload.user_id, payload.pool_version, payload.as_of)
    else {
        return Err(super::invalid_projection());
    };
    Ok((user_id, pool_version, as_of, payload.stale_boundary))
}

/// Run [`version_statement`] and validate the token it carries.
async fn version_payload(
    state: &AppState,
    claims: &VerifiedAccessClaims,
    stale_days: Option<i32>,
) -> Result<VersionPayload, ApiError> {
    let expected_epoch = claims.expected_epoch()?;
    let username = claims.username().to_string();
    let jti = claims.jti().to_string();
    let bindings: [&(dyn tokio_postgres::types::ToSql + Sync); 4] =
        [&username, &jti, &expected_epoch, &stale_days];
    let connection = db::checkout(state).await?;
    #[cfg(test)]
    record_pool_version_statement();
    let row = db::query_one_optional(state, connection, version_statement(), &bindings)
        .await?
        .ok_or_else(super::invalid_projection)?;
    let encoded: String = row.try_get(0).map_err(db::query_error)?;
    let payload: VersionPayload = serde_json::from_str(&encoded).map_err(|error| {
        tracing::error!(%error, "Invalid native Roll pool version projection");
        super::invalid_projection()
    })?;
    validate_folded_auth(claims, payload.auth.as_ref())?;
    Ok(payload)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_validator_tracks_version_date_and_snoozes_but_not_snooze_order() {
        let none = HashSet::new();
        let base = etag(7, "2026-12-21", &none);
        assert!(base.starts_with("W/\""));
        assert_eq!(base, etag(7, "2026-12-21", &none));
        assert_ne!(base, etag(8, "2026-12-21", &none));
        assert_ne!(base, etag(7, "2026-12-22", &none));
        let one_way: HashSet<i32> = [30, 20].into_iter().collect();
        let other_way: HashSet<i32> = [20, 30].into_iter().collect();
        assert_ne!(base, etag(7, "2026-12-21", &one_way));
        assert_eq!(
            etag(7, "2026-12-21", &one_way),
            etag(7, "2026-12-21", &other_way)
        );
    }
}
