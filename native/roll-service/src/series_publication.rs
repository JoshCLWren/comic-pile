//! Series publication status and solicitation projection (#7404).
//!
//! Metron supplies provider status and solicitation dates. The bounded refresh
//! reuses unchanged provider matches, caches misses, and estimates fallback
//! status from exact-volume ComicVine evidence using the startup policy.

#![forbid(unsafe_code)]

use crate::{db, metron_provider, ApiError, AppState};
use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{sync::Arc, time::Instant};

mod sql;

/// One refresh pass touches at most this many series, so one cron run never
/// exhausts Metron's burst budget (20/min) or the release-sync deadline.
pub(crate) const MAX_SERIES_PER_REFRESH: i64 = 5;
/// A persisted no-match is retried weekly, not every run.
const NO_MATCH_RECHECK_DAYS: i64 = 7;
/// Solicited issues are read one year ahead; enough for the next issue.
const SOLICITATION_HORIZON_DAYS: i64 = 365;

/// Outcome of one bounded refresh pass. Internal only: the API surface is the
/// Queue row's publication projection, so the release-sync wire is unchanged.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RefreshReport {
    pub checked: usize,
    pub matched: usize,
    pub missing: usize,
    pub unavailable: usize,
    pub skipped: usize,
    pub failed: usize,
    pub rate_limited: bool,
}

/// Provider state projected on a Queue row. `#[schema(ignore)]` keeps the
/// committed OpenAPI snapshot stable until the contract can be regenerated;
/// the frontend reads the same additive JSON shape.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct SeriesPublication {
    /// `ongoing`, `hiatus`, `ended`, `probably_active`, `probably_ended` or `unknown`.
    pub status: String,
    /// Human label: Ongoing / Hiatus / Ended / Probably active / Probably ended.
    pub label: String,
    /// `metron`, `comicvine_release_gap` or `none`.
    pub source: String,
    pub year_end: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_issue: Option<SolicitedIssue>,
}

/// Next solicited issue. Dates are exact provider days and independently
/// optional: a known FOC day never invents an on-sale day.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct SolicitedIssue {
    pub issue_number: String,
    pub store_date: Option<String>,
    pub foc_date: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct PublicationRow {
    pub match_state: String,
    pub provider_status: Option<String>,
    pub year_end: Option<i32>,
    pub next_issue_number: Option<String>,
    pub next_store_date: Option<String>,
    pub next_foc_date: Option<String>,
    pub fallback_activity: Option<String>,
}

fn normalized_status(status: Option<&str>) -> Option<&'static str> {
    match status?.trim().to_ascii_lowercase().as_str() {
        "ongoing" => Some("ongoing"),
        "hiatus" => Some("hiatus"),
        "cancelled" | "canceled" | "complete" | "completed" => Some("ended"),
        _ => None,
    }
}

/// Map persisted provider state to the thread display. Provider status wins;
/// the ComicVine release-gap derivation is the only fallback and is labelled
/// as such, never presented as a provider fact.
pub(crate) fn publication_display(row: &PublicationRow) -> Option<SeriesPublication> {
    let provider = if row.match_state == "matched" {
        normalized_status(row.provider_status.as_deref())
    } else {
        None
    };
    let fallback = row.fallback_activity.as_deref();
    let (status, label, source) = match provider {
        Some("ongoing") => ("ongoing", "Ongoing", "metron"),
        Some("hiatus") => ("hiatus", "Hiatus", "metron"),
        Some("ended") => ("ended", "Ended", "metron"),
        _ => match fallback {
            Some("active") => (
                "probably_active",
                "Probably active",
                "comicvine_release_gap",
            ),
            Some("inactive") => ("probably_ended", "Probably ended", "comicvine_release_gap"),
            _ => ("unknown", "Status unknown", "none"),
        },
    };
    let next_issue = row.next_issue_number.as_ref().map(|number| SolicitedIssue {
        issue_number: number.clone(),
        store_date: row.next_store_date.clone(),
        foc_date: row.next_foc_date.clone(),
    });
    // Nothing provider-backed and no observed cadence: omit the line instead
    // of repeating an empty "Status unknown" on every mapped thread.
    if status == "unknown" && next_issue.is_none() {
        return None;
    }
    Some(SeriesPublication {
        status: status.to_string(),
        label: label.to_string(),
        source: source.to_string(),
        year_end: provider.and(row.year_end),
        next_issue,
    })
}

/// A series' own release cadence, derived only from stored ComicVine days.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ReleaseGap {
    activity: &'static str,
    newest: Option<NaiveDate>,
    gap_days: Option<i32>,
}

fn parse_day(raw: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(raw.get(..10)?, "%Y-%m-%d").ok()
}

fn release_days(dates: &Value) -> Vec<NaiveDate> {
    let mut days: Vec<NaiveDate> = dates
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter_map(parse_day)
        .collect();
    days.sort_unstable();
    days.dedup();
    days
}

