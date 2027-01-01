use super::*;
use crate::{
    option_inputs::{OptionInputs, Prerequisite, ReadingEntry, ReadingList},
    reading_inputs::{CoreReadingInputs, ReadingIssue, ReadingThread, StoredThreadEligibility},
};
use std::collections::{BTreeMap, BTreeSet};

/// (id, title, status, queue position)
type ThreadSeed = (i32, &'static str, &'static str, i32);
/// (id, thread id, position, status, issue number)
type IssueSeed = (i32, i32, i32, &'static str, &'static str);

fn inputs(threads: &[ThreadSeed], issues: &[IssueSeed]) -> OptionInputs {
    OptionInputs {
        core: CoreReadingInputs {
            threads: threads
                .iter()
                .map(|&(id, title, status, _)| ReadingThread {
                    id,
                    status: status.into(),
                    title: title.into(),
                })
                .collect(),
            issues: issues
                .iter()
                .map(|&(id, thread_id, position, status, issue_number)| ReadingIssue {
                    id,
                    thread_id,
                    position,
                    status: status.into(),
                    issue_number: issue_number.into(),
                    on_sale_date: None,
                })
                .collect(),
            stored: threads
                .iter()
                .map(|&(id, _, _, queue_position)| StoredThreadEligibility {
                    thread_id: id,
                    next_issue_id: None,
                    is_blocked: false,
                    queue_position,
                })
                .collect(),
        },
        ..Default::default()
    }
}

fn list(list_id: i32, mode: &str, entries: &[(i32, &str)]) -> ReadingList {
    ReadingList {
        list_id,
        mode: mode.into(),
        name: format!("List {list_id}"),
        entries: entries
            .iter()
            .map(|&(issue_id, gate)| ReadingEntry {
                issue_id,
                gate: gate.into(),
                skipped: false,
            })
            .collect(),
        overlap_decisions: vec![],
    }
}

fn prerequisite(id: i32, source_issue_id: i32, target_issue_id: i32) -> Prerequisite {
    Prerequisite {
        prerequisite_id: id,
        source_issue_id,
        target_issue_id,
        origin: "reader".into(),
        provenance: vec![],
    }
}

fn resolve(inputs: OptionInputs, rated_issue_id: i32) -> Option<RollReadNextDestination> {
    let validated = ValidatedReadingInputs::contained(inputs, &BTreeMap::new()).unwrap();
    resolve_read_next(&validated, rated_issue_id).unwrap()
}

/// Supergirl #7 rated, #8 unread; one other series in play.
fn supergirl() -> OptionInputs {
    inputs(
        &[
            (1, "Supergirl: Woman of Tomorrow", "active", 1),
            (2, "Other Series", "active", 2),
            (3, "Third Series", "active", 3),
        ],
        &[
            (10, 1, 1, "read", "7"),
            (11, 1, 2, "unread", "8"),
            (20, 2, 1, "unread", "1"),
            (30, 3, 1, "unread", "1"),
        ],
    )
}

#[test]
fn ordinary_same_series_continuation_is_offered() {
    let destination = resolve(supergirl(), 10).expect("destination");
    assert_eq!(destination.issue_id, 11);
    assert_eq!(destination.thread_id, 1);
    assert_eq!(destination.thread_title, "Supergirl: Woman of Tomorrow");
    assert_eq!(destination.issue_number, "8");
    assert_eq!(destination.kind, RollReadNextKind::SameSeries);
}

#[test]
fn strict_cross_series_prerequisite_replaces_blocked_next_issue() {
    let mut inputs = supergirl();
    inputs
        .lists
        .push(list(9, "strict", &[(10, "none"), (20, "none"), (11, "none")]));
    let destination = resolve(inputs, 10).expect("destination");
    assert_eq!(destination.issue_id, 20);
    assert_eq!(destination.thread_title, "Other Series");
    assert_eq!(destination.kind, RollReadNextKind::Prerequisite);
}

#[test]
fn multiple_prerequisites_resolve_in_reading_list_order() {
    let mut inputs = supergirl();
    inputs.prerequisites = vec![prerequisite(1, 20, 11), prerequisite(2, 30, 11)];
    // Both prerequisites are eligible; the loose list orders Third first,
    // ahead of Other's earlier queue position.
    inputs
        .lists
        .push(list(9, "loose", &[(30, "none"), (20, "none"), (11, "none")]));
    let destination = resolve(inputs, 10).expect("destination");
    assert_eq!(destination.issue_id, 30);
    assert_eq!(destination.kind, RollReadNextKind::Prerequisite);
}

#[test]
fn transitive_prerequisite_chain_offers_the_eligible_leaf() {
    let mut inputs = inputs(
        &[
            (1, "Supergirl: Woman of Tomorrow", "active", 1),
            (2, "Other Series", "active", 2),
            (3, "Third Series", "active", 3),
        ],
        &[
            (10, 1, 1, "read", "7"),
            (11, 1, 2, "unread", "8"),
            (20, 2, 1, "unread", "1"),
            (21, 2, 2, "unread", "2"),
            (30, 3, 1, "unread", "1"),
        ],
    );
    // #8 waits on Other #2, whose series frontier Other #1 waits on Third.
    inputs.prerequisites = vec![prerequisite(1, 21, 11), prerequisite(2, 30, 20)];
    let destination = resolve(inputs, 10).expect("destination");
    assert_eq!(destination.issue_id, 30);
    assert_eq!(destination.kind, RollReadNextKind::Prerequisite);
}

