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
    // The analyzer itself stops storing cycles at the reporting cap; the
    // remaining cycles are never materialized into the problem.
    assert_eq!(problem.cycles.len(), 8, "analyzer caps stored cycles at 8");
    // Three stored edges per pair: thread order, list order, prerequisite.
    // Ten cycles stay under the 40 affected-edge cap, so all 30 are stored.
    assert_eq!(
        problem.affected_edges.len(),
        30,
        "construction precondition"
    );
    assert!(
        !problem.analysis_truncated,
        "small graphs analyze exactly, under the traversal budgets"
    );
    assert!(
        problem.analysis_nodes_visited > 0 && problem.analysis_nodes_visited <= 8192,
        "node work is counted and bounded: {}",
        problem.analysis_nodes_visited
    );
    assert!(
        problem.analysis_edges_followed > 0 && problem.analysis_edges_followed <= 32768,
        "edge work is counted and bounded: {}",
        problem.analysis_edges_followed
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
    // Upstream caps: the analyzer never materializes the full 41-cycle
    // problem (123 affected edges, 41 lists/threads, 82 cyclic issues).
    // It stores at most the reporting budgets, while the internal
    // containment sets on the validated inputs stay complete.
    assert_eq!(problem.cycles.len(), 8, "analyzer caps stored cycles at 8");
    assert_eq!(
        problem.affected_edges.len(),
        40,
        "analyzer caps stored affected edges at 40"
    );
    assert_eq!(
        problem.affected_list_ids.len(),
        40,
        "analyzer caps reported affected lists at 40"
    );
    assert_eq!(
        problem.affected_thread_ids.len(),
        40,
        "analyzer caps reported affected threads at 40"
    );
    assert_eq!(
        problem.cyclic_issue_ids.len(),
        40,
        "analyzer caps reported cyclic issue ids at 40"
    );
    assert_eq!(
        validated.cyclic_issue_ids().len(),
        82,
        "internal containment set stays complete: two issues per cycle"
    );
    assert_eq!(
        validated.affected_thread_ids().len(),
        41,
        "internal affected-thread set stays complete"
    );
    assert!(
        !problem.analysis_truncated,
        "41 small cycles fit inside the traversal budgets"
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

#[test]
fn analyzer_stores_exactly_eight_cycles_at_the_at_limit_boundary() {
    let (source, names) = cyclic_inputs(8, 0);
    let validated =
        crate::reading_constraints::ValidatedReadingInputs::contained(source.clone(), &names)
            .unwrap();
    let problem = validated.graph_problem().expect("cycles are contained");
    assert_eq!(problem.cycles.len(), 8, "at-limit graphs store every cycle");
    assert!(
        !problem.analysis_truncated,
        "at-limit graphs analyze exactly"
    );
    assert_eq!(validated.cyclic_issue_ids().len(), 16);
}

fn contained(
    source: OptionInputs,
    names: &BTreeMap<i32, String>,
) -> crate::reading_constraints::ValidatedReadingInputs {
    crate::reading_constraints::ValidatedReadingInputs::contained(source, names).unwrap()
}

#[test]
fn cycles_at_cap_and_one_over_cap_store_eight_upstream() {
    // At-cap (8 cycles) stores every cycle upstream; one over (9) still
    // stores exactly 8 in the analyzer problem, while the internal
    // containment set keeps all 18 cyclic issues.
    let (source, names) = cyclic_inputs(8, 0);
    let validated = contained(source.clone(), &names);
    let problem = validated.graph_problem().expect("cycles are contained");
    assert_eq!(problem.cycles.len(), 8, "at-cap stores all 8 cycles");
    assert!(!problem.analysis_truncated);
    assert_eq!(validated.cyclic_issue_ids().len(), 16);

    let (source, names) = cyclic_inputs(9, 0);
    let validated = contained(source.clone(), &names);
    let problem = validated.graph_problem().expect("cycles are contained");
    assert_eq!(problem.cycles.len(), 8, "over-cap stores 8, not 9");
    assert!(
        !problem.analysis_truncated,
        "9 small cycles fit the budgets"
    );
    assert_eq!(validated.cyclic_issue_ids().len(), 18);
    assert_eq!(project(&source, &validated, None).cycles.len(), 8);
}

#[test]
fn cycle_edges_at_cap_and_one_over_cap() {
    // A ring of N issues stores one N-edge cycle upstream; projection
    // reports at most the literal 40 edges in both cases.
    for (ring_issues, stored_edges) in [(40usize, 40usize), (41, 41)] {
        let (source, names) = cyclic_inputs(0, ring_issues);
        let validated = contained(source.clone(), &names);
        let problem = validated.graph_problem().expect("ring cycle is contained");
        assert_eq!(problem.cycles.len(), 1, "construction precondition");
        assert_eq!(
            problem.cycles[0].edges.len(),
            stored_edges,
            "upstream stored cycle edges for ring={ring_issues}"
        );
        assert_eq!(
            problem.affected_edges.len(),
            40,
            "upstream affected-edge storage caps at 40 for ring={ring_issues}"
        );
        let graph = project(&source, &validated, None);
        let reported: usize = graph.cycles.iter().map(|cycle| cycle.edges.len()).sum();
        assert_eq!(
            reported, 40,
            "reported edges cap at 40 for ring={ring_issues}"
        );
    }
}

#[test]
fn repairs_at_cap_and_one_over_cap() {
    // Ring of N issues yields N+1 distinct repairs (delete list, one
    // delete-entry per non-first target, one delete-prerequisite):
    // ring 15 reaches the literal 16 exactly; ring 16 would yield 17
    // and is capped at 16 with the extra edge present upstream.
    for (ring_issues, stored_affected) in [(15usize, 29usize), (16, 31)] {
        let (source, names) = cyclic_inputs(0, ring_issues);
        let validated = contained(source.clone(), &names);
        let problem = validated.graph_problem().expect("ring cycle is contained");
        assert_eq!(
            problem.affected_edges.len(),
            stored_affected,
            "construction precondition for ring={ring_issues}"
        );
        let graph = project(&source, &validated, None);
        assert_eq!(
            graph.repairs.len(),
            16,
            "repairs cap at the literal bound for ring={ring_issues}"
        );
    }
}

#[test]
fn affected_lists_and_threads_at_cap() {
    // 40 cycles: exactly 40 affected lists and 40 affected threads
    // upstream and reported; the internal sets stay complete (80 cyclic
    // issues reported capped at 40 in the problem).
    let (source, names) = cyclic_inputs(40, 0);
    let validated = contained(source.clone(), &names);
    let problem = validated.graph_problem().expect("cycles are contained");
    assert_eq!(problem.affected_list_ids.len(), 40, "upstream lists at cap");
    assert_eq!(
        problem.affected_thread_ids.len(),
        40,
        "upstream threads at cap"
    );
    assert_eq!(
        problem.cyclic_issue_ids.len(),
        40,
        "upstream cyclic ids capped"
    );
    assert!(!problem.analysis_truncated);
    assert_eq!(validated.cyclic_issue_ids().len(), 80);
    assert_eq!(validated.affected_thread_ids().len(), 40);
    let graph = project(&source, &validated, None);
    assert_eq!(graph.affected_lists.len(), 40);
    assert_eq!(graph.affected_threads.len(), 40);
    assert_eq!(graph.cyclic_issue_ids.len(), 40);
}

#[test]
fn cyclic_issue_ids_at_cap_and_one_over_cap() {
    // 20 cycles = exactly 40 cyclic ids (at-cap, untruncated upstream);
    // 21 cycles = 42 ids, reported/stored capped at 40 upstream while
    // containment keeps all 42.
    let (source, names) = cyclic_inputs(20, 0);
    let validated = contained(source.clone(), &names);
    let problem = validated.graph_problem().expect("cycles are contained");
    assert_eq!(problem.cyclic_issue_ids.len(), 40, "at-cap cyclic ids");
    assert!(!problem.analysis_truncated);
    assert_eq!(validated.cyclic_issue_ids().len(), 40);
    assert_eq!(
        project(&source, &validated, None).cyclic_issue_ids.len(),
        40
    );

    let (source, names) = cyclic_inputs(21, 0);
    let validated = contained(source.clone(), &names);
    let problem = validated.graph_problem().expect("cycles are contained");
    assert_eq!(problem.cyclic_issue_ids.len(), 40, "over-cap cyclic ids");
    assert!(!problem.analysis_truncated);
    assert_eq!(validated.cyclic_issue_ids().len(), 42);
    assert_eq!(
        project(&source, &validated, None).cyclic_issue_ids.len(),
        40
    );
}

#[test]
fn oversized_graph_degrades_without_residual_or_full_topological_scan() {
    // 5000 independent cycles (10000 issues, 15000 edges) plus one
    // healthy thread. The analyzer's work counters must stop exactly at
    // a traversal budget — proving upstream stop, not just capped
    // output — and containment must degrade fail-closed WITHOUT the old
    // unbounded residual/topological recomputation: if a residual
    // fallback scanned the full graph again the internal set would be
    // exactly 10000 and the healthy thread would be ordered/eligible.
    let (mut source, names) = cyclic_inputs(5000, 0);
    source.core.threads.push(ReadingThread {
        id: 9999,
        status: "active".into(),
        title: "Healthy".into(),
    });
    for (issue_id, position) in [(99991, 1), (99992, 2)] {
        source.core.issues.push(ReadingIssue {
            id: issue_id,
            thread_id: 9999,
            position,
            status: "unread".into(),
            issue_number: position.to_string(),
            on_sale_date: None,
        });
    }
    source.core.stored.push(StoredThreadEligibility {
        thread_id: 9999,
        next_issue_id: Some(99991),
        is_blocked: false,
        queue_position: 5001,
    });
    let validated = contained(source, &names);
    let problem = validated.graph_problem().expect("cycles are contained");
    assert!(
        problem.analysis_truncated,
        "oversized graphs exhaust a traversal budget"
    );
    assert!(
        problem.analysis_nodes_visited == 8192 || problem.analysis_edges_followed == 32768,
        "traversal stops exactly at a budget instead of processing all \
         10002 issues / 15000 edges: nodes={} edges={}",
        problem.analysis_nodes_visited,
        problem.analysis_edges_followed
    );
    assert!(
        problem.cycles.len() <= 8,
        "cycles bounded: {}",
        problem.cycles.len()
    );
    assert!(
        problem.affected_edges.len() <= 40,
        "affected edges bounded: {}",
        problem.affected_edges.len()
    );
    assert!(
        problem.cyclic_issue_ids.len() <= 40,
        "reported cyclic ids bounded: {}",
        problem.cyclic_issue_ids.len()
    );
    // Degraded, not residual-exact: the internal sets are partial and
    // bounded by the visit budget, never the full 10000-issue residual.
    assert!(
        validated.cyclic_issue_ids().len() <= 8192 && validated.cyclic_issue_ids().len() < 10000,
        "no full residual scan: {} cyclic ids",
        validated.cyclic_issue_ids().len()
    );
    assert!(
        validated.affected_thread_ids().len() <= 8192,
        "affected threads bounded: {}",
        validated.affected_thread_ids().len()
    );
    assert!(
        validated.topological_order().is_empty(),
        "no full topological recomputation under truncation"
    );
    let frontiers = validated.eligible_frontiers().unwrap();
    assert!(
        frontiers.is_empty(),
        "degraded containment admits no frontier, healthy thread included: {frontiers:?}"
    );
}
