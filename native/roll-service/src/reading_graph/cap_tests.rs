use super::*;
use crate::{
    option_inputs::{Prerequisite, ReadingEntry, ReadingList},
    reading_inputs::{CoreReadingInputs, ReadingIssue, ReadingThread, StoredThreadEligibility},
};

/// Build `small` independent two-issue cycles plus, when `ring_issues` is
/// non-zero, one ring cycle over that many issues. Each small cycle mirrors
/// the checked-in fixture: a strict list in reverse position order closed by
/// one reader prerequisite.
fn cyclic_inputs(small: usize, ring_issues: usize) -> (OptionInputs, BTreeMap<i32, String>) {
    let mut threads = vec![];
    let mut issues = vec![];
    let mut stored = vec![];
    let mut lists = vec![];
    let mut prerequisites = vec![];
    let mut names = BTreeMap::new();
    for i in 1..=small {
        let base = i as i32 * 100;
        threads.push(ReadingThread {
            id: i as i32,
            status: "active".into(),
            title: format!("Small {i}"),
        });
        for (offset, position) in [(1, 1), (2, 2)] {
            issues.push(ReadingIssue {
                id: base + offset,
                thread_id: i as i32,
                position,
                status: "unread".into(),
                issue_number: offset.to_string(),
                on_sale_date: None,
            });
        }
        stored.push(StoredThreadEligibility {
            thread_id: i as i32,
            next_issue_id: None,
            is_blocked: false,
            queue_position: 1,
        });
        let list_id = 200 + i as i32;
        names.insert(list_id, format!("Small List {i}"));
        lists.push(ReadingList {
            list_id,
            mode: "strict".into(),
            name: format!("Small List {i}"),
            entries: vec![
                ReadingEntry {
                    issue_id: base + 2,
                    gate: "none".into(),
                    skipped: false,
                },
                ReadingEntry {
                    issue_id: base + 1,
                    gate: "none".into(),
                    skipped: false,
                },
            ],
            overlap_decisions: vec![],
        });
        prerequisites.push(Prerequisite {
            prerequisite_id: 300 + i as i32,
            source_issue_id: base + 1,
            target_issue_id: base + 2,
            origin: "reader".into(),
            provenance: vec![],
        });
    }
    if ring_issues > 0 {
        let first = 1000;
        let last = first + ring_issues as i32 - 1;
        threads.push(ReadingThread {
            id: 90,
            status: "active".into(),
            title: "Ring Saga".into(),
        });
        for issue_id in first..=last {
            issues.push(ReadingIssue {
                id: issue_id,
                thread_id: 90,
                position: issue_id - first + 1,
                status: "unread".into(),
                issue_number: (issue_id - first + 1).to_string(),
                on_sale_date: None,
            });
        }
        stored.push(StoredThreadEligibility {
            thread_id: 90,
            next_issue_id: None,
            is_blocked: false,
            queue_position: 1,
        });
        names.insert(900, "Ring Order".to_string());
        // Natural entry order: the thread-order chain 1000->1001->...->1049 is
        // the only forward path, and the prerequisite below closes it into one
        // 50-edge cycle (a reversed list would shortcut the reported cycle
        // through adjacent natural/list edge pairs).
        lists.push(ReadingList {
            list_id: 900,
            mode: "strict".into(),
            name: "Ring Order".into(),
            entries: (first..=last)
                .map(|issue_id| ReadingEntry {
                    issue_id,
                    gate: "none".into(),
                    skipped: false,
                })
                .collect(),
            overlap_decisions: vec![],
        });
        prerequisites.push(Prerequisite {
            prerequisite_id: 9000,
            source_issue_id: last,
            target_issue_id: first,
            origin: "reader".into(),
            provenance: vec![],
        });
    }
    (
        OptionInputs {
            core: CoreReadingInputs {
                threads,
                issues,
                stored,
            },
            thread_volumes: BTreeMap::new(),
            lists,
            prerequisites,
            excluded_issue_ids: BTreeSet::new(),
            unresolved: vec![],
            roll_tag_filter: None,
            roll_filter_issue_tag_hits: BTreeMap::new(),
            as_of_date: None,
        },
        names,
    )
}

#[test]
fn projection_caps_reported_cycles_and_repairs_at_the_literal_bounds() {
    let (source, names) = cyclic_inputs(10, 0);
    let validated =
        crate::reading_constraints::ValidatedReadingInputs::contained(source.clone(), &names)
            .unwrap();
    let problem = validated.graph_problem().expect("cycles are contained");
    assert_eq!(problem.cycles.len(), 10, "construction precondition");
    // Three stored edges per pair: thread order, list order, prerequisite.
    assert_eq!(
        problem.affected_edges.len(),
        30,
        "construction precondition"
    );

    let graph = project(&source, &validated, None);
    assert_eq!(graph.cycles.len(), 8, "reported cycles cap at 8");
    assert_eq!(graph.repairs.len(), 16, "repair options cap at 16");
}

#[test]
fn projection_caps_reported_edges_at_the_literal_bound() {
    let (source, names) = cyclic_inputs(0, 50);
    let validated =
        crate::reading_constraints::ValidatedReadingInputs::contained(source.clone(), &names)
            .unwrap();
    let problem = validated.graph_problem().expect("ring cycle is contained");
    assert_eq!(problem.cycles.len(), 1, "construction precondition");
    assert!(
        problem.cycles[0].edges.len() > 40,
        "construction precondition: the stored cycle exceeds the report cap"
    );

    let graph = project(&source, &validated, None);
    let reported_edges: usize = graph.cycles.iter().map(|cycle| cycle.edges.len()).sum();
    assert_eq!(reported_edges, 40, "reported edges cap at 40");
}

#[test]
fn projection_caps_affected_collections_at_the_literal_bounds() {
    // 41 independent cycles put one list, one thread and two cyclic issues
    // past the 40-entry reported-collection budget each.
    let (source, names) = cyclic_inputs(41, 0);
    let validated =
        crate::reading_constraints::ValidatedReadingInputs::contained(source.clone(), &names)
            .unwrap();
    let problem = validated.graph_problem().expect("cycles are contained");
    assert_eq!(problem.cycles.len(), 41, "construction precondition");
    assert_eq!(
        problem.affected_edges.len(),
        123,
        "construction precondition: three stored edges per pair"
    );
    assert_eq!(
        problem.affected_list_ids.len(),
        41,
        "construction precondition"
    );
    assert_eq!(
        problem.affected_thread_ids.len(),
        41,
        "construction precondition"
    );
    assert_eq!(
        problem.cyclic_issue_ids.len(),
        82,
        "construction precondition"
    );

    let graph = project(&source, &validated, None);
    assert_eq!(graph.cycles.len(), 8, "reported cycles cap at 8");
    assert_eq!(
        graph.affected_lists.len(),
        40,
        "affected lists cap at the literal bound"
    );
    assert_eq!(
        graph.affected_threads.len(),
        40,
        "affected threads cap at the literal bound"
    );
    assert_eq!(
        graph.cyclic_issue_ids.len(),
        40,
        "cyclic issue ids cap at the literal bound"
    );
    assert_eq!(graph.repairs.len(), 16, "repair options cap at 16");
}
