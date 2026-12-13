//! Upcoming-release projection for the Queue (#6659).
//!
//! A release is *upcoming* when one canonical, unread, non-excluded issue has a
//! reader-entered on-sale day later than the documented local release day
//! (`America/Chicago`, the same as-of clock the canonical eligibility
//! evaluator uses). The projection is derived from the already-loaded reading
//! inputs, so it adds no query, no provider lookup and no scheduled write.
//!
//! The summary is deliberately issue-level and complete for the thread: an
//! issue later in a series is reported even when the earlier frontier is
//! already released. It never changes order, status or stored queue position;
//! the Queue filter only selects threads that have at least one such issue.

use crate::reading_inputs::CoreReadingInputs;
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap};

/// Bounded exact issues carried per thread. The count stays authoritative for
/// the rest, so a very long upcoming run cannot inflate one Queue page.
pub const UPCOMING_ISSUE_LIMIT: usize = 20;

/// One upcoming exact issue shown on its series card.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct ThreadUpcomingIssue {
    pub issue_id: i32,
    pub issue_number: String,
    /// Exact on-sale day (`YYYY-MM-DD`).
    pub on_sale_date: String,
}

/// Per-thread upcoming-release summary and its bounded issue rows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct ThreadUpcomingSummary {
    /// Every upcoming unread canonical issue in the thread, not just the
    /// bounded rows below.
    pub issue_count: i32,
    /// Earliest on-sale day across the whole thread (`YYYY-MM-DD`).
    pub next_on_sale_date: String,
    /// Bounded rows in series order (position, id).
    pub issues: Vec<ThreadUpcomingIssue>,
    /// True when `issue_count` exceeds the returned `issues`.
    pub issue_limit_reached: bool,
}

