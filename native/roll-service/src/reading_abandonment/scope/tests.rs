use super::*;

fn issue(id: i32, thread: i32, status: &str) -> ScopeIssue {
    ScopeIssue {
        issue_id: id,
        thread_id: thread,
        status: status.to_string(),
    }
}

fn entry(id: i32, issue: i32, thread: i32, position: i32, gate: &str) -> ScopeEntry {
    ScopeEntry {
        entry_id: id,
        issue_id: issue,
        thread_id: thread,
        position,
        skipped: false,
        gate: gate.to_string(),
    }
}

fn input() -> ScopeInput {
    ScopeInput {
        list_id: 1,
        list_name: "Authority".into(),
        list_mode: "strict".into(),
        entries: vec![
            entry(10, 100, 7, 1, "none"),
            entry(11, 101, 7, 2, "none"),
            entry(12, 200, 8, 3, "none"),
        ],
        issues: vec![
            issue(100, 7, "unread"),
            issue(101, 7, "unread"),
            issue(102, 7, "read"),
            issue(103, 7, "unread"),
            issue(200, 8, "unread"),
        ],
        threads: BTreeMap::from([
            (7, "The Authority".to_string()),
            (8, "Planetary".to_string()),
        ]),
        commitments: vec![],
        prerequisites: vec![],
        excluded_issue_ids: BTreeSet::new(),
        discard_generation: None,
    }
}

#[test]
fn whole_list_abandons_the_series_and_includes_off_list_unread() {
    let scope = compute(&input(), "whole_list", None).unwrap();
    assert_eq!(scope.series.len(), 2);
    let authority = scope.series.iter().find(|s| s.thread_id == 7).unwrap();
    assert_eq!(authority.scope, "series");
    assert_eq!(authority.issue_ids, vec![100, 101, 103]);
    assert_eq!(authority.off_list_issue_count, 1);
    assert_eq!(authority.list_entry_ids, vec![10, 11]);
}

#[test]
fn another_active_list_protects_the_series_by_default() {
    let mut input = input();
    input.commitments.push(Commitment {
        kind: "reading_list".into(),
        id: 2,
        name: "Shared".into(),
        issue_id: 101,
        thread_id: 7,
    });
    let scope = compute(&input, "whole_list", None).unwrap();
    let authority = scope.series.iter().find(|s| s.thread_id == 7).unwrap();
    assert_eq!(authority.scope, "issue");
    assert!(authority.protected);
    assert_eq!(authority.issue_ids, vec![100, 101]);
    assert_eq!(authority.protected_issue_ids, vec![101]);
    assert_eq!(authority.excluded_issue_ids, vec![100]);
    assert_eq!(authority.shared_commitments[0].name, "Shared");
    assert!(scope
        .affected_lists
        .iter()
        .any(|l| l.id == 2 && !l.is_source));
}

#[test]
fn branch_anchor_is_inclusive_and_strict_order_selects_downstream() {
    let scope = compute(&input(), "branch", Some(101)).unwrap();
    assert_eq!(scope.anchor_issue_id, Some(101));
    let authority = scope.series.iter().find(|s| s.thread_id == 7).unwrap();
    assert_eq!(authority.issue_ids, vec![101]);
    let planetary = scope.series.iter().find(|s| s.thread_id == 8).unwrap();
    assert_eq!(planetary.issue_ids, vec![200]);
}

#[test]
fn loose_branch_does_not_treat_plain_adjacency_as_a_dependency() {
    let mut input = input();
    input.list_mode = "loose".into();
    let scope = compute(&input, "branch", Some(100)).unwrap();
    let authority = scope.series.iter().find(|s| s.thread_id == 7).unwrap();
    assert_eq!(authority.issue_ids, vec![100]);
    assert!(scope.series.iter().all(|s| s.thread_id != 8));
}

#[test]
fn a_crossing_prerequisite_protects_the_series() {
    let mut input = input();
    input.issues.push(issue(300, 9, "unread"));
    input.prerequisites.push((101, 300));
    let scope = compute(&input, "whole_list", None).unwrap();
    let authority = scope.series.iter().find(|s| s.thread_id == 7).unwrap();
    assert_eq!(authority.scope, "issue");
    assert_eq!(scope.reachable_issue_ids, vec![300]);
}

#[test]
fn completed_series_with_no_unread_issues_is_untouched() {
    let mut input = input();
    input.entries.push(entry(13, 201, 8, 4, "none"));
    input.issues.push(issue(201, 8, "read"));
    input.issues.retain(|issue| issue.issue_id != 200);
    let scope = compute(&input, "whole_list", None).unwrap();
    assert!(scope.series.iter().all(|s| s.thread_id != 8));
}

#[test]
fn rejected_modes_and_anchors_are_validation_errors() {
    assert!(matches!(
        compute(&input(), "sideways", None),
        Err(ApiError::BadRequest(_))
    ));
    assert!(matches!(
        compute(&input(), "branch", None),
        Err(ApiError::BadRequest(_))
    ));
    assert!(matches!(
        compute(&input(), "branch", Some(999)),
        Err(ApiError::BadRequest(_))
    ));
    // whole_list takes no anchor: supplying one is a validation error, not
    // a scope to normalize (the durable CHECK requires anchor NULL).
    assert!(matches!(
        compute(&input(), "whole_list", Some(100)),
        Err(ApiError::BadRequest(_))
    ));
}

#[test]
fn whole_list_discard_generation_changes_hash_and_action() {
    let mut discard = input();
    discard.discard_generation = Some(super::DiscardGeneration {
        source_list_id: 55,
        list_id: 1,
        adoption_id: 77,
    });
    let scope = compute(&discard, "whole_list", None).unwrap();
    assert!(scope.discards_unstarted_adoption);
    assert_eq!(scope.discard_generation.as_ref().unwrap().adoption_id, 77);

    let mut other_generation = discard.clone();
    other_generation.discard_generation = Some(super::DiscardGeneration {
        source_list_id: 55,
        list_id: 1,
        adoption_id: 78,
    });
    let other = compute(&other_generation, "whole_list", None).unwrap();
    assert_ne!(scope.scope_hash, other.scope_hash);

    let reversible = compute(&input(), "whole_list", None).unwrap();
    assert!(!reversible.discards_unstarted_adoption);
    assert_ne!(scope.scope_hash, reversible.scope_hash);
}

#[test]
fn branch_end_never_discards_unstarted_adoption() {
    let mut discard = input();
    discard.discard_generation = Some(super::DiscardGeneration {
        source_list_id: 55,
        list_id: 1,
        adoption_id: 77,
    });
    let scope = compute(&discard, "branch", Some(101)).unwrap();
    assert!(!scope.discards_unstarted_adoption);
    assert!(scope.discard_generation.is_none());
}
