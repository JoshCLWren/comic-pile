//! Upstream-stop proofs for the canonical graph path (round-5 repair):
//! edge materialization, canonical validation and the containment
//! topological order all stop at the shared budget constants instead of
//! materializing the full graph first. Every bound below is the imported
//! production constant, so loosening/removing a production cap (or the
//! pre-checks/charges that enforce it) fails these tests.
use super::recovery_bounds::{
    AnalysisBudget, MAX_ANALYSIS_EDGES_FOLLOWED, MAX_ANALYSIS_NODES_VISITED,
};
use super::*;
use crate::{
    option_inputs::Prerequisite as OptionPrerequisite,
    reading_inputs::{CoreReadingInputs, ReadingIssue, ReadingThread},
};

fn two_issue_inputs(prerequisites: Vec<OptionPrerequisite>) -> OptionInputs {
    OptionInputs {
        core: CoreReadingInputs {
            threads: vec![ReadingThread {
                id: 8,
                status: "active".into(),
                title: "Series".into(),
            }],
            issues: vec![
                ReadingIssue {
                    id: 12,
                    thread_id: 8,
                    position: 1,
                    status: "unread".into(),
                    issue_number: "1".into(),
                    on_sale_date: None,
                },
                ReadingIssue {
                    id: 13,
                    thread_id: 8,
                    position: 2,
                    status: "unread".into(),
                    issue_number: "2".into(),
                    on_sale_date: None,
                },
            ],
            stored: vec![],
        },
        thread_volumes: BTreeMap::new(),
        lists: vec![],
        prerequisites,
        excluded_issue_ids: BTreeSet::new(),
        unresolved: vec![],
        roll_tag_filter: None,
        roll_filter_issue_tag_hits: BTreeMap::new(),
        as_of_date: None,
    }
}

fn over_edge_prerequisites() -> Vec<OptionPrerequisite> {
    (1..=(MAX_GRAPH_EDGES + 1) as i32)
        .map(|id| OptionPrerequisite {
            prerequisite_id: id,
            source_issue_id: 12,
            target_issue_id: 13,
            origin: "reader".into(),
            provenance: vec![],
        })
        .collect()
}

#[test]
fn strict_validation_rejects_edges_over_the_graph_budget_before_materializing_them() {
    // Acyclic if unbounded (all edges 12 -> 13): the old unbounded builder
    // would accept. The bounded builder must reject at the cap instead.
    let inputs = two_issue_inputs(over_edge_prerequisites());
    let error = ValidatedReadingInputs::new(inputs, &BTreeMap::new())
        .err()
        .expect("expected rejection");
    assert!(
        matches!(&error, ValidationError::InvalidSnapshot { message }
            if message == GRAPH_BUDGET_EXCEEDED_MESSAGE),
        "{error:?}"
    );
}

#[test]
fn contained_validation_degrades_at_the_edge_budget_without_the_canonical_scan() {
    let inputs = two_issue_inputs(over_edge_prerequisites());
    let validated = ValidatedReadingInputs::contained(inputs, &BTreeMap::new()).unwrap();
    let problem = validated.graph_problem().expect("degraded problem");
    assert!(problem.analysis_truncated);
    // The prerequisites length pre-check (32768) trips before a single
    // row is examined: work counters stay at zero, proving the stop is
    // upstream of snapshot cloning and edge materialization entirely.
    assert_eq!(problem.analysis_edges_followed, 0);
    assert_eq!(problem.analysis_nodes_visited, 0);
    assert!(validated.topological_order().is_empty());
    assert!(validated.eligible_frontiers().unwrap().is_empty());
}

