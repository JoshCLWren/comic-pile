//! Reader-local day boundary for the creator showcase (#7517).
//!
//! The showcase repeats for one reader on one reader-local day and its private
//! freshness ends at that day's next midnight. The zone arrives in a request
//! header, is validated against the same tzdata reader stats uses, and the day
//! arithmetic runs in PostgreSQL's `AT TIME ZONE` so DST follows the reader.

use crate::{
    db::{checkout, query_error},
    ApiError, AppState,
};
use axum::http::HeaderMap;

/// Request header carrying the reader's IANA zone. Like the CSRF header it
/// stays outside the OpenAPI document, so the documented showcase operation
/// keeps its exact shape; a missing or blank value means UTC, the reader-stats
/// default.
const READER_TIMEZONE_HEADER: &str = "x-reader-timezone";

/// The reader's validated IANA zone. Invalid or unknown zones are a 400 instead
/// of a silently wrong day boundary, matching reader stats.
pub(super) fn reader_timezone(headers: &HeaderMap) -> Result<String, ApiError> {
    let raw = headers
        .get(READER_TIMEZONE_HEADER)
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty());
    match raw {
        None => Ok("UTC".to_owned()),
        Some(value) => crate::timezone::browser_timezone(value)
            .ok_or_else(|| super::super::bad_request("Invalid IANA timezone")),
    }
}

/// Reader-local calendar day plus seconds until its next midnight, resolved by
/// PostgreSQL exactly like reader stats (`AT TIME ZONE` over the validated IANA
/// zone, so DST follows the reader's tzdata). A DST day is 23 or 25 hours long;
/// the value is clamped to `0..=90000` so a date-line jump cannot outlive a day.
pub(super) async fn local_day_clock(
    state: &AppState,
    timezone: &str,
    user_id: i32,
) -> Result<(String, i64, i64), ApiError> {
    let connection = checkout(state).await?;
    let day = async {
        connection
            .query_one(
                "SELECT to_char(((now() AT TIME ZONE $1)::date)::timestamp, 'YYYY-MM-DD'),
                    LEAST(90000, GREATEST(0, extract(epoch FROM
                        (((now() AT TIME ZONE $1)::date + 1)::timestamp AT TIME ZONE $1)
                        - now())))::bigint",
                &[&timezone],
            )
            .await
            .map_err(query_error)
    };
    // Pipeline both bounded lookups on this connection. The version covers
    // the reader's threads, issues, mappings and rating events, plus shared
    // catalog identities that supply credits and cover art.
    let version = crate::roll_resources::pool_version::roll_pool_version(&connection, user_id);
    let (row, version) = tokio::try_join!(day, version)?;
    Ok((row.get(0), row.get(1), version))
}
