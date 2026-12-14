//! Deterministic Finish Him! rank and plan fixtures (#6795).

use super::*;
use crate::roll_faces::plan::{describe, plan_pool, RollFaceKind};
use crate::roll_faces::{draw, plan_faces, FaceKind, FacePlanInput, FaceRng};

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

/// A marked run with consistent coverage: `read` of `total` issues read.
fn run(thread_id: i32, read: i64, total: i32) -> ThreadRun {
    ThreadRun {
        thread_id,
        total_issues: Some(total),
        tracked_issues: i64::from(total),
        read_issues: read,
    }
}

fn target_thread(target: &Option<ActionTarget>) -> Option<i32> {
    target.as_ref().map(|target| target.comic.thread_id)
}

fn deep_cut_on(thread_id: i32) -> Option<ActionTarget> {
    Some(ActionTarget {
        comic: ComicPair {
            thread_id,
            issue_id: thread_id * 100,
        },
        reason: Some("oldest last read".to_string()),
    })
}

#[test]
fn one_remaining_beats_two_despite_a_lower_share() {
    // Thread 1: 1 of 3 left (67% read). Thread 2: 2 of 100 left (98% read).
    let target = rank(&pool(2), &[run(1, 2, 3), run(2, 98, 100)]);
    assert_eq!(target_thread(&target), Some(1));
    let target = target.expect("target");
    assert_eq!(target.comic.issue_id, 100, "the exact pair on the die");
    assert_eq!(target.reason.as_deref(), Some("1 issue left"));
}

#[test]
fn higher_read_share_breaks_a_remaining_tie() {
    // Both have 2 left; 48/50 beats 4/6.
    let target = rank(&pool(2), &[run(1, 4, 6), run(2, 48, 50)]);
    assert_eq!(target_thread(&target), Some(2));
    assert_eq!(
        target.expect("target").reason.as_deref(),
        Some("2 issues left")
    );
}

#[test]
fn equal_progress_keeps_canonical_face_order() {
    let target = rank(&pool(3), &[run(3, 4, 6), run(2, 4, 6)]);
    assert_eq!(target_thread(&target), Some(2));
}

#[test]
fn there_is_no_remaining_threshold() {
    let target = rank(&pool(2), &[run(1, 1, 40), run(2, 3, 40)]);
    assert_eq!(target_thread(&target), Some(2));
    assert_eq!(
        target.expect("target").reason.as_deref(),
        Some("37 issues left")
    );
}

#[test]
fn unmarked_threads_have_no_row_and_never_qualify() {
    // RUN_SQL only returns marked threads; an absent row is unknown.
    assert_eq!(rank(&pool(3), &[]), None);
    assert_eq!(target_thread(&rank(&pool(3), &[run(3, 1, 2)])), Some(3));
}

#[test]
fn unstarted_runs_do_not_qualify() {
    assert_eq!(rank(&pool(2), &[run(1, 0, 6)]), None);
}

#[test]
fn fully_read_runs_have_nothing_remaining() {
    assert_eq!(rank(&pool(2), &[run(1, 6, 6)]), None);
}

#[test]
fn unknown_or_invalid_totals_do_not_qualify() {
    let manual = ThreadRun {
        thread_id: 1,
        total_issues: None,
        tracked_issues: 0,
        read_issues: 0,
    };
    let zero = ThreadRun {
        thread_id: 2,
        total_issues: Some(0),
        tracked_issues: 0,
        read_issues: 0,
    };
    let negative = ThreadRun {
        thread_id: 3,
        total_issues: Some(-4),
        tracked_issues: 0,
        read_issues: 0,
    };
    assert_eq!(rank(&pool(3), &[manual, zero, negative]), None);
}

#[test]
fn partial_or_inconsistent_coverage_does_not_qualify() {
    // Total claims 10 but only 8 issues are tracked, and the reverse.
    let partial = ThreadRun {
        thread_id: 1,
        total_issues: Some(10),
        tracked_issues: 8,
        read_issues: 7,
    };
    let over = ThreadRun {
        thread_id: 2,
        total_issues: Some(5),
        tracked_issues: 6,
        read_issues: 4,
    };
    assert_eq!(rank(&pool(2), &[partial, over]), None);
}

#[test]
fn only_targets_already_on_the_die_qualify() {
    // Thread 9 is marked and nearly done but is not one of the die's pairs.
    let target = rank(&pool(2), &[run(9, 9, 10), run(2, 1, 10)]);
    assert_eq!(target_thread(&target), Some(2));
}

#[test]
fn ranking_is_skipped_when_no_face_could_use_it() {
    assert!(!needs_ranking(&pool(1), 20, false), "Read Now");
    assert!(!needs_ranking(&pool(20), 20, false), "full die");
    assert!(
        !needs_ranking(&pool(19), 20, true),
        "one vacancy taken by Deep Cut"
    );
    assert!(
        needs_ranking(&pool(19), 20, false),
        "one vacancy, no Deep Cut"
    );
    assert!(needs_ranking(&pool(16), 20, true), "two or more vacancies");
}

#[test]
fn d20_with_sixteen_comics_and_both_actions_is_16_1_1_2() {
    let plan = describe(
        &plan_pool(
            &pool(16),
            20,
            deep_cut_on(3),
            rank(&pool(16), &[run(5, 9, 10)]),
        ),
        20,
    );
    let kinds: Vec<_> = plan.faces.iter().map(|face| face.kind).collect();
    assert_eq!(kinds.len(), 20);
    assert!(kinds[..16].iter().all(|kind| *kind == RollFaceKind::Comic));
    assert_eq!(kinds[16], RollFaceKind::DeepCut);
    assert_eq!(kinds[17], RollFaceKind::FinishHim);
    assert_eq!(
        &kinds[18..],
        &[RollFaceKind::RollAgain, RollFaceKind::RollAgain]
    );
    let finish = &plan.faces[17];
    assert_eq!(finish.thread_id, Some(5));
    assert_eq!(finish.issue_id, Some(500));
    assert_eq!(finish.reason.as_deref(), Some("1 issue left"));
}

