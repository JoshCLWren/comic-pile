//! Pure face plan and draw primitive for Roll special faces (#6789, part of #4405).
//!
//! This module has no I/O. Callers pass the already-bounded, canonically
//! ordered pool of exact `(thread, issue)` pairs that `roll_pool` produced,
//! the active logical die, and any ranked action targets they have already
//! resolved. They get back a typed, one-based face plan and, from [`draw`], the
//! ordered physical landings plus the exact comic the roll resolves to.
//!
//! Face plan rules (owner contract #4405, 2026-12-12):
//! - Comic faces keep the pool's order: face `n` is `pool[n - 1]`. Comics are
//!   never dropped, reordered or duplicated, even when the pool exceeds the die.
//! - Only genuine vacancies (`die - comics`) receive actions: Deep Cut first,
//!   Finish Him! second, every remaining vacancy Roll Again. With one vacancy
//!   the first *available* ranked action wins.
//! - A ranked action is available only when its target is an exact pair
//!   already on the die. Either action may target the same comic. An
//!   unavailable action never appears; its vacancy falls through.
//! - Fewer than two comics keeps the existing behavior: zero comics is the
//!   empty-pool recovery and one comic is Read Now. Neither gets action faces.
//!
//! Draw rules: every physical face has equal odds. Landing on Roll Again draws
//! again on the same frozen plan. At most [`MAX_VISIBLE_LANDINGS`] landings are
//! shown. If the last one is still Roll Again, the outcome is chosen uniformly
//! among resolving faces, which is exactly the distribution unbounded rerolling
//! converges to. So the final odds of each resolving face are `1 / resolving`.
//!
//! Runtime callers use [`SystemFaceRng`]; tests script a [`FaceRng`].

pub mod deep_cut;
pub mod finish_him;
pub mod plan;

/// One exact comic on the die.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ComicPair {
    pub thread_id: i32,
    pub issue_id: i32,
}

/// A ranked action target that the caller has already resolved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActionTarget {
    pub comic: ComicPair,
    /// Short reader-facing reason, passed through unchanged.
    pub reason: Option<String>,
}

/// What one physical face does when the die lands on it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FaceKind {
    /// A direct comic face.
    Comic(ComicPair),
    /// Draw again on the same plan.
    RollAgain,
    /// Resolve to the targeted comic already on the die.
    DeepCut(ActionTarget),
    /// Resolve to the targeted comic already on the die.
    FinishHim(ActionTarget),
}

impl FaceKind {
    /// The comic this face resolves to, or `None` for Roll Again.
    pub fn resolves_to(&self) -> Option<ComicPair> {
        match self {
            FaceKind::Comic(comic) => Some(*comic),
            FaceKind::DeepCut(target) | FaceKind::FinishHim(target) => Some(target.comic),
            FaceKind::RollAgain => None,
        }
    }
}

/// One physical face, numbered from 1.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Face {
    pub number: usize,
    pub kind: FaceKind,
}

/// The frozen faces of one logical die.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FacePlan {
    pub faces: Vec<Face>,
    comic_count: usize,
}

/// Inputs to [`plan_faces`].
#[derive(Debug, Clone, Default)]
pub struct FacePlanInput {
    /// Already-bounded pool in canonical face order.
    pub pool: Vec<ComicPair>,
    /// Active logical die size. Non-positive values mean no vacancies.
    pub die: i32,
    pub deep_cut: Option<ActionTarget>,
    pub finish_him: Option<ActionTarget>,
}

/// Visible landings an animation shows before the unbiased tail resolves.
pub const MAX_VISIBLE_LANDINGS: usize = 3;

/// Injectable uniform index source.
pub trait FaceRng {
    /// Return an index in `0..upper`, uniformly. `upper` is always at least 1.
    fn pick(&mut self, upper: usize) -> usize;
}

/// [`FaceRng`] backed by the thread-local `rand` generator, as `roll_offer` uses.
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemFaceRng;

impl FaceRng for SystemFaceRng {
    fn pick(&mut self, upper: usize) -> usize {
        use rand::RngExt;
        rand::rng().random_range(0..upper)
    }
}

