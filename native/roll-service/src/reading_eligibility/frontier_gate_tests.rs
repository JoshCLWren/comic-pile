//! Frontier-gating regression tests: a persisted cycle and a future
//! on-sale date both gate only the affected frontier, never the thread's
//! read history or unrelated readers.

use super::tests::test_inputs;
use super::*;
use crate::{
    option_inputs::{OptionInputs, Prerequisite},
    reading_inputs::{CoreReadingInputs, ReadingIssue, ReadingThread, StoredThreadEligibility},
};
use chrono::NaiveDate;
use std::collections::{BTreeMap, BTreeSet};

#[test]
fn contained_cycle_blocks_only_the_affected_thread() {
    let mut inputs = test_inputs();
    inputs.core.threads.push(ReadingThread {
        id: 3,
        status: "active".to_string(),
        title: "Unaffected series".to_string(),
    });
    inputs.core.issues.push(ReadingIssue {
        id: 30,
        thread_id: 3,
        position: 1,
        status: "unread".to_string(),
        issue_number: "1".to_string(),
        on_sale_date: None,
    });
    inputs.core.stored.push(StoredThreadEligibility {
        thread_id: 3,
        next_issue_id: None,
        is_blocked: false,
        queue_position: 3,
    });
    // An explicit prerequisite, unlike inferred series order, cannot be
    // dropped to make the strict list's opposite order valid.
    inputs.prerequisites.push(Prerequisite {
        prerequisite_id: 1,
        source_issue_id: 10,
        target_issue_id: 11,
        origin: "reader".into(),
        provenance: vec![],
    });
    inputs.lists.push(crate::option_inputs::ReadingList {
        list_id: 1,
        mode: "strict".to_string(),
        name: "Curated".to_string(),
        entries: vec![
            crate::option_inputs::ReadingEntry {
                issue_id: 11,
                gate: "none".to_string(),
                skipped: false,
            },
            crate::option_inputs::ReadingEntry {
                issue_id: 10,
                gate: "none".to_string(),
                skipped: false,
            },
        ],
        overlap_decisions: vec![],
    });
    let validated = ValidatedReadingInputs::contained(inputs, &BTreeMap::new()).unwrap();
    let result = evaluate(&validated).unwrap();
    assert!(!result[&1].eligible);
    assert_eq!(result[&1].blockers[0].kind, "reading_cycle");
    assert!(result[&1].blockers[0].waiting_on_issue_ids.contains(&10));
    // The unrelated series keeps its normal live frontier.
    assert!(result[&3].eligible);
    assert_eq!(result[&3].next_issue_id, Some(30));
}

fn day(raw: &str) -> NaiveDate {
    NaiveDate::parse_from_str(raw, "%Y-%m-%d").expect("fixture date")
}

/// #6657 acceptance sequence: #1 released, #2 future, #3 released, plus an
/// unrelated thread that must never be affected by the gate.
fn sequence_inputs(as_of: NaiveDate) -> ValidatedReadingInputs {
    let inputs = OptionInputs {
        core: CoreReadingInputs {
            threads: vec![
                ReadingThread {
                    id: 1,
                    status: "active".into(),
                    title: "Sequence Series".into(),
                },
                ReadingThread {
                    id: 2,
                    status: "active".into(),
                    title: "Unrelated Series".into(),
                },
            ],
            issues: vec![
                ReadingIssue {
                    id: 11,
                    thread_id: 1,
                    position: 1,
                    status: "read".into(),
                    issue_number: "1".into(),
                    on_sale_date: Some("2026-11-01".into()),
                },
                ReadingIssue {
                    id: 12,
                    thread_id: 1,
                    position: 2,
                    status: "unread".into(),
                    issue_number: "2".into(),
                    on_sale_date: Some("2026-12-20".into()),
                },
                ReadingIssue {
                    id: 13,
                    thread_id: 1,
                    position: 3,
                    status: "unread".into(),
                    issue_number: "3".into(),
                    on_sale_date: Some("2026-12-14".into()),
                },
                ReadingIssue {
                    id: 21,
                    thread_id: 2,
                    position: 1,
                    status: "unread".into(),
                    issue_number: "1".into(),
                    on_sale_date: None,
                },
            ],
            stored: vec![
                StoredThreadEligibility {
                    thread_id: 1,
                    next_issue_id: None,
                    is_blocked: false,
                    queue_position: 1,
                },
                StoredThreadEligibility {
                    thread_id: 2,
                    next_issue_id: None,
                    is_blocked: false,
                    queue_position: 2,
                },
            ],
        },
        thread_volumes: BTreeMap::new(),
        lists: vec![],
        prerequisites: vec![],
        excluded_issue_ids: BTreeSet::new(),
        unresolved: vec![],
        roll_tag_filter: None,
        roll_filter_issue_tag_hits: BTreeMap::new(),
        as_of_date: Some(as_of),
    };
    ValidatedReadingInputs::contained(inputs, &BTreeMap::new()).expect("valid fixture")
}

