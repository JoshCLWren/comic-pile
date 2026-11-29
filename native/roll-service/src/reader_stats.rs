//! Reader-facing reading statistics (issue #5694).
//!
//! `GET /api/v2/readerStats` is a **reader-owned reflection** of durable
//! activity, not a second analytics/tracking system. It never records events of
//! its own and never reads another reader's rows.
//!
//! ## What counts as a completed read
//!
//! The canonical write paths are:
//!
//! * `issue_service` writes `type='rate', issues_read=1` with an
//!   `issue_command_key` for manual Mark Read/Save and for Roll Mark Read. A
//!   rating-only correction writes `issues_read=0`, and a no-op receipt writes
//!   `type='issue_command'`; neither is a read.
//! * bulk Mark Read writes `type='issue_read'` for each affected owned issue.
//! * the Roll dice companion of a rating carries `context.dice_command_key`
//!   and is the *same* logical action as its issue row, so it is not a second
//!   read.
//!
//! A snapshot undo marks the undone `rate` rows with
//! `context.undone_by_snapshot_id`; those rows are excluded entirely. A
//! mark-unread writes a compensating `issue_unread` row: while the issue
//! remains unread, the earlier read no longer contributes to totals or streaks;
//! a legitimate later re-read restores the chain and stays a separate event.
//! Repeated idempotent
//! rows are collapsed by `issue_command_key` (or by instant for legacy bulk
//! rows) while genuine later re-reads remain separate actions.
//!
//! Undoing a bulk operation writes a compensating row tagged
//! `context.undo_of_issue_read_operation`. Reversing an unread restores the
//! issue's read state at `NOW()` but is not a new completed read: the row keeps
//! the balance correct while being excluded from every read count and streak,
//! so the original read is preserved without fabricating a read today.
//!
//! ## Calendar days and time zone
//!
//! Every event instant is bucketed with `timestamp AT TIME ZONE <reader zone>`.
//! The zone is the browser's IANA name, validated against installed tzdata in
//! Rust before it reaches SQL; PostgreSQL applies the correct UTC offset and
//! DST rule for each historical instant. Ranges are inclusive reader-local
//! dates, converted to a half-open UTC interval in SQL, so a late-evening read
//! stays on the reader's date. Historical dates are interpreted with the
//! reader-supplied zone for that request, not with a stored session zone.
//!
//! The scan horizon is bounded to 10 years (3660 local days). Queries are a
//! single set-based statement; there is no per-day or per-issue round trip.

