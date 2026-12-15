//! Deterministic Deep Cut rank fixtures (#6790).

use super::*;
use crate::roll_faces::plan::{describe, plan_pool, RollFaceKind};

const DAY_US: i64 = 86_400_000_000;

fn frontier(thread_id: i32) -> EligibleFrontier {
    EligibleFrontier {
        thread_id,
        issue_id: thread_id * 100,
        queue_position: thread_id,
    }
}

fn pool(count: i32) -> Vec<EligibleFrontier> {
    (1..=count).map(frontier).collect()
}

/// A started thread whose newest dated read was `day` days after the epoch.
fn started(thread_id: i32, day: i64) -> ThreadHistory {
    ThreadHistory {
        thread_id,
        queued_at_us: 0,
        read_issues: 3,
        undated_reads: 0,
        last_read_us: Some(day * DAY_US),
    }
}

/// A never-started thread queued `day` days after the epoch.
fn unstarted(thread_id: i32, day: i64) -> ThreadHistory {
    ThreadHistory {
        thread_id,
        queued_at_us: day * DAY_US,
        read_issues: 0,
        undated_reads: 0,
        last_read_us: None,
    }
}

fn target_thread(target: &Option<ActionTarget>) -> Option<i32> {
    target.as_ref().map(|target| target.comic.thread_id)
}

#[test]
fn old_started_beats_new_unstarted() {
    let target = rank(&pool(2), &[started(1, 10), unstarted(2, 40)]);
    assert_eq!(target_thread(&target), Some(1));
    let target = target.expect("target");
    assert_eq!(target.comic.issue_id, 100, "the exact pair on the die");
    assert_eq!(target.reason.as_deref(), Some(REASON_OLDEST_LAST_READ));
}

#[test]
fn old_unstarted_beats_newer_read() {
    let target = rank(&pool(2), &[started(1, 40), unstarted(2, 10)]);
    assert_eq!(target_thread(&target), Some(2));
    assert_eq!(
        target.expect("target").reason.as_deref(),
        Some(REASON_LONGEST_UNSTARTED)
    );
}

#[test]
fn queue_entry_does_not_rank_a_started_thread() {
    // Thread 1 entered the queue long ago but was read recently; only its
    // last read counts once it has started.
    let mut recent = started(1, 50);
    recent.queued_at_us = 0;
    let target = rank(&pool(2), &[recent, unstarted(2, 30)]);
    assert_eq!(target_thread(&target), Some(2));
}

#[test]
fn ties_keep_canonical_face_order() {
    let target = rank(&pool(3), &[started(3, 7), started(2, 7), unstarted(1, 9)]);
    assert_eq!(target_thread(&target), Some(2), "face 2 precedes face 3");
    let target = rank(&pool(2), &[unstarted(2, 5), started(1, 5)]);
    assert_eq!(target_thread(&target), Some(1));
}

#[test]
fn a_started_thread_with_any_undated_read_is_not_a_candidate() {
    let mut undated = started(1, 1);
    undated.undated_reads = 1;
    let target = rank(&pool(2), &[undated, started(2, 30)]);
    assert_eq!(target_thread(&target), Some(2));

    let mut all_undated = started(1, 1);
    all_undated.undated_reads = 3;
    all_undated.last_read_us = None;
    assert_eq!(rank(&pool(1), &[all_undated]), None);
}

#[test]
fn no_trustworthy_candidate_falls_back_to_roll_again() {
    let mut undated = started(1, 1);
    undated.undated_reads = 2;
    let target = rank(&pool(2), &[undated]);
    assert_eq!(target, None, "thread 2 has no history row and cannot win");
    let plan = describe(&plan_pool(&pool(2), 4, target, None), 4);
    assert!(plan.faces[2..]
        .iter()
        .all(|face| face.kind == RollFaceKind::RollAgain));
}

#[test]
fn excluded_or_off_die_threads_cannot_win() {
    // Thread 9 has the oldest history but is not on the bounded die (snoozed,
    // excluded, held, tag-filtered or past the die bound upstream).
    let target = rank(&pool(2), &[unstarted(9, 0), started(1, 20), started(2, 10)]);
    assert_eq!(target_thread(&target), Some(2));
}

#[test]
fn ranking_is_skipped_without_a_vacancy_or_a_roll() {
    assert!(!needs_ranking(&pool(20), 20), "full die");
    assert!(!needs_ranking(&pool(1), 20), "Read Now");
    assert!(!needs_ranking(&[], 20), "empty recovery");
    assert!(needs_ranking(&pool(16), 20));
    assert!(needs_ranking(&pool(19), 20));
}

#[test]
fn full_die_has_no_action_even_with_a_target() {
    let die = pool(20);
    let target = rank(&die, &[started(5, 1)]);
    assert!(target.is_some());
    let plan = describe(&plan_pool(&die, 20, target, None), 20);
    assert!(plan
        .faces
        .iter()
        .all(|face| face.kind == RollFaceKind::Comic));
}

#[test]
fn d20_with_sixteen_comics_has_one_deep_cut_and_three_roll_again() {
    let die = pool(16);
    let history: Vec<_> = (1..=16).map(|id| started(id, 100 - id as i64)).collect();
    let target = rank(&die, &history);
    assert_eq!(target_thread(&target), Some(16), "oldest last read");
    let plan = describe(&plan_pool(&die, 20, target, None), 20);
    assert_eq!(plan.faces.len(), 20);
    assert_eq!(plan.faces[16].kind, RollFaceKind::DeepCut);
    assert_eq!(plan.faces[16].thread_id, Some(16));
    assert_eq!(plan.faces[16].issue_id, Some(1600));
    assert_eq!(
        plan.faces[16].reason.as_deref(),
        Some(REASON_OLDEST_LAST_READ)
    );
    assert!(plan.faces[17..]
        .iter()
        .all(|face| face.kind == RollFaceKind::RollAgain));
    assert_eq!(plan.resolving_faces.len(), 17);
}

#[test]
fn d20_with_nineteen_comics_uses_its_one_vacancy_for_deep_cut() {
    let die = pool(19);
    let target = rank(&die, &[unstarted(4, 2)]);
    let plan = describe(&plan_pool(&die, 20, target, None), 20);
    assert_eq!(plan.faces.len(), 20);
    assert_eq!(plan.faces[19].kind, RollFaceKind::DeepCut);
    assert_eq!(plan.faces[19].thread_id, Some(4));
}