/// Project upcoming releases for every thread in the loaded snapshot.
///
/// Unknown as-of days (older deployments or unit fixtures) preserve legacy
/// behavior by projecting nothing. Read, excluded and reconciled-alias rows are
/// never upcoming: aliases are already absent from [`CoreReadingInputs`], and
/// this function applies the same read/exclusion visibility rule as the
/// canonical unread count.
pub fn summarize(
    core: &CoreReadingInputs,
    excluded_issue_ids: &BTreeSet<i32>,
    as_of_date: Option<NaiveDate>,
) -> HashMap<i32, ThreadUpcomingSummary> {
    let Some(today) = as_of_date else {
        return HashMap::new();
    };
    let mut rows: HashMap<i32, Vec<(i32, i32, String, String)>> = HashMap::new();
    for issue in &core.issues {
        eprintln!(
            "DEBUG summarize id={} thread={} status={} date={:?} excluded={} today={today}",
            issue.id,
            issue.thread_id,
            issue.status,
            issue.on_sale_date,
            excluded_issue_ids.contains(&issue.id)
        );
        if issue.status != "unread" || excluded_issue_ids.contains(&issue.id) {
            continue;
        }
        let Some(raw) = issue.on_sale_date.as_deref() else {
            continue;
        };
        let Ok(on_sale) = NaiveDate::parse_from_str(raw, "%Y-%m-%d") else {
            continue;
        };
        if on_sale <= today {
            continue;
        }
        rows.entry(issue.thread_id).or_default().push((
            issue.position,
            issue.id,
            issue.issue_number.clone(),
            raw.to_string(),
        ));
    }

    rows.into_iter()
        .map(|(thread_id, mut issues)| {
            issues.sort_by_key(|(position, id, _, _)| (*position, *id));
            let issue_count = issues.len();
            let next_on_sale_date = issues
                .iter()
                .map(|(_, _, _, date)| date.as_str())
                .min()
                .unwrap_or_default()
                .to_string();
            let issues: Vec<ThreadUpcomingIssue> = issues
                .into_iter()
                .take(UPCOMING_ISSUE_LIMIT)
                .map(
                    |(_, issue_id, issue_number, on_sale_date)| ThreadUpcomingIssue {
                        issue_id,
                        issue_number,
                        on_sale_date,
                    },
                )
                .collect();
            (
                thread_id,
                ThreadUpcomingSummary {
                    issue_count: i32::try_from(issue_count).unwrap_or(i32::MAX),
                    next_on_sale_date,
                    issue_limit_reached: issue_count > issues.len(),
                    issues,
                },
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reading_inputs::{ReadingIssue, ReadingThread};

    fn issue(
        id: i32,
        thread_id: i32,
        position: i32,
        status: &str,
        on_sale_date: Option<&str>,
    ) -> ReadingIssue {
        ReadingIssue {
            id,
            thread_id,
            position,
            status: status.to_string(),
            issue_number: position.to_string(),
            on_sale_date: on_sale_date.map(str::to_string),
        }
    }

    fn core(issues: Vec<ReadingIssue>) -> CoreReadingInputs {
        CoreReadingInputs {
            threads: vec![ReadingThread {
                id: 1,
                status: "active".to_string(),
                title: "Absolute Batman: Beyond Ark M".to_string(),
            }],
            issues,
            stored: vec![],
        }
    }

    fn day(raw: &str) -> NaiveDate {
        NaiveDate::parse_from_str(raw, "%Y-%m-%d").expect("fixture day")
    }

    #[test]
    fn future_unread_issues_are_upcoming_and_released_read_or_excluded_are_not() {
        let inputs = core(vec![
            issue(1, 1, 1, "unread", Some("2026-12-11")),
            issue(2, 1, 2, "unread", Some("2026-12-16")),
            issue(3, 1, 3, "unread", Some("2026-12-20")),
            issue(4, 1, 4, "read", Some("2026-12-24")),
            issue(5, 1, 5, "unread", Some("2026-12-23")),
            issue(6, 1, 6, "unread", None),
        ]);
        let excluded = BTreeSet::from([5]);
        let summary = summarize(&inputs, &excluded, Some(day("2026-12-11")));
        let thread = &summary[&1];
        assert_eq!(thread.issue_count, 2);
        assert_eq!(thread.next_on_sale_date, "2026-12-16");
        assert_eq!(
            thread.issues,
            vec![
                ThreadUpcomingIssue {
                    issue_id: 2,
                    issue_number: "2".into(),
                    on_sale_date: "2026-12-16".into(),
                },
                ThreadUpcomingIssue {
                    issue_id: 3,
                    issue_number: "3".into(),
                    on_sale_date: "2026-12-20".into(),
                },
            ]
        );
        assert!(!thread.issue_limit_reached);
    }

    #[test]
    fn release_day_and_unknown_as_of_do_not_report_upcoming() {
        let inputs = core(vec![issue(1, 1, 1, "unread", Some("2026-12-16"))]);
        assert!(summarize(&inputs, &BTreeSet::new(), Some(day("2026-12-16"))).is_empty());
        assert!(summarize(&inputs, &BTreeSet::new(), Some(day("2026-12-17"))).is_empty());
        assert!(summarize(&inputs, &BTreeSet::new(), None).is_empty());
    }

    #[test]
    fn malformed_dates_do_not_crash_or_fabricate_an_upcoming_issue() {
        let inputs = core(vec![
            issue(1, 1, 1, "unread", Some("2026-13-40")),
            issue(2, 1, 2, "unread", Some("not-a-date")),
            issue(3, 1, 3, "unread", Some("2026-12-17")),
        ]);
        let summary = summarize(&inputs, &BTreeSet::new(), Some(day("2026-12-11")));
        assert_eq!(summary[&1].issue_count, 1);
        assert_eq!(summary[&1].issues[0].issue_id, 3);
    }

    #[test]
    fn summary_is_bounded_but_the_count_stays_complete() {
        let total = UPCOMING_ISSUE_LIMIT + 3;
        let inputs = core(
            (1..=total)
                .map(|index| {
                    issue(
                        i32::try_from(index).expect("small fixture"),
                        1,
                        i32::try_from(index).expect("small fixture"),
                        "unread",
                        Some("2026-12-20"),
                    )
                })
                .collect(),
        );
        let summary = summarize(&inputs, &BTreeSet::new(), Some(day("2026-12-11")));
        let thread = &summary[&1];
        assert_eq!(
            usize::try_from(thread.issue_count).expect("non-negative"),
            total
        );
        assert_eq!(thread.issues.len(), UPCOMING_ISSUE_LIMIT);
        assert!(thread.issue_limit_reached);
    }
}