#[test]
fn loose_list_does_not_block_same_series_continuation() {
    let mut inputs = supergirl();
    inputs
        .lists
        .push(list(9, "loose", &[(20, "none"), (11, "none")]));
    let destination = resolve(inputs, 10).expect("destination");
    assert_eq!(destination.issue_id, 11);
    assert_eq!(destination.kind, RollReadNextKind::SameSeries);
}

#[test]
fn hold_gate_offers_the_eligible_issue_before_the_hold() {
    let mut inputs = supergirl();
    inputs
        .lists
        .push(list(9, "loose", &[(20, "none"), (11, "hold")]));
    let destination = resolve(inputs, 10).expect("destination");
    assert_eq!(destination.issue_id, 20);
    assert_eq!(destination.kind, RollReadNextKind::Prerequisite);
}

#[test]
fn durable_exclusion_is_never_offered_and_does_not_strand_the_series() {
    let mut inputs = inputs(
        &[(1, "Supergirl: Woman of Tomorrow", "active", 1)],
        &[
            (10, 1, 1, "read", "7"),
            (11, 1, 2, "unread", "8"),
            (12, 1, 3, "unread", "9"),
        ],
    );
    inputs.excluded_issue_ids = BTreeSet::from([11]);
    let destination = resolve(inputs, 10).expect("destination");
    assert_eq!(destination.issue_id, 12);
    assert_eq!(destination.issue_number, "9");
}

#[test]
fn excluded_prerequisite_does_not_block_the_next_issue() {
    let mut inputs = supergirl();
    inputs.prerequisites = vec![prerequisite(1, 20, 11)];
    inputs.excluded_issue_ids = BTreeSet::from([20]);
    let destination = resolve(inputs, 10).expect("destination");
    assert_eq!(destination.issue_id, 11);
    assert_eq!(destination.kind, RollReadNextKind::SameSeries);
}

#[test]
fn completed_series_without_continuation_omits_the_action() {
    // Other Series is eligible but unrelated: never offer it as a random
    // continuation of a finished series.
    let inputs = inputs(
        &[
            (1, "Supergirl: Woman of Tomorrow", "completed", 1),
            (2, "Other Series", "active", 2),
        ],
        &[(10, 1, 1, "read", "8"), (20, 2, 1, "unread", "1")],
    );
    assert_eq!(resolve(inputs, 10), None);
}

#[test]
fn completed_series_continues_through_its_reading_list() {
    for mode in ["strict", "loose"] {
        let mut inputs = inputs(
            &[
                (1, "Supergirl: Woman of Tomorrow", "completed", 1),
                (2, "Other Series", "active", 2),
            ],
            &[(10, 1, 1, "read", "8"), (20, 2, 1, "unread", "1")],
        );
        inputs
            .lists
            .push(list(9, mode, &[(10, "none"), (20, "none")]));
        let destination = resolve(inputs, 10).expect("destination");
        assert_eq!(destination.issue_id, 20, "{mode}");
        assert_eq!(destination.kind, RollReadNextKind::ReadingList, "{mode}");
    }
}

#[test]
fn completed_series_continues_to_its_prerequisite_target() {
    let mut inputs = inputs(
        &[
            (1, "Supergirl: Woman of Tomorrow", "completed", 1),
            (2, "Other Series", "active", 2),
        ],
        &[(10, 1, 1, "read", "8"), (20, 2, 1, "unread", "1")],
    );
    inputs.prerequisites = vec![prerequisite(1, 10, 20)];
    let destination = resolve(inputs, 10).expect("destination");
    assert_eq!(destination.issue_id, 20);
    assert_eq!(destination.kind, RollReadNextKind::ReadingList);
}

#[test]
fn no_eligible_destination_when_the_only_prerequisite_is_unreleased() {
    let mut inputs = supergirl();
    inputs.prerequisites = vec![prerequisite(1, 20, 11)];
    inputs.as_of_date = Some(chrono::NaiveDate::from_ymd_opt(2026, 12, 31).unwrap());
    for issue in &mut inputs.core.issues {
        if issue.id == 20 {
            issue.on_sale_date = Some("2027-01-15".into());
        }
    }
    assert_eq!(resolve(inputs, 10), None);
}

#[test]
fn unread_rated_issue_is_stale_and_offers_nothing() {
    // Undo restored the rated issue to unread; a popup that somehow
    // re-asks must not keep a stale continuation.
    let mut inputs = supergirl();
    inputs.core.issues[0].status = "unread".into();
    assert_eq!(resolve(inputs, 10), None);
}

#[test]
fn foreign_or_missing_rated_issue_is_not_found() {
    let validated = ValidatedReadingInputs::contained(supergirl(), &BTreeMap::new()).unwrap();
    let error = resolve_read_next(&validated, 999).unwrap_err();
    assert!(matches!(error, ApiError::NotFound(_)), "{error:?}");
}
