//! Upstream-stop proofs for the frontier-audit indexes (round-5 repair):
//! membership lookup is one bounded index pass (not a per-finding
//! `.find()` scan of every entry list) and title/issue lookups materialize
//! only the ids the capped findings need. Bounds are the imported
//! canonical constants, so removing a cap/filter fails these tests.
use super::*;
use crate::option_inputs::{ReadingEntry, ReadingList};
use crate::reading_constraints::{MAX_SNAPSHOT_ENTRIES, MAX_SNAPSHOT_ISSUES, MAX_SNAPSHOT_THREADS};
use crate::reading_inputs::{
    CoreReadingInputs, ReadingIssue, ReadingThread, StoredThreadEligibility,
};
use std::collections::BTreeSet;

fn entry(issue_id: i32) -> ReadingEntry {
    ReadingEntry {
        issue_id,
        gate: "none".into(),
        skipped: false,
    }
}

#[test]
fn membership_index_stops_examining_at_the_snapshot_entries_cap() {
    let over = MAX_SNAPSHOT_ENTRIES + 100;
    let inputs = OptionInputs {
        lists: vec![ReadingList {
            list_id: 7,
            mode: "loose".into(),
            name: "Huge".into(),
            entries: (0..over)
                .map(|offset| entry(900_000 + offset as i32))
                .collect(),
            overlap_decisions: vec![],
        }],
        ..Default::default()
    };
    let (index, examined) = index_list_memberships(&inputs, &HashSet::from([2029]));
    assert_eq!(
        examined, MAX_SNAPSHOT_ENTRIES,
        "index pass stops at the cap"
    );
    assert!(index.is_empty(), "absent candidate materializes nothing");
}

#[test]
fn membership_index_finds_the_target_at_the_end_of_a_huge_list_in_one_pass() {
    let mut entries: Vec<ReadingEntry> = (0..5000).map(|offset| entry(900_000 + offset)).collect();
    entries.push(ReadingEntry {
        issue_id: 2029,
        gate: "hold".into(),
        skipped: false,
    });
    let inputs = OptionInputs {
        lists: vec![ReadingList {
            list_id: 7,
            mode: "loose".into(),
            name: "Huge".into(),
            entries,
            overlap_decisions: vec![],
        }],
        ..Default::default()
    };
    let (index, examined) = index_list_memberships(&inputs, &HashSet::from([2029]));
    assert_eq!(examined, 5001, "one pass, not a rescan per finding");
    let memberships = &index[&2029];
    assert_eq!(memberships.len(), 1);
    assert_eq!(memberships[0].gate, "hold");
    assert_eq!(memberships[0].list_id, 7);
}

fn audit_fixture() -> OptionInputs {
    let mut issues = vec![
        ReadingIssue {
            id: 2028,
            thread_id: 305,
            position: 1,
            status: "read".into(),
            issue_number: "360".into(),
            on_sale_date: None,
        },
        ReadingIssue {
            id: 2029,
            thread_id: 305,
            position: 2,
            status: "unread".into(),
            issue_number: "361".into(),
            on_sale_date: None,
        },
    ];
    // 5000 owned filler issues after the frontier in the same thread, so
    // the frontier's list entry can sit at the end of a huge entry list.
    issues.extend((0..5000i32).map(|offset| ReadingIssue {
        id: 900_000 + offset,
        thread_id: 305,
        position: 3 + offset,
        status: "unread".into(),
        issue_number: format!("{}", 362 + offset),
        on_sale_date: None,
    }));
    let mut entries: Vec<ReadingEntry> =
        (0..5000i32).map(|offset| entry(900_000 + offset)).collect();
    entries.push(entry(2029));
    OptionInputs {
        core: CoreReadingInputs {
            threads: vec![ReadingThread {
                id: 305,
                status: "active".into(),
                title: "Uncanny X-Men".into(),
            }],
            issues,
            stored: vec![StoredThreadEligibility {
                thread_id: 305,
                next_issue_id: Some(2029),
                is_blocked: false,
                queue_position: 1,
            }],
        },
        lists: vec![ReadingList {
            list_id: 7,
            mode: "loose".into(),
            name: "90s crossovers".into(),
            entries,
            overlap_decisions: vec![],
        }],
        excluded_issue_ids: BTreeSet::new(),
        ..Default::default()
    }
}

#[test]
fn audit_finding_membership_comes_from_the_index_with_target_at_list_end() {
    let inputs = audit_fixture();
    let validated = ValidatedReadingInputs::contained(
        inputs.clone(),
        &BTreeMap::from([(7, "90s crossovers".to_string())]),
    )
    .expect("fixture validates");
    let legacy = LegacyDependencyEvidence::from_rows(vec![LegacyDependencyRow {
        id: 1,
        source_issue_id: 424242,
        target_issue_id: 2029,
        origin: Some("converted".into()),
        classification: None,
        provenance: None,
        note: None,
        source_owned: false,
    }]);
    let report = audit_frontiers(&inputs, &validated, &legacy);
    assert_eq!(report.findings.len(), 1, "{report:?}");
    let memberships = &report.findings[0].list_memberships;
    assert_eq!(memberships.len(), 1, "{memberships:?}");
    assert_eq!(memberships[0].list_id, 7);
}

#[test]
fn bounded_lookups_materialize_only_the_needed_ids() {
    let mut threads = vec![
        ReadingThread {
            id: 305,
            status: "active".into(),
            title: "Uncanny X-Men".into(),
        },
        ReadingThread {
            id: 306,
            status: "active".into(),
            title: "X-Men".into(),
        },
    ];
    let mut issues = vec![
        ReadingIssue {
            id: 2029,
            thread_id: 305,
            position: 2,
            status: "unread".into(),
            issue_number: "361".into(),
            on_sale_date: None,
        },
        ReadingIssue {
            id: 2102,
            thread_id: 306,
            position: 2,
            status: "unread".into(),
            issue_number: "1/2".into(),
            on_sale_date: None,
        },
    ];
    for offset in 0..2000i32 {
        threads.push(ReadingThread {
            id: 10_000 + offset,
            status: "active".into(),
            title: format!("Filler {offset}"),
        });
        issues.push(ReadingIssue {
            id: 800_000 + offset,
            thread_id: 10_000 + offset,
            position: 1,
            status: "unread".into(),
            issue_number: "1".into(),
            on_sale_date: None,
        });
    }
    let inputs = OptionInputs {
        core: CoreReadingInputs {
            threads,
            issues,
            stored: vec![],
        },
        ..Default::default()
    };
    let (titles, found, examined) =
        bounded_lookups(&inputs, &HashSet::from([2029, 2102]), &HashSet::from([305]));
    assert_eq!(
        found.keys().copied().collect::<Vec<_>>(),
        vec![2029, 2102],
        "only needed issues materialize"
    );
    assert_eq!(
        titles.keys().copied().collect::<Vec<_>>(),
        vec![305, 306],
        "only frontier/source threads materialize"
    );
    let scan_cap = MAX_SNAPSHOT_ISSUES.saturating_add(MAX_SNAPSHOT_THREADS);
    assert!(
        examined <= scan_cap,
        "scan stops at the combined cap: {examined}"
    );
}
