use super::{tests::skip_inputs, *};
use crate::{
    option_inputs::{Prerequisite as OptionPrerequisite, ReadingEntry},
    reading_inputs::{ReadingIssue, ReadingThread},
};
#[test]
fn strict_authoring_precedes_indirect_natural_paths_on_every_frontier() {
    let mut source = skip_inputs(&[], &[4, 2]);
    source
        .core
        .issues
        .retain(|issue| (2..=4).contains(&issue.id));
    source.core.threads.push(ReadingThread {
        id: 2,
        status: "active".into(),
        title: "Interleaved series".into(),
    });
    source.core.issues.push(ReadingIssue {
        id: 21,
        thread_id: 2,
        position: 1,
        status: "read".into(),
        issue_number: "1".into(),
        on_sale_date: None,
    });
    source.lists[0].entries.insert(
        1,
        ReadingEntry {
            issue_id: 21,
            gate: "none".into(),
            skipped: false,
        },
    );
    let next = |input: OptionInputs| {
        let validated = ValidatedReadingInputs::new(input, &BTreeMap::new()).unwrap();
        let roll = validated.frontier_blockers().unwrap();
        let projected = crate::reading_eligibility::evaluate(&validated).unwrap();
        assert_eq!(roll.len(), 1);
        assert_eq!(projected[&1].next_issue_id, Some(roll[0].issue_id));
        assert_eq!(
            projected[&1].eligible,
            roll[0].release_date.is_none() && roll[0].unsatisfied.is_empty(),
        );
        roll.into_iter().next().unwrap()
    };
    let first = next(source.clone());
    assert_eq!(first.issue_id, 4);
    assert!(first.unsatisfied.is_empty());

    let mut future = source.clone();
    future.as_of_date = chrono::NaiveDate::from_ymd_opt(2026, 12, 16);
    future
        .core
        .issues
        .iter_mut()
        .find(|issue| issue.id == 4)
        .unwrap()
        .on_sale_date = Some("2026-12-17".into());
    let frontier = next(future);
    assert_eq!(frontier.issue_id, 4);
    assert_eq!(frontier.release_date.as_deref(), Some("2026-12-17"));

    let mut cross_thread = source.clone();
    cross_thread
        .core
        .issues
        .iter_mut()
        .find(|issue| issue.id == 21)
        .unwrap()
        .status = "unread".into();
    // The already-read gap is deliberate in the baseline. Use an independent
    // explicit prerequisite here without contradicting the authored path.
    cross_thread.lists[0].entries.remove(1);
    cross_thread.prerequisites.push(OptionPrerequisite {
        prerequisite_id: 101,
        source_issue_id: 21,
        target_issue_id: 4,
        origin: "reader".into(),
        provenance: vec![],
    });
    let frontier = next(cross_thread);
    assert_eq!(frontier.issue_id, 4);
    assert!(frontier
        .unsatisfied
        .iter()
        .any(|edge| edge.source_issue_id == 21));

    let mut same_thread = source.clone();
    same_thread.prerequisites.push(OptionPrerequisite {
        prerequisite_id: 102,
        source_issue_id: 3,
        target_issue_id: 4,
        origin: "reader".into(),
        provenance: vec![],
    });
    assert_eq!(next(same_thread).issue_id, 3);

    let mut completed_first = source.clone();
    completed_first
        .core
        .issues
        .iter_mut()
        .find(|issue| issue.id == 4)
        .unwrap()
        .status = "read".into();
    assert_eq!(next(completed_first.clone()).issue_id, 2);
    completed_first
        .core
        .issues
        .iter_mut()
        .find(|issue| issue.id == 2)
        .unwrap()
        .status = "read".into();
    assert_eq!(next(completed_first).issue_id, 3);
    let mut skipped = source.clone();
    skipped.lists[0].entries[0].skipped = true;
    assert_eq!(next(skipped).issue_id, 2);
    let mut excluded = source.clone();
    excluded.excluded_issue_ids.insert(4);
    assert_eq!(next(excluded).issue_id, 2);

    source.prerequisites.push(OptionPrerequisite {
        prerequisite_id: 103,
        source_issue_id: 2,
        target_issue_id: 4,
        origin: "reader".into(),
        provenance: vec![],
    });
    assert!(matches!(
        ValidatedReadingInputs::new(source, &BTreeMap::new()),
        Err(ValidationError::Cycle { .. })
    ));
}

