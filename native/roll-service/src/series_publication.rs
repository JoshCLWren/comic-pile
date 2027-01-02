//! Series publication status and solicitation projection (#7404).
//!
//! Metron supplies provider status and solicitation dates. The bounded refresh
//! ([`refresh`]) reuses unchanged provider matches, caches misses, and estimates
//! fallback status from exact-volume ComicVine evidence using the startup policy.

#![forbid(unsafe_code)]

use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

mod refresh;
mod sql;

pub(crate) use refresh::refresh_and_log;
#[cfg(test)]
use refresh::{refresh_all_at, refresh_for_user_at};
#[cfg(test)]
use crate::AppState;
#[cfg(test)]
use std::sync::Arc;

/// One refresh pass checks at most this many distinct ComicVine volumes, so one
/// cron run never exhausts Metron's burst budget (20/min) or the release-sync
/// deadline. Several threads on one volume share one slot and one lookup.
pub(crate) const MAX_SERIES_PER_REFRESH: i64 = 5;
/// A persisted no-match is retried weekly, not every run.
const NO_MATCH_RECHECK_DAYS: i32 = 7;
/// Solicited issues are read one year ahead; enough for the next issue.
const SOLICITATION_HORIZON_DAYS: i64 = 365;

/// Outcome of one bounded refresh pass, counted per ComicVine volume. Internal
/// only: the API surface is the Queue row's publication projection, so the
/// release-sync wire is unchanged.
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

#[cfg(test)]
mod tests;
#[cfg(test)]
mod volume_tests;