/// Missing releases never prove cancellation. Keep positive, exact-volume
/// release evidence for a bounded grace period; a late issue is not an end.
fn release_gap(
    days: &[NaiveDate],
    latest_store: Option<NaiveDate>,
    today: NaiveDate,
    policy: &crate::config::PublicationPolicy,
) -> ReleaseGap {
    let Some(newest) = days.last().copied() else {
        return ReleaseGap {
            activity: "unknown",
            newest: None,
            gap_days: None,
        };
    };
    let mut gaps: Vec<i64> = days
        .windows(2)
        .map(|pair| (pair[1] - pair[0]).num_days())
        .filter(|gap| *gap > 0)
        .collect();
    gaps.sort_unstable();
    let gap = gaps.get(gaps.len() / 2).map(|upper| {
        let lower = gaps[(gaps.len() - 1) / 2];
        (lower + upper + 1) / 2
    });
    let elapsed = (today - newest).num_days();
    let recent_sale = latest_store.is_some_and(|day| (today - day).num_days() <= policy.singleton_days);
    // A year of distinct release dates supports a longer hiatus than a short run.
    let floor = if days.len() >= policy.sustained_release_count {
        policy.maximum_grace_days
    } else {
        policy.minimum_grace_days
    };
    let within_cadence = gap.is_some_and(|days| {
        elapsed <= (policy.cadence_multiplier * days).clamp(floor, policy.maximum_grace_days)
    });
    ReleaseGap {
        activity: if elapsed >= i64::from(policy.inactive_after_days) {
            "inactive"
        } else if recent_sale || within_cadence {
            "active"
        } else {
            "unknown"
        },
        newest: Some(newest),
        gap_days: gap.and_then(|days| i32::try_from(days).ok()),
    }
}

#[derive(Debug, Clone)]
struct PublicationWrite {
    match_state: &'static str,
    metron_series_id: Option<i64>,
    provider_status: Option<String>,
    year_end: Option<i32>,
    issue_count: Option<i32>,
    series_type: Option<String>,
    provider_modified_at: Option<String>,
    next_issue_number: Option<String>,
    next_store_date: Option<NaiveDate>,
    next_foc_date: Option<NaiveDate>,
    fallback: ReleaseGap,
    checked_at: Option<DateTime<Utc>>,
}

impl PublicationWrite {
    fn fallback_only(match_state: &'static str, fallback: ReleaseGap) -> Self {
        Self {
            match_state,
            metron_series_id: None,
            provider_status: None,
            year_end: None,
            issue_count: None,
            series_type: None,
            provider_modified_at: None,
            next_issue_number: None,
            next_store_date: None,
            next_foc_date: None,
            fallback,
            // The fallback row records the attempt, so rotation sees it as
            // considered even when no provider answer was available.
            checked_at: Some(Utc::now()),
        }
    }
}

fn volume_id(external_id: &str) -> Option<u32> {
    external_id
        .trim()
        .strip_prefix("4050-")
        .unwrap_or(external_id.trim())
        .parse::<u32>()
        .ok()
        .filter(|id| *id > 0)
}

fn existing_recheck_blocked(
    match_state: Option<&str>,
    checked_at: Option<DateTime<Utc>>,
    now: DateTime<Utc>,
) -> bool {
    match_state == Some("none")
        && checked_at
            .is_some_and(|checked| now - checked < chrono::Duration::days(NO_MATCH_RECHECK_DAYS))
}

/// Refresh publication state for this owner's confirmed series identities.
/// Provider failures never fail the release sync they ride on: the caller gets
/// an honest report and a later run retries.
pub(crate) async fn refresh_for_user(
    state: &Arc<AppState>,
    user_id: i32,
    deadline: Option<Instant>,
    manual: bool,
) -> Result<RefreshReport, ApiError> {
    let api_key = metron_provider::api_key();
    refresh_for_user_at(
        state,
        user_id,
        api_key.as_deref(),
        Utc::now().date_naive(),
        deadline,
        manual,
    )
    .await
}

