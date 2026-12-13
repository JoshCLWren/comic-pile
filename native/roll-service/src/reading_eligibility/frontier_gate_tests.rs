//! Frontier-gating regression tests: a persisted cycle and a future
//! on-sale date both gate only the affected frontier, never the thread's
//! read history or unrelated readers.

use super::*;
use super::tests::test_inputs;
use crate::{
    option_inputs::OptionInputs,
    reading_inputs::{CoreReadingInputs, ReadingIssue, ReadingThread, StoredThreadEligibility},
};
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
        // Series order 10 -> 11 conflicts with a strict list that puts 11 first.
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