#[test]
fn hickman_frontier_survives_overlapping_lists_read_gaps_and_a_real_prerequisite() {
    // Representative historical FF sequence, not the corrected production order.
    // Known IDs anchor the inversion; other rows are synthetic.
    let labels = [
        (11, 101717),
        (18, 101724),
        (21, 101727),
        (600, 101730),
        (12, 101718),
        (601, 101731),
        (13, 101719),
        (14, 101720),
        (15, 101721),
        (16, 101722),
        (17, 101723),
        (19, 101725),
        (22, 101728),
        (23, 101729),
        (602, 101732),
        (603, 101733),
        (604, 101734),
        (605, 101735),
        (606, 101736),
        (607, 101738),
        (608, 101739),
        (609, 101740),
        (610, 101741),
        (611, 101742),
    ];
    let ids: Vec<i32> = labels.iter().map(|&(_, id)| id).collect();
    let mut source = skip_inputs(&[], &ids);
    source.core.threads[0].title = "FF".into();
    source.core.threads.push(ReadingThread {
        id: 2,
        status: "active".into(),
        title: "Fantastic Four".into(),
    });
    source
        .core
        .stored
        .push(crate::reading_inputs::StoredThreadEligibility {
            thread_id: 2,
            next_issue_id: None,
            is_blocked: false,
            queue_position: 2,
        });
    source.core.issues = labels
        .iter()
        .map(|&(n, id)| ReadingIssue {
            id,
            thread_id: if n < 600 { 1 } else { 2 },
            position: n,
            issue_number: n.to_string(),
            status: if matches!(n, 11 | 600) {
                "read"
            } else {
                "unread"
            }
            .into(),
            on_sale_date: None,
        })
        .collect();
    let mut overlap = source.lists[0].clone();
    overlap.list_id = 10;
    overlap
        .entries
        .retain(|entry| matches!(entry.issue_id, 101724 | 101718 | 101738));
    source.lists.push(overlap);
    source.prerequisites.push(OptionPrerequisite {
        prerequisite_id: 1725474,
        source_issue_id: 101724,
        target_issue_id: 101738,
        origin: "reader".into(),
        provenance: vec![],
    });
    for &(_, expected) in &labels {
        if matches!(expected, 101717 | 101730) {
            continue;
        }
        let validated = ValidatedReadingInputs::new(source.clone(), &BTreeMap::new()).unwrap();
        let roll = validated.eligible_frontiers().unwrap();
        assert_eq!(
            roll.iter().map(|entry| entry.issue_id).collect::<Vec<_>>(),
            vec![expected]
        );
        let matching = crate::reading_eligibility::evaluate(&validated).unwrap();
        assert_eq!(matching[&roll[0].thread_id].next_issue_id, Some(expected));
        source
            .core
            .issues
            .iter_mut()
            .find(|issue| issue.id == expected)
            .unwrap()
            .status = "read".into();
    }
}

#[test]
fn large_alternating_series_cannot_exhaust_the_edge_budget_by_searching_suffixes() {
    // Every same-thread neighbour is separated by an authored entry in
    // another series. A reverse traversal per neighbour is quadratic here.
    let ids: Vec<i32> = (1..=4096).collect();
    let mut source = skip_inputs(&[], &ids);
    source.core.threads.push(ReadingThread {
        id: 2,
        status: "active".into(),
        title: "Alternating series".into(),
    });
    source.core.issues = ids
        .into_iter()
        .map(|id| ReadingIssue {
            id,
            thread_id: if id % 2 == 1 { 1 } else { 2 },
            position: id,
            issue_number: id.to_string(),
            status: "unread".into(),
            on_sale_date: None,
        })
        .collect();
    let snapshot = Snapshot::from_inputs(&source, &BTreeMap::new());
    let mut budget = recovery_bounds::GraphMaterializationBudget::default();
    let edges = constraint_edges_bounded(&snapshot, None, &mut budget).unwrap();
    assert!(budget.edges_examined < 5 * snapshot.issues.len());
    assert_eq!(edges.len(), 4095 + 4094);
    assert_eq!(validate_with_edges(&snapshot, &edges).unwrap().len(), 4096);
}

#[test]
fn ordinary_gaps_stay_natural_and_explicit_reorder_preflight_remains_strict() {
    let mut source = skip_inputs(&[], &[2, 4]);
    for expected in 1..=5 {
        let validated = ValidatedReadingInputs::new(source.clone(), &BTreeMap::new()).unwrap();
        assert_eq!(validated.next_unread_by_thread()[&1], expected);
        source
            .core
            .issues
            .iter_mut()
            .find(|issue| issue.id == expected)
            .unwrap()
            .status = "read".into();
    }
    let reverse = skip_inputs(&[], &[4, 2]);
    assert!(ValidatedReadingInputs::new(reverse.clone(), &BTreeMap::new()).is_ok());
    assert!(matches!(
        ValidatedReadingInputs::new_for_order(reverse, &BTreeMap::new(), Some(1)),
        Err(ValidationError::Cycle { .. })
    ));
}

#[test]
fn completed_strict_order_keeps_unlisted_explicit_prerequisite_actionable() {
    let mut source = skip_inputs(&[3, 4, 5], &[3]);
    source.prerequisites.push(OptionPrerequisite {
        prerequisite_id: 104,
        source_issue_id: 2,
        target_issue_id: 1,
        origin: "reader".into(),
        provenance: vec![],
    });
    for expected in [2, 1] {
        let validated = ValidatedReadingInputs::new(source.clone(), &BTreeMap::new()).unwrap();
        let state = crate::reading_eligibility::evaluate(&validated).unwrap();
        assert_eq!(state[&1].next_issue_id, Some(expected));
        assert!(state[&1].eligible);
        source
            .core
            .issues
            .iter_mut()
            .find(|issue| issue.id == expected)
            .unwrap()
            .status = "read".into();
    }
}