/// Outcome of one [`draw`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FaceDraw {
    /// One-based physical faces landed on, in order. Every entry but the last
    /// is Roll Again, unless the visible bound was reached.
    pub landings: Vec<usize>,
    /// One-based face that resolved the roll. It equals the last landing
    /// unless the unbiased tail chose it.
    pub resolving_face: usize,
    /// Exact comic the roll resolves to.
    pub comic: ComicPair,
    /// One-based direct comic face of that comic on this die.
    pub direct_face: usize,
}

/// Build the frozen face plan for one die.
pub fn plan_faces(input: FacePlanInput) -> FacePlan {
    let FacePlanInput {
        pool,
        die,
        deep_cut,
        finish_him,
    } = input;
    let comic_count = pool.len();
    let mut kinds: Vec<FaceKind> = pool.iter().copied().map(FaceKind::Comic).collect();
    if comic_count >= 2 {
        let vacancies = (die.max(0) as usize).saturating_sub(comic_count);
        let on_die = |target: &Option<ActionTarget>| {
            target
                .as_ref()
                .filter(|target| pool.contains(&target.comic))
                .cloned()
        };
        let ranked = [
            on_die(&deep_cut).map(FaceKind::DeepCut),
            on_die(&finish_him).map(FaceKind::FinishHim),
        ];
        let mut actions = ranked.into_iter().flatten();
        for _ in 0..vacancies {
            kinds.push(actions.next().unwrap_or(FaceKind::RollAgain));
        }
    }
    FacePlan {
        faces: kinds
            .into_iter()
            .enumerate()
            .map(|(index, kind)| Face {
                number: index + 1,
                kind,
            })
            .collect(),
        comic_count,
    }
}

impl FacePlan {
    /// Number of direct comic faces.
    pub fn comic_count(&self) -> usize {
        self.comic_count
    }

    /// Whether a physical roll happens at all (two or more comics).
    pub fn requires_roll(&self) -> bool {
        self.comic_count >= 2
    }

    /// One-based faces that resolve to a comic (everything but Roll Again).
    pub fn resolving_faces(&self) -> Vec<usize> {
        self.faces
            .iter()
            .filter(|face| face.kind != FaceKind::RollAgain)
            .map(|face| face.number)
            .collect()
    }

    /// One-based direct comic face of `comic`, if it is on this die.
    pub fn direct_face_of(&self, comic: ComicPair) -> Option<usize> {
        self.faces
            .iter()
            .find(|face| face.kind == FaceKind::Comic(comic))
            .map(|face| face.number)
    }

    fn face(&self, number: usize) -> &Face {
        &self.faces[number - 1]
    }
}

/// Draw from a frozen plan.
///
/// Returns `None` for the zero-comic recovery case. One comic resolves to Read
/// Now with no landings. Otherwise every face is equally likely on each
/// landing, Roll Again lands again, and after [`MAX_VISIBLE_LANDINGS`] the
/// outcome is chosen uniformly among resolving faces.
pub fn draw(plan: &FacePlan, rng: &mut impl FaceRng) -> Option<FaceDraw> {
    if plan.comic_count == 0 {
        return None;
    }
    if !plan.requires_roll() {
        let comic = plan.faces[0].kind.resolves_to()?;
        return Some(FaceDraw {
            landings: Vec::new(),
            resolving_face: 1,
            comic,
            direct_face: 1,
        });
    }
    let total = plan.faces.len();
    let mut landings = Vec::with_capacity(MAX_VISIBLE_LANDINGS);
    let mut resolving_face = None;
    while landings.len() < MAX_VISIBLE_LANDINGS {
        let number = rng.pick(total) + 1;
        landings.push(number);
        if plan.face(number).kind != FaceKind::RollAgain {
            resolving_face = Some(number);
            break;
        }
    }
    let resolving_face = match resolving_face {
        Some(number) => number,
        None => {
            let resolving = plan.resolving_faces();
            resolving[rng.pick(resolving.len())]
        }
    };
    let comic = plan.face(resolving_face).kind.resolves_to()?;
    let direct_face = plan.direct_face_of(comic)?;
    Some(FaceDraw {
        landings,
        resolving_face,
        comic,
        direct_face,
    })
}

#[cfg(test)]
mod tests;
