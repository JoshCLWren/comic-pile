//! Deterministic face/draw coverage for the Roll offer (#6791, part of #4405).

use super::*;
use crate::roll_faces::{FaceRng, MAX_VISIBLE_LANDINGS};

fn frontier(thread_id: i32) -> crate::reading_constraints::EligibleFrontier {
    crate::reading_constraints::EligibleFrontier {
        thread_id,
        issue_id: thread_id * 100,
        queue_position: thread_id,
    }
}

fn pool(count: i32) -> Vec<crate::reading_constraints::EligibleFrontier> {
    (1..=count).map(frontier).collect()
}

/// Scripted index source, mirroring the pure draw tests.
struct ScriptRng {
    script: Vec<usize>,
    uppers: Vec<usize>,
}

impl ScriptRng {
    fn new(script: &[usize]) -> Self {
        Self {
            script: script.to_vec(),
            uppers: Vec::new(),
        }
    }
}

impl FaceRng for ScriptRng {
    fn pick(&mut self, upper: usize) -> usize {
        let value = self.script.get(self.uppers.len()).copied().unwrap_or(0);
        assert!(value < upper, "scripted {value} outside 0..{upper}");
        self.uppers.push(upper);
        value
    }
}

#[test]
fn roll_again_lands_on_the_frozen_plan_without_leaving_the_draw() {
    let faces = pool(2);
    // d4 with two comics: faces 1-2 comics, 3-4 Roll Again.
    // Land on face 3 (index 2), then face 1 (index 0).
    let mut rng = ScriptRng::new(&[2, 0]);
    let (selected, sequence) = draw_offer(&faces, 4, &mut rng).expect("draws");
    assert_eq!(selected.thread_id, 1);
    assert_eq!(sequence.landings, vec![3, 1]);
    assert_eq!(sequence.resolving_face, 1);
    assert_eq!(sequence.direct_face, 1);
    assert_eq!(rng.uppers, vec![4, 4], "both landings use the same die");
}

#[test]
fn bounded_tail_resolves_uniformly_after_three_roll_again_landings() {
    let faces = pool(2);
    let mut rng = ScriptRng::new(&[3, 2, 3, 0]);
    let (selected, sequence) = draw_offer(&faces, 4, &mut rng).expect("draws");
    assert_eq!(sequence.landings.len(), MAX_VISIBLE_LANDINGS);
    assert_eq!(sequence.landings, vec![4, 3, 4]);
    assert_eq!(sequence.resolving_face, 1);
    assert_eq!(sequence.direct_face, 1);
    assert_eq!(selected.thread_id, 1);
    assert_eq!(
        rng.uppers,
        vec![4, 4, 4, 2],
        "the unbiased tail picks among the two resolving faces"
    );
}

#[test]
fn d20_with_sixteen_comics_resolves_to_the_exact_landed_comic() {
    let faces = pool(16);
    // d20 with 16 comics: faces 17-20 are Roll Again. Land on face 19
    // (index 18), then on face 6 (index 5).
    let mut rng = ScriptRng::new(&[18, 5]);
    let (selected, sequence) = draw_offer(&faces, 20, &mut rng).expect("draws");
    assert_eq!(selected.thread_id, 6);
    assert_eq!(selected.issue_id, 600);
    assert_eq!(sequence.landings, vec![19, 6]);
    assert_eq!(sequence.resolving_face, 6);
    assert_eq!(sequence.direct_face, 6);
}

#[test]
fn full_die_and_single_comic_keep_existing_shapes() {
    let full = pool(20);
    let mut rng = ScriptRng::new(&[0]);
    let (selected, sequence) = draw_offer(&full, 20, &mut rng).expect("draws");
    assert_eq!(selected.thread_id, 1);
    assert_eq!(sequence.landings, vec![1]);
    assert_eq!(sequence.resolving_face, 1);
    assert_eq!(sequence.direct_face, 1);

    let single = pool(1);
    let mut rng = ScriptRng::new(&[]);
    let (selected, sequence) = draw_offer(&single, 20, &mut rng).expect("read now");
    assert_eq!(selected.thread_id, 1);
    assert!(sequence.landings.is_empty());
    assert_eq!(sequence.resolving_face, 1);
    assert_eq!(sequence.direct_face, 1);
    assert!(rng.uppers.is_empty(), "one comic never rolls");

    assert!(draw_offer(&[], 20, &mut ScriptRng::new(&[])).is_none());
}

#[test]
fn every_draw_resolves_to_a_comic_on_the_planned_die() {
    for count in 2..=20 {
        let faces = pool(count);
        for _ in 0..20 {
            let (selected, sequence) =
                draw_offer(&faces, 20, &mut SystemFaceRng).expect("draws");
            assert!((1..=count).contains(&selected.thread_id));
            assert!(!sequence.landings.is_empty());
            assert!(sequence.landings.len() <= MAX_VISIBLE_LANDINGS);
            assert_eq!(selected.thread_id as usize, sequence.direct_face);
        }
    }
}
