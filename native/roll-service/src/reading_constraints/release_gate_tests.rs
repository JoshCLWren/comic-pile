//! #6657: deterministic release-date gate for the canonical evaluator.
//!
//! The as-of clock is a plain calendar day (documented `America/Chicago`
//! policy via the snapshot's `release_context`), so these tests pin the exact
//! day boundaries, the typed blocker payload, and the legacy behavior for
//! unknown dates without touching a database.

use super::*;
use crate::reading_inputs::{
    CoreReadingInputs, ReadingIssue, ReadingThread, StoredThreadEligibility,
};
use chrono::NaiveDate;

fn day(raw: &str) -> NaiveDate {
    NaiveDate::parse_from_str(raw, "%Y-%m-%d").expect("fixture date")
}

/// The #6657 regression fixture: one unmapped, reader-queued issue whose exact
/// on-sale day is known. Nothing else about the row changes between cases.
fn release_inputs(on_sale: Option<&str>, as_of: Option<NaiveDate>) -> OptionInputs {
    OptionInputs {
        core: CoreReadingInputs {
            threads: vec![ReadingThread {
                id: 8,
                status: "active".into(),
                title: "Absolute Batman: Beyond Ark M".into(),
            }],
            issues: vec![ReadingIssue {
                id: 13,
                thread_id: 8,
                position: 1,
                status: "unread".into(),
                issue_number: "1".into(),
                on_sale_date: on_sale.map(str::to_string),
            }],
            stored: vec![StoredThreadEligibility {
                thread_id: 8,
                next_issue_id: None,
                is_blocked: false,
                queue_position: 1,
            }],
        },
        thread_volumes: BTreeMap::new(),
        lists: vec![],
        prerequisites: vec![],
        excluded_issue_ids: BTreeSet::new(),
        unresolved: vec![],
        roll_tag_filter: None,
        roll_filter_issue_tag_hits: BTreeMap::new(),
        as_of_date: as_of,
    }
}

fn validated(inputs: OptionInputs) -> ValidatedReadingInputs {
    ValidatedReadingInputs::contained(inputs, &BTreeMap::new()).expect("valid fixture")
}

#[test]
fn future_on_sale_date_gates_the_frontier_until_the_local_release_day() {
    // Dec 11 and Dec 15: the known-future row is excluded from every candidate
    // projection while the frontier keeps pointing at it.
    for as_of in ["2026-12-11", "2026-12-15"] {
        let inputs = validated(release_inputs(Some("2026-12-16"), Some(day(as_of))));
        let blockers = inputs.frontier_blockers().expect("frontier blockers");
        assert_eq!(blockers.len(), 1, "as_of {as_of}");
        assert_eq!(blockers[0].issue_id, 13, "as_of {as_of}");
        assert_eq!(
            blockers[0].release_date.as_deref(),
            Some("2026-12-16"),
            "as_of {as_of}"
        );
        assert!(
            inputs.eligible_frontiers().expect("frontiers").is_empty(),
            "as_of {as_of}"
        );
    }

    // Dec 16: the same row is eligible with no mutation or sync.
    let inputs = validated(release_inputs(Some("2026-12-16"), Some(day("2026-12-16"))));
    let frontiers = inputs.eligible_frontiers().expect("frontiers");
    assert_eq!(frontiers.len(), 1);
    assert_eq!(frontiers[0].issue_id, 13);
    assert!(inputs.frontier_blockers().expect("blockers")[0]
        .release_date
        .is_none());

    // Postponement to Dec 23 blocks again on Dec 16.
    let postponed = validated(release_inputs(Some("2026-12-23"), Some(day("2026-12-16"))));
    let blockers = postponed.frontier_blockers().expect("frontier blockers");
    assert_eq!(blockers[0].release_date.as_deref(), Some("2026-12-23"));
    assert!(postponed
        .eligible_frontiers()
        .expect("frontiers")
        .is_empty());

    // Clearing the date restores legacy behavior on any as-of day.
    let cleared = validated(release_inputs(None, Some(day("2026-12-11"))));
    let frontiers = cleared.eligible_frontiers().expect("frontiers");
    assert_eq!(frontiers.len(), 1);
    assert_eq!(frontiers[0].issue_id, 13);
}

#[test]
fn is_future_release_gates_only_known_future_days() {
    assert!(is_future_release(
        Some("2026-12-16"),
        Some(day("2026-12-15"))
    ));
    // The release day itself unlocks; never earlier, never later.
    assert!(!is_future_release(
        Some("2026-12-16"),
        Some(day("2026-12-16"))
    ));
    assert!(!is_future_release(
        Some("2026-12-16"),
        Some(day("2026-12-17"))
    ));
    // Unknown or malformed dates and a missing clock preserve legacy behavior.
    assert!(!is_future_release(None, Some(day("2026-12-15"))));
    assert!(!is_future_release(Some("2026-12"), Some(day("2026-12-15"))));
    assert!(!is_future_release(Some("2026-12-16"), None));

    // Documented policy: the as-of day is the America/Chicago calendar day, so
    // a UTC instant just after UTC midnight (still the previous day in
    // Chicago) cannot unlock a release early. The snapshot computes that day in
    // SQL; here we pin the documented timezone constant itself.
    assert_eq!(DEFAULT_RELEASE_TIMEZONE, "America/Chicago");
}

#[test]
fn release_date_blocker_carries_the_exact_day_and_nothing_else() {
    let blocker = release_date_blocker("2026-12-16");
    assert_eq!(blocker.kind, "release_date");
    assert_eq!(blocker.release_date.as_deref(), Some("2026-12-16"));
    assert!(blocker.waiting_on_issue_ids.is_empty());
    assert!(blocker.list_id.is_none());
    assert!(blocker.prerequisite_id.is_none());
    assert!(blocker.gate_issue_id.is_none());
}