/// Injectable clock and credential so tests never mutate process environment
/// state or depend on the wall clock.
pub(crate) async fn refresh_for_user_at(
    state: &Arc<AppState>,
    user_id: i32,
    api_key: Option<&str>,
    today: NaiveDate,
    deadline: Option<Instant>,
    manual: bool,
) -> Result<RefreshReport, ApiError> {
    let connection = db::checkout(state).await?;
    let rows = connection
        .query(
            sql::SERIES_SQL,
            &[
                &user_id,
                &MAX_SERIES_PER_REFRESH,
                &today,
                &manual,
                &state.publication_policy.inactive_after_days,
            ],
        )
        .await
        .map_err(db::query_error)?;
    drop(connection);

    let mut report = RefreshReport::default();
    let mut writes: Vec<(i32, i32, PublicationWrite)> = Vec::new();
    // Considered rows that persist no provider change still advance the
    // rotation cursor, so the next bounded batch starts after them.
    let mut touches: Vec<(i32, i32)> = Vec::new();
    for row in rows {
        if deadline.is_some_and(|limit| Instant::now() >= limit) {
            break;
        }
        report.checked += 1;
        let thread_id: i32 = row.get(0);
        let identity_id: i32 = row.get(1);
        let external_id: String = row.get(2);
        let mut fallback = release_gap(
            &release_days(&row.get(3)),
            row.get(8),
            today,
            &state.publication_policy,
        );
        if fallback.activity == "active" && row.get::<_, bool>(9) {
            fallback.activity = "unknown";
        }
        let existing_state: Option<String> = row.get(4);
        let existing_series: Option<i64> = row.get(5);
        let existing_modified: Option<String> = row.get(6);
        let existing_checked: Option<DateTime<Utc>> = row.get(7);

        let Some(api_key) = api_key else {
            if existing_state.as_deref() == Some("matched") {
                report.skipped += 1;
                touches.push((thread_id, identity_id));
                continue;
            }
            report.unavailable += 1;
            writes.push((
                thread_id,
                identity_id,
                PublicationWrite::fallback_only("unavailable", fallback),
            ));
            continue;
        };
        let Some(comicvine_id) = volume_id(&external_id) else {
            report.failed += 1;
            continue;
        };
        if !manual && existing_recheck_blocked(existing_state.as_deref(), existing_checked, Utc::now()) {
            // Keep the weekly retry clock: this checked_at is what makes the
            // persisted no-match due again, so a skip must not advance it.
            report.skipped += 1;
            continue;
        }
        match metron_provider::lookup_series(&state.outbound, api_key, comicvine_id).await {
            Ok(Some(series)) => {
                if existing_state.as_deref() == Some("matched")
                    && existing_series == Some(series.id)
                    && series.modified.is_some()
                    && existing_modified == series.modified
                {
                    report.skipped += 1;
                    touches.push((thread_id, identity_id));
                    continue;
                }
                match metron_provider::issues_in_store_range(
                    &state.outbound,
                    api_key,
                    series.id,
                    today,
                    today + chrono::Duration::days(SOLICITATION_HORIZON_DAYS),
                )
                .await
                {
                    Ok(issues) => {
                        let next = metron_provider::next_solicited(&issues, today);
                        report.matched += 1;
                        writes.push((
                            thread_id,
                            identity_id,
                            PublicationWrite {
                                match_state: "matched",
                                metron_series_id: Some(series.id),
                                provider_status: series.status,
                                year_end: series.year_end,
                                issue_count: series.issue_count,
                                series_type: series.series_type,
                                provider_modified_at: series.modified,
                                next_issue_number: next.as_ref().map(|issue| issue.number.clone()),
                                next_store_date: next
                                    .as_ref()
                                    .and_then(|issue| issue.store_date.as_deref())
                                    .and_then(parse_day),
                                next_foc_date: next
                                    .as_ref()
                                    .and_then(|issue| issue.foc_date.as_deref())
                                    .and_then(parse_day),
                                fallback,
                                checked_at: Some(Utc::now()),
                            },
                        ));
                    }
                    Err(metron_provider::MetronFailure::RateLimited { .. }) => {
                        report.rate_limited = true;
                        break;
                    }
                    Err(_) => {
                        report.failed += 1;
                        if existing_state.as_deref() == Some("matched") {
                            touches.push((thread_id, identity_id));
                        } else {
                            writes.push((
                                thread_id,
                                identity_id,
                                PublicationWrite::fallback_only("unavailable", fallback),
                            ));
                        }
                    }
                }
            }
            Ok(None) if existing_state.as_deref() == Some("matched") => {
                // An empty lookup is not evidence that a known series changed status.
                report.skipped += 1;
                touches.push((thread_id, identity_id));
            }
            Ok(None) => {
                report.missing += 1;
                writes.push((
                    thread_id,
                    identity_id,
                    PublicationWrite::fallback_only("none", fallback),
                ));
            }
            Err(metron_provider::MetronFailure::RateLimited { .. }) => {
                report.rate_limited = true;
                break;
            }
            Err(_) => {
                report.failed += 1;
                if existing_state.as_deref() == Some("matched") {
                    touches.push((thread_id, identity_id));
                } else {
                    writes.push((
                        thread_id,
                        identity_id,
                        PublicationWrite::fallback_only("unavailable", fallback),
                    ));
                }
            }
        }
    }

    if !writes.is_empty() || !touches.is_empty() {
        let connection = db::checkout(state).await?;
        for (thread_id, identity_id, write) in writes {
            let updated = connection
                .execute(
                    sql::UPSERT_SQL,
                    &[
                        &thread_id,
                        &identity_id,
                        &write.match_state,
                        &write.metron_series_id,
                        &write.provider_status,
                        &write.year_end,
                        &write.issue_count,
                        &write.series_type,
                        &write.provider_modified_at,
                        &write.next_issue_number,
                        &write.next_store_date,
                        &write.next_foc_date,
                        &write.fallback.activity,
                        &write.fallback.newest,
                        &write.fallback.gap_days,
                        &write.checked_at,
                    ],
                )
                .await
                .map_err(db::query_error)?;
            if updated == 0 {
                touches.push((thread_id, identity_id));
            }
        }
        for (thread_id, identity_id) in touches {
            connection
                .execute(sql::TOUCH_SQL, &[&thread_id, &identity_id])
                .await
                .map_err(db::query_error)?;
        }
    }
    Ok(report)
}

#[cfg(test)]
mod tests;