#[test]
fn d20_with_ten_comics_and_both_actions_is_10_1_1_8() {
    let plan = describe(
        &plan_pool(
            &pool(10),
            20,
            deep_cut_on(1),
            rank(&pool(10), &[run(2, 3, 4)]),
        ),
        20,
    );
    let count = |kind| plan.faces.iter().filter(|face| face.kind == kind).count();
    assert_eq!(count(RollFaceKind::Comic), 10);
    assert_eq!(count(RollFaceKind::DeepCut), 1);
    assert_eq!(count(RollFaceKind::FinishHim), 1);
    assert_eq!(count(RollFaceKind::RollAgain), 8);
}

#[test]
fn finish_him_takes_one_vacancy_when_deep_cut_is_unavailable() {
    let finish = rank(&pool(19), &[run(4, 2, 3)]);
    let plan = describe(&plan_pool(&pool(19), 20, None, finish.clone()), 20);
    assert_eq!(plan.faces[19].kind, RollFaceKind::FinishHim);

    // With Deep Cut available, the single vacancy is Deep Cut's.
    let plan = describe(&plan_pool(&pool(19), 20, deep_cut_on(1), finish), 20);
    assert_eq!(plan.faces[19].kind, RollFaceKind::DeepCut);
    assert!(plan
        .faces
        .iter()
        .all(|face| face.kind != RollFaceKind::FinishHim));
}

#[test]
fn unavailable_finish_him_falls_back_to_roll_again() {
    let plan = describe(
        &plan_pool(&pool(16), 20, deep_cut_on(1), rank(&pool(16), &[])),
        20,
    );
    let again = plan
        .faces
        .iter()
        .filter(|face| face.kind == RollFaceKind::RollAgain)
        .count();
    assert_eq!(again, 3);
}

#[test]
fn a_full_die_gets_no_actions() {
    let plan = describe(
        &plan_pool(
            &pool(20),
            20,
            deep_cut_on(1),
            rank(&pool(20), &[run(2, 1, 2)]),
        ),
        20,
    );
    assert!(plan
        .faces
        .iter()
        .all(|face| face.kind == RollFaceKind::Comic));
}

#[test]
fn finish_him_may_share_deep_cuts_target() {
    let plan = describe(
        &plan_pool(
            &pool(16),
            20,
            deep_cut_on(5),
            rank(&pool(16), &[run(5, 9, 10)]),
        ),
        20,
    );
    assert_eq!(plan.faces[16].thread_id, Some(5));
    assert_eq!(plan.faces[17].thread_id, Some(5));
}

/// Exact final odds by enumerating every scripted landing sequence.
struct Scripted(Vec<usize>);

impl FaceRng for Scripted {
    fn pick(&mut self, upper: usize) -> usize {
        let value = self.0.remove(0);
        assert!(value < upper);
        value
    }
}

/// Probability, as a fraction of `denominator`, that `thread_id` resolves.
fn odds(input: FacePlanInput, thread_id: i32) -> (u64, u64) {
    let plan = plan_faces(input);
    let faces = plan.faces.len();
    let resolving = plan.resolving_faces().len();
    // Up to three landings, then a uniform tail among resolving faces.
    let mut hits: u64 = 0;
    let denominator = (faces as u64).pow(3) * resolving as u64;
    for a in 0..faces {
        for b in 0..faces {
            for c in 0..faces {
                for tail in 0..resolving {
                    let mut rng = Scripted(vec![a, b, c, tail]);
                    let outcome = draw(&plan, &mut rng).expect("draws");
                    if outcome.comic.thread_id == thread_id {
                        hits += 1;
                    }
                }
            }
        }
    }
    (hits, denominator)
}

fn pairs(count: i32) -> Vec<ComicPair> {
    (1..=count)
        .map(|thread_id| ComicPair {
            thread_id,
            issue_id: thread_id * 100,
        })
        .collect()
}

fn target(thread_id: i32) -> Option<ActionTarget> {
    Some(ActionTarget {
        comic: ComicPair {
            thread_id,
            issue_id: thread_id * 100,
        },
        reason: None,
    })
}

#[test]
fn d20_sixteen_odds_are_direct_distinct_and_shared() {
    let input = |deep_cut: i32, finish_him: i32| FacePlanInput {
        pool: pairs(16),
        die: 20,
        deep_cut: target(deep_cut),
        finish_him: target(finish_him),
    };
    let check = |(hits, denominator): (u64, u64), expected: (u64, u64)| {
        assert_eq!(hits * expected.1, expected.0 * denominator);
    };
    // 18 resolving faces: 16 comics, Deep Cut and Finish Him!.
    check(odds(input(1, 2), 7), (1, 18)); // direct only
    check(odds(input(1, 2), 2), (2, 18)); // distinct Finish Him! target
    check(odds(input(3, 3), 3), (3, 18)); // shared target
}

#[test]
fn the_face_kind_carries_the_exact_target() {
    let plan = plan_faces(FacePlanInput {
        pool: pairs(4),
        die: 6,
        deep_cut: None,
        finish_him: target(2),
    });
    assert_eq!(
        plan.faces[4].kind,
        FaceKind::FinishHim(target(2).expect("target"))
    );
    assert_eq!(plan.faces[5].kind, FaceKind::RollAgain);
}