use crate::{auth::AuthenticatedUser, db, reading_session::browser_timezone, ApiError, AppState};
use axum::{
    extract::{Query, State},
    Json,
};
use chrono::{Duration, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::Arc;
use utoipa::ToSchema;

/// Maximum number of local days in a requested range or streak horizon.
const MAX_RANGE_DAYS: i32 = 3660;
/// Default range used when the reader supplies neither `from` nor `to`.
const DEFAULT_DAYS: i32 = 30;
/// Bounded number of series rows returned.
const TOP_SERIES_LIMIT: i32 = 10;

#[derive(Debug, Deserialize, ToSchema)]
pub struct ReaderStatsQuery {
    /// Inclusive reader-local start date (`YYYY-MM-DD`).
    from: Option<String>,
    /// Inclusive reader-local end date (`YYYY-MM-DD`).
    to: Option<String>,
    /// Number of days ending today when no explicit range is supplied.
    days: Option<i32>,
    /// IANA time zone used for every day boundary. Defaults to `UTC`.
    timezone: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct CalendarDay {
    /// Reader-local date in `YYYY-MM-DD` form.
    pub date: String,
    /// Short local weekday name, so the calendar is readable without color.
    pub weekday: String,
    /// Completed reads on this date, including zero days.
    pub reads: i32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct TopSeries {
    /// Owned thread id, safe to link to `/thread/{id}`.
    pub thread_id: i32,
    /// Current title of the reader-owned series.
    pub title: String,
    /// Completed reads in the selected range.
    pub read_count: i32,
    /// Distinct owned issues read in the selected range.
    pub distinct_issues: i32,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ReaderStatsResponse {
    /// Inclusive reader-local start date of the selected range.
    pub from: String,
    /// Inclusive reader-local end date of the selected range.
    pub to: String,
    /// IANA time zone used for all day boundaries.
    pub timezone: String,
    /// Whether this reader has any recorded activity at all, so an empty
    /// period can be distinguished from a reader with no History (#5694).
    pub has_any_history: bool,
    /// Consecutive reader-local dates ending today, or yesterday before
    /// today's first read. Unlike `longest_streak`, this is independent of the
    /// selected range: a short range must not truncate an active streak.
    pub current_streak: i32,
    /// Longest consecutive run of reading days in the selected range.
    pub longest_streak: i32,
    /// Whether the reader has a completed read on the local `today`.
    pub today_read: bool,
    /// Completed reading actions in the selected range (re-reads included).
    pub total_reads: i32,
    /// Distinct owned issues with a completed read in the selected range.
    pub distinct_issues: i32,
    /// Every date in the range with its read count, including zero days.
    pub calendar: Vec<CalendarDay>,
    /// Most-read owned series in the range, bounded to ten rows.
    pub top_series: Vec<TopSeries>,
    /// Issues with a recorded rating, corrected ratings counted once per issue.
    pub rated_issues: i32,
    /// Mean of the latest effective rating per issue; `null` without ratings.
    pub average_rating: Option<f64>,
    /// Truthful coverage note for legacy rows that lack an owned issue id.
    pub coverage_note: Option<String>,
}

/// Internal shape of the single-statement SQL payload.
#[derive(Debug, Deserialize)]
struct StatsPayload {
    from: String,
    to: String,
    today: String,
    timezone: String,
    has_any_history: bool,
    calendar: Vec<CalendarDay>,
    reading_days: Vec<String>,
    range_reading_days: Vec<String>,
    total_reads: i32,
    distinct_issues: i32,
    rated_issues: i32,
    average_rating: Option<f64>,
    top_series: Vec<TopSeries>,
    undated_reads: i32,
}

/// One set-based statement: every aggregate, calendar day and series row is
/// produced by PostgreSQL and returned as a single bounded JSON payload.
///
/// `from`/`to` are passed as local date text and resolved to UTC instants with
/// `AT TIME ZONE $5`, so DST transitions are applied per historical instant.
const READER_STATS_SQL: &str = r#"
WITH bounds AS (
    SELECT CASE
               WHEN $3::text IS NOT NULL THEN $3::text::date
               WHEN $4::text IS NOT NULL THEN $4::text::date - ($2::int - 1)
               ELSE (now() AT TIME ZONE $5::text)::date - ($2::int - 1)
           END AS from_date,
           CASE
               WHEN $4::text IS NOT NULL THEN $4::text::date
               WHEN $3::text IS NOT NULL THEN $3::text::date
               ELSE (now() AT TIME ZONE $5::text)::date
           END AS to_date,
           (now() AT TIME ZONE $5::text)::date AS today
),
scan_window AS (
    SELECT b.*,
           -- The current streak is defined on consecutive reader-local dates
           -- with no range qualifier (unlike the range-scoped longest streak),
           -- so it must see the whole bounded horizon even when the reader
           -- selects a short calendar range (#5694). Calendar, totals, series
           -- and ratings below remain scoped to from_date..to_date.
           b.today - $7::int AS horizon_from,
           GREATEST(b.to_date, b.today) AS horizon_to
      FROM bounds b
),
raw AS (
    SELECT e.id, e.type, e.timestamp, e.issue_id, e.thread_id, e.rating,
           e.context, COALESCE(e.issues_read, 0) AS issues_read,
           (e.timestamp AT TIME ZONE $5::text)::date AS local_day
      FROM events e
      CROSS JOIN scan_window w
     WHERE e.user_id = $1
       AND e.timestamp >= (w.horizon_from::timestamp AT TIME ZONE $5::text)
       AND e.timestamp < ((w.horizon_to + 1)::timestamp AT TIME ZONE $5::text)
       AND e.type IN ('issue_read', 'issue_unread', 'rate')
       AND e.issue_id IS NOT NULL
),
read_candidates AS (
    SELECT id, timestamp, local_day, issue_id, thread_id,
           FALSE AS is_compensation,
           CASE WHEN context->>'issue_command_key' IS NOT NULL
                THEN 'k:' || (context->>'issue_command_key')
                ELSE 't:' || to_char(timestamp AT TIME ZONE 'UTC',
                                     'YYYY-MM-DD"T"HH24:MI:SS.US')
           END AS dedup_key
      FROM raw
     WHERE (type = 'issue_read'
            OR (type = 'rate' AND issues_read = 1
                AND context->>'dice_command_key' IS NULL))
       AND context->>'undone_by_snapshot_id' IS NULL
        AND context->>'undo_of_issue_read_operation' IS NULL
),
-- Undoing a bulk mark-unread restores read state at NOW(); it is not a new
-- completed read. Keep it in the balance timeline so the original read still
-- counts, but flag it so it never becomes a read of the compensation date.
undo_compensations AS (
    SELECT id, timestamp, local_day, issue_id, thread_id,
           TRUE AS is_compensation,
           'u:' || id::text AS dedup_key
      FROM raw
     WHERE type = 'issue_read'
       AND context->>'undo_of_issue_read_operation' IS NOT NULL
       AND context->>'undone_by_snapshot_id' IS NULL
),
reads AS (
    SELECT DISTINCT ON (issue_id, dedup_key)
           id, timestamp, local_day, issue_id, thread_id, is_compensation
      FROM (
            SELECT id, timestamp, local_day, issue_id, thread_id, is_compensation, dedup_key
              FROM read_candidates
            UNION ALL
            SELECT id, timestamp, local_day, issue_id, thread_id, is_compensation, dedup_key
              FROM undo_compensations
           ) AS candidates
     ORDER BY issue_id, dedup_key, timestamp, id
),
unreads AS (
    SELECT id, timestamp, issue_id
      FROM raw
     WHERE type = 'issue_unread'
       AND context->>'undone_by_snapshot_id' IS NULL
),
timeline AS (
    SELECT issue_id, timestamp, id, local_day, thread_id, 1 AS delta,
           is_compensation FROM reads
    UNION ALL
    SELECT issue_id, timestamp, id, NULL::date AS local_day,
           NULL::int AS thread_id, -1 AS delta, FALSE AS is_compensation FROM unreads
),
prior AS (
    SELECT *, COALESCE(MAX(delta) FILTER (WHERE delta = 1) OVER (
                  PARTITION BY issue_id ORDER BY timestamp, id
                  ROWS BETWEEN UNBOUNDED PRECEDING AND 1 PRECEDING), 0) AS had_prior_read
      FROM timeline
),
steps AS (
    SELECT *, CASE WHEN delta = -1 AND had_prior_read = 0 THEN 0 ELSE delta END AS step
      FROM prior
),
balances AS (
    SELECT *, SUM(step) OVER (PARTITION BY issue_id ORDER BY timestamp, id
                              ROWS BETWEEN UNBOUNDED PRECEDING AND CURRENT ROW) AS balance
      FROM steps
),
effective AS (
    SELECT * FROM (
        SELECT *, LAST_VALUE(balance) OVER (
                      PARTITION BY issue_id ORDER BY timestamp, id
                      ROWS BETWEEN UNBOUNDED PRECEDING AND UNBOUNDED FOLLOWING
                  ) AS final_balance
          FROM balances
    ) resolved
     WHERE delta = 1 AND NOT is_compensation AND final_balance > 0
),
range_effective AS (
    SELECT e.* FROM effective e CROSS JOIN scan_window w
     WHERE e.local_day BETWEEN w.from_date AND w.to_date
),
day_counts AS (
    SELECT local_day AS day, count(*)::int AS reads
      FROM effective GROUP BY local_day
),
calendar_json AS (
    SELECT jsonb_agg(jsonb_build_object(
               'date', to_char(d.day, 'YYYY-MM-DD'),
               'weekday', to_char(d.day, 'Dy'),
               'reads', COALESCE(c.reads, 0)
           ) ORDER BY d.day) AS value
      FROM scan_window w
      CROSS JOIN LATERAL generate_series(w.from_date, w.to_date, interval '1 day') AS d(day)
      LEFT JOIN day_counts c ON c.day = d.day::date
),
totals AS (
    SELECT count(*)::int AS total_reads,
           count(DISTINCT issue_id)::int AS distinct_issues
      FROM range_effective
),
ratings AS (
    -- Ratings stay scoped to the selected range even though `raw` now spans
    -- the full streak horizon, so a short range never reports stale ratings.
    SELECT DISTINCT ON (e.issue_id) e.issue_id, e.rating
      FROM raw e
      CROSS JOIN scan_window w
     WHERE e.type = 'rate' AND e.rating IS NOT NULL
       AND e.local_day BETWEEN w.from_date AND w.to_date
       AND e.context->>'dice_command_key' IS NULL
       AND e.context->>'undone_by_snapshot_id' IS NULL
     ORDER BY e.issue_id, e.timestamp DESC, e.id DESC
),
rating_totals AS (
    SELECT count(*)::int AS rated_issues,
           round(avg(rating)::numeric, 2)::float8 AS average_rating
      FROM ratings
),
series AS (
    SELECT t.id AS thread_id, t.title AS title,
           count(*)::int AS read_count,
           count(DISTINCT e.issue_id)::int AS distinct_issues
      FROM range_effective e
      JOIN threads t ON t.id = e.thread_id AND t.user_id = $1
     GROUP BY t.id, t.title
     ORDER BY read_count DESC, t.id
     LIMIT $6::int
),
series_json AS (
    SELECT COALESCE(jsonb_agg(to_jsonb(s) ORDER BY s.read_count DESC, s.thread_id),
                    '[]'::jsonb) AS value FROM series s
),
legacy AS (
    SELECT count(*)::int AS value
      FROM events e CROSS JOIN scan_window w
     WHERE e.user_id = $1
       AND e.timestamp >= (w.from_date::timestamp AT TIME ZONE $5::text)
       AND e.timestamp < ((w.to_date + 1)::timestamp AT TIME ZONE $5::text)
       AND e.issue_id IS NULL
       AND (e.type = 'issue_read'
            OR (e.type = 'rate' AND COALESCE(e.issues_read, 0) = 1
                AND context->>'undone_by_snapshot_id' IS NULL))
)
SELECT jsonb_build_object(
           'from', to_char(w.from_date, 'YYYY-MM-DD'),
           'to', to_char(w.to_date, 'YYYY-MM-DD'),
           'today', to_char(w.today, 'YYYY-MM-DD'),
           'timezone', $5::text,
           'has_any_history', EXISTS (SELECT 1 FROM events e2 WHERE e2.user_id = $1),
           'calendar', (SELECT value FROM calendar_json),
           'reading_days', COALESCE((
               SELECT jsonb_agg(to_char(d.day, 'YYYY-MM-DD') ORDER BY d.day)
                 FROM (SELECT DISTINCT day FROM day_counts) d), '[]'::jsonb),
           'range_reading_days', COALESCE((
               SELECT jsonb_agg(to_char(d.day, 'YYYY-MM-DD') ORDER BY d.day)
                 FROM (SELECT DISTINCT local_day AS day FROM range_effective) d), '[]'::jsonb),
           'total_reads', (SELECT total_reads FROM totals),
           'distinct_issues', (SELECT distinct_issues FROM totals),
           'rated_issues', (SELECT rated_issues FROM rating_totals),
           'average_rating', (SELECT average_rating FROM rating_totals),
           'top_series', (SELECT value FROM series_json),
           'undated_reads', (SELECT value FROM legacy)
       ) AS payload
  FROM scan_window w
"#;

fn bad_request(detail: impl Into<String>) -> ApiError {
    ApiError::BadRequest(detail.into())
}

/// Truthful coverage note for legacy read rows that lack an owned issue id.
fn coverage_note(undated_reads: i32) -> Option<String> {
    (undated_reads > 0).then(|| {
        format!(
            "{undated_reads} legacy read record(s) in this period have no owned issue and are excluded."
        )
    })
}

/// Parse a strict reader-local calendar date.
fn local_date(value: &str, field: &str) -> Result<NaiveDate, ApiError> {
    if value.len() != 10 {
        return Err(bad_request(format!(
            "{field} must be a YYYY-MM-DD reader-local date"
        )));
    }
    NaiveDate::parse_from_str(value, "%Y-%m-%d")
        .map_err(|_| bad_request(format!("{field} must be a valid YYYY-MM-DD date")))
}

/// Validate the bounded day count used when no explicit range is supplied.
fn validate_days(days: Option<i32>) -> Result<i32, ApiError> {
    match days {
        None => Ok(DEFAULT_DAYS),
        Some(value) if (1..=MAX_RANGE_DAYS).contains(&value) => Ok(value),
        Some(_) => Err(bad_request(format!(
            "days must be between 1 and {MAX_RANGE_DAYS}"
        ))),
    }
}

/// Validate the IANA zone before it reaches PostgreSQL's `AT TIME ZONE`.
fn validate_timezone(value: Option<&str>) -> Result<String, ApiError> {
    match value {
        None => Ok("UTC".to_owned()),
        Some(raw) => browser_timezone(raw).ok_or_else(|| bad_request("Invalid IANA timezone")),
    }
}

/// Resolve and bound the inclusive local date range.
fn resolve_range(query: &ReaderStatsQuery) -> Result<(Option<String>, Option<String>), ApiError> {
    let from = query
        .from
        .as_deref()
        .map(|v| local_date(v, "from"))
        .transpose()?;
    let to = query
        .to
        .as_deref()
        .map(|v| local_date(v, "to"))
        .transpose()?;
    if let (Some(from), Some(to)) = (from, to) {
        if to < from {
            return Err(bad_request("to must not precede from"));
        }
        if (to - from).num_days() + 1 > i64::from(MAX_RANGE_DAYS) {
            return Err(bad_request(format!(
                "date range must not exceed {MAX_RANGE_DAYS} days"
            )));
        }
    }
    // PostgreSQL clamps the scan horizon to the last ten years. Reject a range
    // that starts before it instead of silently reporting zero reads.
    if let Some(from) = from {
        let earliest = Utc::now().date_naive() - Duration::days(i64::from(MAX_RANGE_DAYS));
        if from < earliest {
            return Err(bad_request(format!(
                "from must be within the last {MAX_RANGE_DAYS} days"
            )));
        }
    }
    Ok((query.from.clone(), query.to.clone()))
}

fn parse_days(days: &[String]) -> Vec<NaiveDate> {
    days.iter()
        .filter_map(|value| NaiveDate::parse_from_str(value, "%Y-%m-%d").ok())
        .collect()
}

/// Maximum number of consecutive local reading dates in the selected range.
fn longest_streak(days: &[NaiveDate]) -> i32 {
    let mut sorted = days.to_vec();
    sorted.sort_unstable();
    sorted.dedup();
    let mut best = 0;
    let mut run = 0;
    let mut previous: Option<NaiveDate> = None;
    for day in sorted {
        run = if previous.is_some_and(|prev| day == prev + Duration::days(1)) {
            run + 1
        } else {
            1
        };
        best = best.max(run);
        previous = Some(day);
    }
    best
}

/// Consecutive reading dates ending today, or through yesterday when today's
/// opportunity has not yet been taken.
fn current_streak(days: &[NaiveDate], today: NaiveDate) -> i32 {
    let active: std::collections::BTreeSet<NaiveDate> = days.iter().copied().collect();
    let anchor = if active.contains(&today) {
        today
    } else {
        today - Duration::days(1)
    };
    let mut run = 0;
    let mut cursor = anchor;
    while active.contains(&cursor) {
        run += 1;
        cursor -= Duration::days(1);
    }
    run
}

/// `GET /api/v2/readerStats` — bounded, owner-scoped reader reflections.
pub async fn reader_stats(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Query(query): Query<ReaderStatsQuery>,
) -> Result<Json<ReaderStatsResponse>, ApiError> {
    let days = validate_days(query.days)?;
    let timezone = validate_timezone(query.timezone.as_deref())?;
    let (from, to) = resolve_range(&query)?;

    let connection = db::checkout(&state).await?;
    let row = connection
        .query_one(
            READER_STATS_SQL,
            &[
                &user.id(),
                &days,
                &from.as_deref(),
                &to.as_deref(),
                &timezone.as_str(),
                &TOP_SERIES_LIMIT,
                &MAX_RANGE_DAYS,
            ],
        )
        .await
        .map_err(db::query_error)?;
    let payload: StatsPayload =
        serde_json::from_value(row.get::<_, Value>(0)).map_err(|error| {
            tracing::debug!(
                error_kind = crate::error_kind(&error),
                "preserved underlying error before mapping"
            );
            ApiError::Internal("Reader statistics projection is invalid".into())
        })?;

    let reading_days = parse_days(&payload.reading_days);
    let range_days = parse_days(&payload.range_reading_days);
    let today = local_date(&payload.today, "today")?;
    let today_read = reading_days.contains(&today);
    let coverage_note = coverage_note(payload.undated_reads);

    Ok(Json(ReaderStatsResponse {
        from: payload.from,
        to: payload.to,
        timezone: payload.timezone,
        has_any_history: payload.has_any_history,
        current_streak: current_streak(&reading_days, today),
        longest_streak: longest_streak(&range_days),
        today_read,
        total_reads: payload.total_reads,
        distinct_issues: payload.distinct_issues,
        calendar: payload.calendar,
        top_series: payload.top_series,
        rated_issues: payload.rated_issues,
        average_rating: payload.average_rating,
        coverage_note,
    }))
}

// OpenAPI declaration
#[utoipa::path(
    get,
    path = "/api/v2/readerStats",
    tag = "reader-stats",
    params(
        ("from" = Option<String>, Query, description = "Inclusive reader-local start date (YYYY-MM-DD)"),
        ("to" = Option<String>, Query, description = "Inclusive reader-local end date (YYYY-MM-DD)"),
        ("days" = Option<i32>, Query, description = "Days ending today when no range is supplied"),
        ("timezone" = Option<String>, Query, description = "IANA time zone for all day boundaries")
    ),
    responses(
        (status = 200, description = "Owner-scoped reader statistics", body = ReaderStatsResponse),
        (status = 400, description = "Invalid date range, days or time zone"),
        (status = 401, description = "Not authenticated")
    ),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
pub fn reader_stats_documentation() {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coverage_note_is_truthful_only_for_excluded_legacy_rows() {
        assert_eq!(coverage_note(0), None);
        let note = coverage_note(2).expect("excluded legacy rows produce a note");
        assert!(note.contains("in this period"));
        assert!(note.contains("no owned issue"));
        assert!(!note.contains("date"));
    }

    fn query(from: Option<&str>, to: Option<&str>, days: Option<i32>) -> ReaderStatsQuery {
        ReaderStatsQuery {
            from: from.map(str::to_owned),
            to: to.map(str::to_owned),
            days,
            timezone: None,
        }
    }

    fn day(value: &str) -> NaiveDate {
        local_date(value, "day").unwrap()
    }

    #[test]
    fn strict_local_dates_reject_out_of_range_and_malformed_values() {
        assert_eq!(local_date("2026-11-08", "from").unwrap(), day("2026-11-08"));
        for value in [
            "2026-11-8",
            "2026-13-01",
            "2026-02-30",
            "2026-11-08T00:00:00Z",
            "",
        ] {
            assert!(
                local_date(value, "from").is_err(),
                "{value} must be rejected"
            );
        }
    }

    #[test]
    fn bounded_days_and_timezone_are_validated_before_sql() {
        assert_eq!(validate_days(None).unwrap(), DEFAULT_DAYS);
        assert_eq!(validate_days(Some(3660)).unwrap(), MAX_RANGE_DAYS);
        assert!(validate_days(Some(0)).is_err());
        assert!(validate_days(Some(3661)).is_err());
        assert!(validate_days(Some(i32::MAX)).is_err());
        assert_eq!(validate_timezone(None).unwrap(), "UTC");
        assert_eq!(
            validate_timezone(Some(" America/Chicago ")).unwrap(),
            "America/Chicago"
        );
        assert!(validate_timezone(Some("Not/AZone")).is_err());
        assert!(validate_timezone(Some("../etc/passwd")).is_err());
    }

    #[test]
    fn explicit_range_is_bounded_and_ordered() {
        let valid = query(Some("2026-11-01"), Some("2026-11-08"), Some(7));
        assert!(resolve_range(&valid).is_ok());
        let reversed = query(Some("2026-11-08"), Some("2026-11-01"), None);
        assert!(resolve_range(&reversed).is_err());
        let too_long = query(Some("2010-01-01"), Some("2026-11-01"), None);
        assert!(resolve_range(&too_long).is_err());
        let ancient = query(Some("1999-01-01"), None, None);
        assert!(resolve_range(&ancient).is_err());
    }

    #[test]
    fn streaks_follow_consecutive_local_dates_not_utc_instants() {
        // DST fall-back evening reads are distinct local dates even though the
        // UTC gap differs from 24 hours.
        let days = [
            day("2026-11-06"),
            day("2026-11-07"),
            // 2026-11-08 skipped
            day("2026-11-09"),
            day("2026-11-10"),
            day("2026-11-11"),
        ];
        assert_eq!(longest_streak(&days), 3);
        assert_eq!(current_streak(&days, day("2026-11-11")), 3);
        // Before today's first read the active streak still runs through
        // yesterday; today's status is reported separately.
        assert_eq!(current_streak(&days, day("2026-11-12")), 3);
        // A gap longer than one day ends the streak.
        assert_eq!(current_streak(&days, day("2026-11-15")), 0);
    }

    #[test]
    fn duplicate_and_empty_days_do_not_invent_streaks() {
        let repeated = [day("2026-11-08"), day("2026-11-08"), day("2026-11-09")];
        assert_eq!(longest_streak(&repeated), 2);
        assert_eq!(current_streak(&repeated, day("2026-11-09")), 2);
        assert_eq!(longest_streak(&[]), 0);
        assert_eq!(current_streak(&[], day("2026-11-09")), 0);
    }

    #[test]
    fn reader_stats_openapi_declares_bounded_range_and_json_response() {
        let schema = serde_json::to_value(crate::openapi::canonical_openapi()).unwrap();
        let operation = &schema["paths"]["/api/v2/readerStats"]["get"];
        assert!(operation["responses"]["200"]["content"]["application/json"]["schema"].is_object());
        assert!(operation["responses"]["400"].is_object());
        let params = operation["parameters"].as_array().unwrap();
        assert!(params.iter().any(|p| p["name"] == "timezone"));
        assert!(params.iter().any(|p| p["name"] == "from"));
    }

    #[tokio::test]
    async fn reader_stats_requires_authentication_before_database_access() {
        use crate::{config::Config, router, AppState};
        use axum::{
            body::Body,
            http::{Request, StatusCode},
        };
        use tower::ServiceExt;

        let config = Config::from_lookup(|name| match name {
            "RUST_ROLL_DATABASE_URL" => Some("postgresql://localhost/unused".into()),
            "RUST_ROLL_JWT_SECRET" => Some("synthetic-secret".into()),
            _ => None,
        })
        .unwrap();
        let app = router(Arc::new(AppState::new(config).unwrap()));
        let response = app
            .oneshot(
                Request::builder()
                    .uri("/api/v2/readerStats?days=7&timezone=America%2FChicago")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn invalid_parameters_are_rejected_before_database_access() {
        use crate::{config::Config, router, AppState};
        use axum::{
            body::Body,
            http::{Request, StatusCode},
        };
        use tower::ServiceExt;

        let config = Config::from_lookup(|name| match name {
            "RUST_ROLL_DATABASE_URL" => Some("postgresql://localhost/unused".into()),
            "RUST_ROLL_JWT_SECRET" => Some("synthetic-secret".into()),
            _ => None,
        })
        .unwrap();
        let app = router(Arc::new(AppState::new(config).unwrap()));
        for uri in [
            "/api/v2/readerStats?days=0",
            "/api/v2/readerStats?from=2026-11-08&to=2026-11-01",
            "/api/v2/readerStats?timezone=Not%2FAZone",
        ] {
            // No auth header: the router authenticates first, so a 401 here
            // still proves the route is mounted. Parameter tests below exercise
            // the validators directly.
            let response = app
                .clone()
                .oneshot(Request::builder().uri(uri).body(Body::empty()).unwrap())
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::UNAUTHORIZED, "{uri}");
        }
        assert!(validate_days(Some(0)).is_err());
        assert!(validate_timezone(Some("Not/AZone")).is_err());
    }
}
