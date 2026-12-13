use super::*;
use crate::option_inputs;
use axum::http::StatusCode;

/// One strict list order plus a reader prerequisite that closes a cycle on
/// thread 8, while thread 9 stays completely unaffected.
fn cyclic_graph_inputs() -> option_inputs::OptionInputs {
    use crate::{
        option_inputs::{OverlapDecision, Prerequisite, ReadingEntry, ReadingList},
        reading_inputs::{CoreReadingInputs, ReadingIssue, ReadingThread, StoredThreadEligibility},
    };
    option_inputs::OptionInputs {
        core: CoreReadingInputs {
            threads: vec![
                ReadingThread {
                    id: 8,
                    status: "active".into(),
                    title: "B.P.R.D.".into(),
                },
                ReadingThread {
                    id: 9,
                    status: "active".into(),
                    title: "Hellboy".into(),
                },
            ],
            issues: vec![
                ReadingIssue {
                    id: 11,
                    thread_id: 8,
                    position: 1,
                    status: "unread".into(),
                    issue_number: "130".into(),
                    on_sale_date: None,
                                    on_sale_date: None,
                },
                ReadingIssue {
                    id: 14,
                    thread_id: 8,
                    position: 2,
                    status: "unread".into(),
                    issue_number: "142".into(),
                    on_sale_date: None,
                                    on_sale_date: None,
                },
                ReadingIssue {
                    id: 91,
                    thread_id: 9,
                    position: 1,
                    status: "unread".into(),
                    issue_number: "1".into(),
                    on_sale_date: None,
                                    on_sale_date: None,
                },
            ],
            stored: vec![
                StoredThreadEligibility {
                    thread_id: 8,
                    next_issue_id: Some(11),
                    is_blocked: false,
                    queue_position: 1,
                },
                StoredThreadEligibility {
                    thread_id: 9,
                    next_issue_id: Some(91),
                    is_blocked: false,
                    queue_position: 2,
                },
            ],
        },
        thread_volumes: std::collections::BTreeMap::new(),
        lists: vec![ReadingList {
            list_id: 7,
            mode: "strict".into(),
            name: "Julix".into(),
            entries: vec![
                ReadingEntry {
                    issue_id: 14,
                    gate: "none".into(),
                    skipped: false,
                },
                ReadingEntry {
                    issue_id: 11,
                    gate: "none".into(),
                    skipped: false,
                },
            ],
            overlap_decisions: vec![] as Vec<OverlapDecision>,
        }],
        prerequisites: vec![Prerequisite {
            prerequisite_id: 5,
            source_issue_id: 11,
            target_issue_id: 14,
            origin: "reader".into(),
            provenance: vec![],
        }],
        excluded_issue_ids: std::collections::BTreeSet::new(),
        unresolved: vec![],
        roll_tag_filter: None,
        roll_filter_issue_tag_hits: std::collections::BTreeMap::new(),
    }
    as_of_date: None,
}

#[test]
fn graph_health_rides_the_eligible_snapshot_and_keeps_cycles_visible() {
    let response = select_eligible(cyclic_graph_inputs(), Some(20), &HashSet::new()).unwrap();
    assert_eq!(
        response.graph_status,
        crate::reading_graph::ReadingGraphStatus::Cycle,
        "a cycle is reported even when the die is full"
    );
    assert!(
        response.issue_ids.contains(&91),
        "the unaffected series stays playable: {:?}",
        response.issue_ids
    );

    // A healthy snapshot reports ok from the exact same one validation.
    let mut healthy = cyclic_graph_inputs();
    healthy.prerequisites.clear();
    healthy.lists[0].entries.truncate(1);
    let response = select_eligible(healthy, Some(20), &HashSet::new()).unwrap();
    assert_eq!(
        response.graph_status,
        crate::reading_graph::ReadingGraphStatus::Ok
    );

    // An unresolved reference keeps failing closed: Roll never reports a
    // fabricated healthy pool for a snapshot no evaluator may trust.
    let mut invalid = cyclic_graph_inputs();
    invalid.unresolved.push(option_inputs::UnresolvedReference {
        kind: "list_entry",
        object_id: 999,
    });
    assert_eq!(
        crate::reading_graph::ReadingGraphStatus::of(&invalid, None),
        crate::reading_graph::ReadingGraphStatus::Invalid
    );
    let error = select_eligible(invalid, Some(20), &HashSet::new()).unwrap_err();
    assert_eq!(error.status(), StatusCode::INTERNAL_SERVER_ERROR);
}
