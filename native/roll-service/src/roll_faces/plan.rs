//! Transport projection of the pure Roll face plan (#6791, part of #4405).
//!
//! [`crate::roll_faces`] owns composition and draw semantics. This module only
//! describes an already-composed plan for the v2 resources so the eligible read
//! and the offer expose the same ordered, typed faces without duplicating rules.

use crate::reading_constraints::EligibleFrontier;
use crate::roll_faces::{plan_faces, ActionTarget, ComicPair, FaceKind, FacePlan, FacePlanInput};
use serde::Serialize;

/// What one physical face does when the die lands on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum RollFaceKind {
    /// A direct comic face.
    Comic,
    /// Resolve to the Deep Cut target already on the die.
    DeepCut,
    /// Resolve to the Finish Him target already on the die.
    FinishHim,
    /// Draw again on the same frozen plan.
    RollAgain,
}

/// One physical face in the ordered plan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, utoipa::ToSchema)]
pub struct RollFace {
    /// One-based physical face number.
    pub number: usize,
    /// What landing on this face does.
    pub kind: RollFaceKind,
    /// Exact thread this face resolves to, when it resolves to a comic.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thread_id: Option<i32>,
    /// Exact issue this face resolves to, when it resolves to a comic.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub issue_id: Option<i32>,
    /// Reader-facing action reason, when this is a ranked action face.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// The ordered, typed faces of one logical die.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, utoipa::ToSchema)]
pub struct RollFacePlan {
    /// Logical die that bounded the comic faces.
    pub die: i32,
    /// Number of direct comic faces.
    pub comic_count: usize,
    /// Whether the die performs a physical roll at all (two or more comics).
    pub requires_roll: bool,
    /// One-based faces that resolve to a comic, in plan order.
    pub resolving_faces: Vec<usize>,
    /// Every physical face, in order.
    pub faces: Vec<RollFace>,
}

/// Compose the plan for an already-bounded, canonically ordered offer pool.
///
/// `deep_cut` and `finish_him` are the targets [`crate::roll_faces::deep_cut`]
/// (#6790) and [`crate::roll_faces::finish_him`] (#6795) ranked from the same
/// pool. Every other genuine vacancy is Roll Again.
pub fn plan_pool(
    pool: &[EligibleFrontier],
    die: i32,
    deep_cut: Option<ActionTarget>,
    finish_him: Option<ActionTarget>,
) -> FacePlan {
    // Production callers pass `roll_pool::offer_frontiers`, which takes at
    // most `die` candidates, so a transport plan never exceeds the die. The
    // pure domain plan still preserves an oversubscribed pool (#6789); this
    // transport entry point must not be handed one silently.
    debug_assert!(
        pool.len() <= die.max(0) as usize,
        "plan_pool requires the bounded offer pool"
    );
    plan_faces(FacePlanInput {
        pool: pool
            .iter()
            .map(|frontier| ComicPair {
                thread_id: frontier.thread_id,
                issue_id: frontier.issue_id,
            })
            .collect(),
        die,
        deep_cut,
        finish_him,
    })
}

/// Describe a composed plan without changing its order or draw behavior.
pub fn describe(plan: &FacePlan, die: i32) -> RollFacePlan {
    let faces = plan
        .faces
        .iter()
        .map(|face| {
            let kind = match &face.kind {
                FaceKind::Comic(_) => RollFaceKind::Comic,
                FaceKind::DeepCut(_) => RollFaceKind::DeepCut,
                FaceKind::FinishHim(_) => RollFaceKind::FinishHim,
                FaceKind::RollAgain => RollFaceKind::RollAgain,
            };
            let (thread_id, issue_id, reason) = match &face.kind {
                FaceKind::Comic(comic) => (Some(comic.thread_id), Some(comic.issue_id), None),
                FaceKind::DeepCut(target) | FaceKind::FinishHim(target) => (
                    Some(target.comic.thread_id),
                    Some(target.comic.issue_id),
                    target.reason.clone(),
                ),
                FaceKind::RollAgain => (None, None, None),
            };
            RollFace {
                number: face.number,
                kind,
                thread_id,
                issue_id,
                reason,
            }
        })
        .collect();
    RollFacePlan {
        die,
        comic_count: plan.comic_count(),
        requires_roll: plan.requires_roll(),
        resolving_faces: plan.resolving_faces(),
        faces,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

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

    #[test]
    fn d20_with_sixteen_comics_exposes_four_roll_again_faces() {
        let plan = describe(&plan_pool(&pool(16), 20, None, None), 20);
        assert_eq!(plan.die, 20);
        assert_eq!(plan.comic_count, 16);
        assert!(plan.requires_roll);
        assert_eq!(plan.faces.len(), 20);
        assert_eq!(plan.resolving_faces, (1..=16).collect::<Vec<_>>());
        for (index, face) in plan.faces[..16].iter().enumerate() {
            assert_eq!(face.number, index + 1);
            assert_eq!(face.kind, RollFaceKind::Comic);
            assert_eq!(face.thread_id, Some(index as i32 + 1));
            assert_eq!(face.issue_id, Some((index as i32 + 1) * 100));
            assert_eq!(face.reason, None);
        }
        for face in &plan.faces[16..] {
            assert_eq!(face.kind, RollFaceKind::RollAgain);
            assert_eq!(face.thread_id, None);
            assert_eq!(face.issue_id, None);
        }
    }

    #[test]
    fn d20_with_ten_comics_exposes_ten_roll_again_faces() {
        let plan = describe(&plan_pool(&pool(10), 20, None, None), 20);
        assert_eq!(plan.faces.len(), 20);
        assert_eq!(plan.resolving_faces.len(), 10);
        assert_eq!(
            plan.faces
                .iter()
                .filter(|face| face.kind == RollFaceKind::RollAgain)
                .count(),
            10
        );
    }

    #[test]
    fn full_and_bounded_oversubscribed_pools_have_no_vacancies() {
        let full = describe(&plan_pool(&pool(20), 20, None, None), 20);
        assert_eq!(full.faces.len(), 20);
        assert!(full.faces.len() <= 20);
        assert!(full
            .faces
            .iter()
            .all(|face| face.kind == RollFaceKind::Comic));

        // Production bounds an oversubscribed library to the die before
        // planning (the pure domain oversubscribed shape is covered in
        // `roll_faces::tests`), so the transport plan stays within the die.
        let bounded: Vec<_> =
            crate::roll_pool::offer_frontiers(&pool(23), &std::collections::HashSet::new(), 20);
        let over = describe(&plan_pool(&bounded, 20, None, None), 20);
        assert_eq!(over.faces.len(), 20);
        assert!(over.faces.len() <= 20);
        assert_eq!(over.comic_count, 20);
        assert!(over
            .faces
            .iter()
            .all(|face| face.kind == RollFaceKind::Comic));
    }

    #[test]
    fn zero_and_one_comics_keep_the_no_roll_shape() {
        let empty = describe(&plan_pool(&[], 20, None, None), 20);
        assert_eq!(empty.comic_count, 0);
        assert!(empty.faces.is_empty());
        assert!(!empty.requires_roll);
        assert!(empty.resolving_faces.is_empty());

        let single = describe(&plan_pool(&pool(1), 20, None, None), 20);
        assert_eq!(single.comic_count, 1);
        assert_eq!(single.faces.len(), 1);
        assert_eq!(single.faces[0].kind, RollFaceKind::Comic);
        assert!(!single.requires_roll);
        assert_eq!(single.resolving_faces, vec![1]);
    }

    #[test]
    fn every_supported_ladder_keeps_comics_ordered_and_fills_only_vacancies() {
        for die in [2, 4, 6, 8, 10, 12, 20] {
            // Bounded pools only, as the handlers pass them: count == die is
            // the full die, never an oversubscribed transport plan.
            for count in 0..=die {
                let plan = describe(&plan_pool(&pool(count), die, None, None), die);
                assert!(plan.faces.len() <= die as usize, "d{die}/{count}");
                let comics = count.max(0) as usize;
                // Zero comics is empty recovery and one comic is Read Now;
                // neither composes action faces.
                let expected_faces = if comics < 2 {
                    comics
                } else {
                    comics + (die - count).max(0) as usize
                };
                assert_eq!(plan.comic_count, comics, "d{die}/{count}");
                assert_eq!(plan.faces.len(), expected_faces, "d{die}/{count}");
                for (index, face) in plan.faces[..comics].iter().enumerate() {
                    assert_eq!(face.number, index + 1);
                    assert_eq!(face.thread_id, Some(index as i32 + 1));
                }
                assert!(
                    plan.faces[comics..]
                        .iter()
                        .all(|face| face.kind == RollFaceKind::RollAgain),
                    "d{die}/{count}"
                );
            }
        }
    }

    #[test]
    fn roll_again_faces_serialize_without_comic_identity() {
        let plan = describe(&plan_pool(&pool(2), 4, None, None), 4);
        let encoded = serde_json::to_value(&plan).expect("serializes");
        let faces = encoded["faces"].as_array().expect("faces array");
        assert_eq!(faces.len(), 4);
        assert_eq!(faces[0]["kind"], "comic");
        assert_eq!(faces[0]["thread_id"], 1);
        assert_eq!(faces[0]["issue_id"], 100);
        assert_eq!(faces[2]["kind"], "roll_again");
        let again = faces[2].as_object().expect("face object");
        assert!(!again.contains_key("thread_id"));
        assert!(!again.contains_key("issue_id"));
        assert!(!again.contains_key("reason"));
        assert_eq!(
            encoded["resolving_faces"],
            Value::Array(vec![Value::from(1), Value::from(2)])
        );
    }
}