#[test]
fn contained_validation_degrades_on_issue_count_before_the_snapshot_clone() {
    let mut inputs = two_issue_inputs(vec![]);
    let extra = MAX_GRAPH_ISSUES + 1 - inputs.core.issues.len();
    inputs
        .core
        .issues
        .extend((0..extra).map(|offset| ReadingIssue {
            id: 100 + offset as i32,
            thread_id: 8,
            position: 3 + offset as i32,
            status: "unread".into(),
            issue_number: format!("{}", 3 + offset),
            on_sale_date: None,
        }));
    assert_eq!(inputs.core.issues.len(), MAX_GRAPH_ISSUES + 1);
    // Strict rejects the same over-budget graph as a contract error.
    let error = ValidatedReadingInputs::new(inputs.clone(), &BTreeMap::new())
        .err()
        .expect("expected rejection");
    assert!(
        matches!(&error, ValidationError::InvalidSnapshot { message }
        if message == GRAPH_BUDGET_EXCEEDED_MESSAGE)
    );
    let validated = ValidatedReadingInputs::contained(inputs, &BTreeMap::new()).unwrap();
    let problem = validated.graph_problem().expect("degraded problem");
    assert!(problem.analysis_truncated);
    assert!(validated.topological_order().is_empty());
    assert!(validated.eligible_frontiers().unwrap().is_empty());
}

#[test]
fn canonical_validator_rejects_issue_sets_over_the_graph_budget() {
    let snapshot = Snapshot {
        threads: vec![Thread {
            thread_id: 1,
            name: "Big".into(),
            comicvine_volume_id: None,
        }],
        issues: (1..=(MAX_GRAPH_ISSUES + 1) as i32)
            .map(|id| Issue {
                issue_id: id,
                thread_id: 1,
                position: id,
                status: "unread".into(),
            })
            .collect(),
        lists: vec![],
        prerequisites: vec![],
        excluded_issue_ids: BTreeSet::new(),
    };
    let error = validate(&snapshot).unwrap_err();
    assert!(
        matches!(&error, ValidationError::InvalidSnapshot { message }
        if message == GRAPH_BUDGET_EXCEEDED_MESSAGE)
    );
}

#[test]
fn containment_topological_order_exhausts_its_own_budget_independently_of_scc() {
    // Finding 4 (round 5): the oversized SCC test only proves SCC
    // truncation short-circuits topology. This pins `topological_order`
    // exhausting its own checked budget on a tiny graph: with the budget
    // already at the node cap the build stops before any allocation of
    // the answer, and with it at the edge cap the Kahn pass stops too.
    let snapshot = Snapshot {
        threads: vec![Thread {
            thread_id: 1,
            name: "Tiny".into(),
            comicvine_volume_id: None,
        }],
        issues: vec![
            Issue {
                issue_id: 10,
                thread_id: 1,
                position: 1,
                status: "unread".into(),
            },
            Issue {
                issue_id: 11,
                thread_id: 1,
                position: 2,
                status: "unread".into(),
            },
        ],
        lists: vec![] as Vec<List>,
        prerequisites: vec![],
        excluded_issue_ids: BTreeSet::new(),
    };
    let edges = BTreeSet::from([ConstraintEdge {
        source_issue_id: 10,
        target_issue_id: 11,
        origin: "test".into(),
        prerequisite_origin: None,
        provenance: vec![],
        list_id: None,
    }]);
    let mut node_budget = AnalysisBudget {
        nodes_visited: MAX_ANALYSIS_NODES_VISITED,
        edges_followed: 0,
        truncated: false,
    };
    assert!(topological_order(&snapshot, &edges, &BTreeSet::new(), &mut node_budget).is_none());
    assert!(node_budget.truncated);
    let mut edge_budget = AnalysisBudget {
        nodes_visited: 0,
        edges_followed: MAX_ANALYSIS_EDGES_FOLLOWED,
        truncated: false,
    };
    assert!(topological_order(&snapshot, &edges, &BTreeSet::new(), &mut edge_budget).is_none());
    assert!(edge_budget.truncated);
    // And the same tiny graph orders exactly under a fresh budget.
    let mut fresh = AnalysisBudget::default();
    assert_eq!(
        topological_order(&snapshot, &edges, &BTreeSet::new(), &mut fresh),
        Some(vec![10, 11])
    );
}
