//! Extracted from the inline `reading_constraints` test module to keep
//! the source file under its size-ratchet cap (no assertions changed).

use super::*;
use crate::{
    option_inputs::{ReadingEntry, ReadingList},
    reading_inputs::{CoreReadingInputs, ReadingIssue, ReadingThread, StoredThreadEligibility},
};

    #[test]
    fn loose_list_after_previous_named_handoff_issue_4199() {
        // Issue #4199: loose multi-series list. Independent titles advance,
        // but an entry with after_previous waits for the immediately preceding
        // included entry. Here: Ultimate Black Panther #19 (bp19) before
        // Ultimate Spider-Man #20 (sm20). Other loose-list series not stalled.
        //
        // Threads: USM (thread 1), UBP (thread 2), UXM (thread 3, independent)
        // USM:  #19 read (sm19), #20 unread (sm20, after_previous behind bp19)
        // UBP:  #11 unread (bp11), #19 unread (bp19)
        // UXM:  #5  unread (xm5) - independent, gate none
        let source = OptionInputs {
            core: CoreReadingInputs {
                threads: vec![
                    ReadingThread {
                        id: 1,
                        status: "active".into(),
                        title: "Ultimate Spider-Man".into(),
                    },
                    ReadingThread {
                        id: 2,
                        status: "active".into(),
                        title: "Ultimate Black Panther".into(),
                    },
                    ReadingThread {
                        id: 3,
                        status: "active".into(),
                        title: "Ultimate X-Men".into(),
                    },
                ],
                issues: vec![
                    ReadingIssue {
                        id: 101,
                        thread_id: 1,
                        position: 19,
                        status: "read".into(),
                        issue_number: "19".into(),
                        on_sale_date: None,
                    },
                    ReadingIssue {
                        id: 102,
                        thread_id: 1,
                        position: 20,
                        status: "unread".into(),
                        issue_number: "20".into(),
                        on_sale_date: None,
                    },
                    ReadingIssue {
                        id: 201,
                        thread_id: 2,
                        position: 11,
                        status: "unread".into(),
                        issue_number: "11".into(),
                        on_sale_date: None,
                    },
                    ReadingIssue {
                        id: 219,
                        thread_id: 2,
                        position: 19,
                        status: "unread".into(),
                        issue_number: "19".into(),
                        on_sale_date: None,
                    },
                    ReadingIssue {
                        id: 301,
                        thread_id: 3,
                        position: 5,
                        status: "unread".into(),
                        issue_number: "5".into(),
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
                    StoredThreadEligibility {
                        thread_id: 3,
                        next_issue_id: None,
                        is_blocked: false,
                        queue_position: 3,
                    },
                ],
            },
            thread_volumes: BTreeMap::new(),
            lists: vec![ReadingList {
                list_id: 1000008,
                mode: "loose".into(),
                name: "Ultimate Universe".into(),
                entries: vec![
                    ReadingEntry {
                        issue_id: 101,
                        gate: "none".into(),
                        skipped: false,
                    }, // SM #19 read
                    ReadingEntry {
                        issue_id: 201,
                        gate: "none".into(),
                        skipped: false,
                    }, // BP #11
                    ReadingEntry {
                        issue_id: 219,
                        gate: "none".into(),
                        skipped: false,
                    }, // BP #19
                    ReadingEntry {
                        issue_id: 102,
                        gate: "after_previous".into(),
                        skipped: false,
                    }, // SM #20 waits for BP #19
                    ReadingEntry {
                        issue_id: 301,
                        gate: "none".into(),
                        skipped: false,
                    }, // UXM #5 independent
                ],
                overlap_decisions: vec![],
            }],
            prerequisites: vec![],
            excluded_issue_ids: BTreeSet::new(),
            unresolved: vec![],
            roll_tag_filter: None,
            roll_filter_issue_tag_hits: std::collections::BTreeMap::new(),
            as_of_date: None,
        };

        // Before BP #19 is read: SM #20 blocked by after_previous on BP #19.
        // BP #19 itself is behind BP #11 by natural series order, so BP #11 is
        // the BP frontier; BP #11 remains eligible/snoozable (not stalled).
        let contained =
            ValidatedReadingInputs::contained(source.clone(), &BTreeMap::new()).unwrap();
        assert!(contained.graph_problem().is_none());
        let frontiers: Vec<i32> = contained
            .eligible_frontiers()
            .unwrap()
            .into_iter()
            .map(|f| f.issue_id)
            .collect();
        assert!(
            frontiers.contains(&201),
            "BP #11 should be eligible/snoozable: {frontiers:?}"
        );
        assert!(
            !frontiers.contains(&219),
            "BP #19 blocked by natural order behind BP #11: {frontiers:?}"
        );
        assert!(
            frontiers.contains(&301),
            "UXM #5 should be eligible (independent loose-list series): {frontiers:?}"
        );
        assert!(
            !frontiers.contains(&102),
            "SM #20 must NOT be rollable before BP #19 read: {frontiers:?}"
        );

        // After BP #11 and BP #19 are read in natural order: SM #20 becomes eligible.
        let mut after = source;
        for id in [201, 219] {
            if let Some(issue) = after.core.issues.iter_mut().find(|i| i.id == id) {
                issue.status = "read".into();
            }
        }
        let contained_after = ValidatedReadingInputs::contained(after, &BTreeMap::new()).unwrap();
        assert!(contained_after.graph_problem().is_none());
        let frontiers_after: Vec<i32> = contained_after
            .eligible_frontiers()
            .unwrap()
            .into_iter()
            .map(|f| f.issue_id)
            .collect();
        assert!(
            frontiers_after.contains(&102),
            "SM #20 should be eligible after BP #19 read: {frontiers_after:?}"
        );
        assert!(
            frontiers_after.contains(&301),
            "UXM #5 still eligible: {frontiers_after:?}"
        );
    }