#[test]
fn future_release_keeps_the_next_frontier_blocked_without_leapfrog_or_collateral_damage() {
    // Dec 16: #2 is future-dated, so thread 1 stays blocked on exactly #2.
    let validated = sequence_inputs(day("2026-12-16"));
    let states = evaluate(&validated).expect("evaluate");
    let first = &states[&1];
    assert!(!first.eligible);
    assert_eq!(first.next_issue_id, Some(12), "#3 must not leapfrog");
    let release = first
        .blockers
        .iter()
        .find(|blocker| blocker.kind == "release_date")
        .expect("typed release blocker");
    assert_eq!(release.release_date.as_deref(), Some("2026-12-20"));
    // The gate never marks the frontier read or excluded.
    let issue12 = validated
        .inputs()
        .core
        .issues
        .iter()
        .find(|issue| issue.id == 12)
        .expect("issue 12");
    assert_eq!(issue12.status, "unread");
    assert!(!validated.inputs().excluded_issue_ids.contains(&12));
    // The unrelated thread keeps its released frontier.
    assert!(states[&2].eligible);

    let frontiers = validated.eligible_frontiers().expect("frontiers");
    assert_eq!(
        frontiers
            .iter()
            .map(|frontier| frontier.thread_id)
            .collect::<Vec<_>>(),
        vec![2],
        "only the unrelated thread is offered"
    );

    // Both runtime candidate projections agree on the same eligible set.
    let evaluated: HashSet<i32> = states
        .values()
        .filter(|state| state.eligible)
        .map(|state| state.thread_id)
        .collect();
    let projected: HashSet<i32> = frontiers
        .iter()
        .map(|frontier| frontier.thread_id)
        .collect();
    assert_eq!(evaluated, projected);

    // Dec 20 (release day): the same row becomes the frontier with no mutation.
    let released = sequence_inputs(day("2026-12-20"));
    let states = evaluate(&released).expect("evaluate");
    assert!(states[&1].eligible);
    assert_eq!(states[&1].next_issue_id, Some(12));
    let frontiers = released.eligible_frontiers().expect("frontiers");
    assert_eq!(
        frontiers
            .iter()
            .map(|frontier| frontier.issue_id)
            .collect::<Vec<_>>(),
        vec![12, 21],
        "both released frontiers, in queue order"
    );
}

#[test]
fn release_gate_coexists_with_list_prerequisite_and_exclusion_semantics() {
    let mut inputs = sequence_inputs(day("2026-12-16")).inputs().clone();
    // A loose-list after_previous edge on the future frontier and a reader
    // prerequisite on the unrelated thread must keep their own meanings while
    // the release gate is active.
    inputs.lists.push(crate::option_inputs::ReadingList {
        list_id: 7,
        mode: "loose".into(),
        name: "Sequenced".into(),
        entries: vec![
            crate::option_inputs::ReadingEntry {
                issue_id: 11,
                gate: "none".into(),
                skipped: false,
            },
            crate::option_inputs::ReadingEntry {
                issue_id: 12,
                gate: "none".into(),
                skipped: false,
            },
            crate::option_inputs::ReadingEntry {
                issue_id: 13,
                gate: "after_previous".into(),
                skipped: false,
            },
        ],
        overlap_decisions: vec![],
    });
    inputs.prerequisites.push(Prerequisite {
        prerequisite_id: 5,
        source_issue_id: 12,
        target_issue_id: 21,
        origin: "reader".into(),
        provenance: vec!["reader".into()],
    });
    inputs.excluded_issue_ids.insert(13);

    let validated = ValidatedReadingInputs::contained(inputs, &BTreeMap::new()).expect("fixture");
    let states = evaluate(&validated).expect("evaluate");

    // The future frontier is gated by the release date, and the prerequisite
    // gate on the unrelated thread is reported independently.
    let first = &states[&1];
    assert!(!first.eligible);
    assert_eq!(first.next_issue_id, Some(12));
    assert!(first
        .blockers
        .iter()
        .any(|blocker| blocker.kind == "release_date"
            && blocker.release_date.as_deref() == Some("2026-12-20")));

    let second = &states[&2];
    assert!(!second.eligible, "prerequisite still blocks thread 2");
    assert!(second.blockers.iter().any(|blocker| {
        blocker.kind == "prerequisite"
            && blocker.waiting_on_issue_ids.contains(&12)
            && blocker.prerequisite_id == Some(5)
    }));

    // On the release day the prerequisite alone still blocks thread 2 while
    // thread 1 returns to its natural frontier.
    let released = {
        let mut inputs = sequence_inputs(day("2026-12-20")).inputs().clone();
        inputs.lists = vec![];
        inputs.prerequisites.push(Prerequisite {
            prerequisite_id: 5,
            source_issue_id: 12,
            target_issue_id: 21,
            origin: "reader".into(),
            provenance: vec!["reader".into()],
        });
        ValidatedReadingInputs::contained(inputs, &BTreeMap::new()).expect("fixture")
    };
    let states = evaluate(&released).expect("evaluate");
    assert!(states[&1].eligible);
    assert!(!states[&2].eligible, "prerequisite semantics unchanged");
}
