use super::*;

fn pair(thread_id: i32, issue_id: i32) -> ComicPair {
    ComicPair {
        thread_id,
        issue_id,
    }
}

fn pool(count: i32) -> Vec<ComicPair> {
    (1..=count).map(|n| pair(n, 100 + n)).collect()
}

fn target(comic: ComicPair, reason: &str) -> Option<ActionTarget> {
    Some(ActionTarget {
        comic,
        reason: Some(reason.to_string()),
    })
}

fn plan(count: i32, die: i32, deep: Option<ComicPair>, finish: Option<ComicPair>) -> FacePlan {
    plan_faces(FacePlanInput {
        pool: pool(count),
        die,
        deep_cut: deep.and_then(|comic| target(comic, "oldest")),
        finish_him: finish.and_then(|comic| target(comic, "nearly done")),
    })
}

/// Short label per face so layouts read at a glance.
fn layout(plan: &FacePlan) -> Vec<String> {
    plan.faces
        .iter()
        .map(|face| match &face.kind {
            FaceKind::Comic(comic) => format!("c{}", comic.thread_id),
            FaceKind::RollAgain => "again".to_string(),
            FaceKind::DeepCut(t) => format!("deep{}", t.comic.thread_id),
            FaceKind::FinishHim(t) => format!("finish{}", t.comic.thread_id),
        })
        .collect()
}

fn assert_comics_direct(plan: &FacePlan, count: i32) {
    assert_eq!(plan.comic_count(), count as usize);
    for (index, comic) in pool(count).into_iter().enumerate() {
        assert_eq!(plan.faces[index].number, index + 1);
        assert_eq!(plan.faces[index].kind, FaceKind::Comic(comic));
        assert_eq!(plan.direct_face_of(comic), Some(index + 1));
    }
}

#[test]
fn d20_with_sixteen_comics_fills_four_vacancies_in_rank_order() {
    let built = plan(16, 20, Some(pair(3, 103)), Some(pair(9, 109)));
    assert_eq!(built.faces.len(), 20);
    assert_comics_direct(&built, 16);
    assert_eq!(layout(&built)[16..], ["deep3", "finish9", "again", "again"]);
    assert_eq!(built.faces[16].number, 17);
    assert_eq!(built.faces[19].number, 20);
}

#[test]
fn ranked_actions_pass_reason_through() {
    let built = plan(16, 20, Some(pair(3, 103)), None);
    match &built.faces[16].kind {
        FaceKind::DeepCut(t) => assert_eq!(t.reason.as_deref(), Some("oldest")),
        other => panic!("expected Deep Cut, got {other:?}"),
    }
}

#[test]
fn d20_with_ten_comics_has_at_most_one_of_each_ranked_action() {
    let built = plan(10, 20, Some(pair(1, 101)), Some(pair(2, 102)));
    assert_eq!(built.faces.len(), 20);
    assert_comics_direct(&built, 10);
    let labels = layout(&built);
    assert_eq!(labels[10], "deep1");
    assert_eq!(labels[11], "finish2");
    assert!(labels[12..].iter().all(|label| label == "again"));
    assert_eq!(labels.iter().filter(|l| l.starts_with("deep")).count(), 1);
    assert_eq!(labels.iter().filter(|l| l.starts_with("finish")).count(), 1);
}

#[test]
fn full_die_gets_no_action_faces() {
    let built = plan(20, 20, Some(pair(1, 101)), Some(pair(2, 102)));
    assert_eq!(built.faces.len(), 20);
    assert_comics_direct(&built, 20);
    assert_eq!(built.resolving_faces().len(), 20);
}

#[test]
fn oversubscribed_pool_is_never_shrunk_or_padded() {
    let built = plan(23, 20, Some(pair(1, 101)), Some(pair(2, 102)));
    assert_eq!(built.faces.len(), 23);
    assert_comics_direct(&built, 23);
}

#[test]
fn dice_ladder_keeps_comics_and_only_fills_vacancies() {
    for die in [2, 4, 6, 8, 10, 12, 20] {
        for count in 2..=die + 1 {
            let built = plan(count, die, Some(pair(1, 101)), Some(pair(2, 102)));
            assert_comics_direct(&built, count);
            let vacancies = (die - count).max(0) as usize;
            assert_eq!(
                built.faces.len(),
                count as usize + vacancies,
                "d{die}/{count}"
            );
            let labels = layout(&built);
            let actions = &labels[count as usize..];
            let expected: Vec<&str> = ["deep1", "finish2"]
                .into_iter()
                .chain(std::iter::repeat("again"))
                .take(vacancies)
                .collect();
            assert_eq!(actions, expected.as_slice(), "d{die}/{count}");
        }
    }
}

#[test]
fn zero_and_one_candidates_keep_the_no_roll_behavior() {
    let empty = plan(0, 20, None, None);
    assert!(empty.faces.is_empty());
    assert!(!empty.requires_roll());
    assert_eq!(draw(&empty, &mut ScriptRng::new(&[])), None);

    let single = plan(1, 20, Some(pair(1, 101)), Some(pair(1, 101)));
    assert_eq!(layout(&single), ["c1"]);
    assert!(!single.requires_roll());
    let mut rng = ScriptRng::new(&[]);
    let outcome = draw(&single, &mut rng).expect("read now");
    assert!(outcome.landings.is_empty());
    assert_eq!(outcome.comic, pair(1, 101));
    assert_eq!(outcome.direct_face, 1);
    assert!(rng.uppers.is_empty(), "a single comic never rolls");
}

#[test]
fn single_vacancy_prefers_deep_cut_then_falls_back_to_finish_him() {
    let both = plan(19, 20, Some(pair(4, 104)), Some(pair(5, 105)));
    assert_eq!(layout(&both)[19], "deep4");

    let finish_only = plan(19, 20, None, Some(pair(5, 105)));
    assert_eq!(layout(&finish_only)[19], "finish5");

    let invalid_deep = plan(19, 20, Some(pair(99, 199)), Some(pair(5, 105)));
    assert_eq!(layout(&invalid_deep)[19], "finish5");

    let neither = plan(19, 20, None, None);
    assert_eq!(layout(&neither)[19], "again");
}

#[test]
fn both_ranked_actions_may_target_the_same_comic() {
    let built = plan(16, 20, Some(pair(7, 107)), Some(pair(7, 107)));
    assert_eq!(layout(&built)[16..], ["deep7", "finish7", "again", "again"]);
}

#[test]
fn targets_off_the_die_are_rejected() {
    // Same issue on another thread, same thread with another issue, and a
    // comic outside the bounded pool all fail the exact-pair check.
    for bad in [pair(3, 999), pair(999, 103), pair(30, 130)] {
        let built = plan(16, 20, Some(bad), Some(pair(2, 102)));
        assert_eq!(
            layout(&built)[16..],
            ["finish2", "again", "again", "again"],
            "{bad:?}"
        );
    }
}

#[test]
fn exact_identity_is_stable_across_rebuilds_and_draws() {
    let first = plan(16, 20, Some(pair(3, 103)), Some(pair(9, 109)));
    let second = plan(16, 20, Some(pair(3, 103)), Some(pair(9, 109)));
    assert_eq!(first, second);

    // Landing on Deep Cut resolves to the exact targeted pair and its direct face.
    let outcome = draw(&first, &mut ScriptRng::new(&[16])).expect("resolves");
    assert_eq!(outcome.landings, [17]);
    assert_eq!(outcome.resolving_face, 17);
    assert_eq!(outcome.comic, pair(3, 103));
    assert_eq!(outcome.direct_face, 3);
}

#[test]
fn direct_landing_resolves_immediately() {
    let built = plan(16, 20, Some(pair(3, 103)), Some(pair(9, 109)));
    let mut rng = ScriptRng::new(&[4]);
    let outcome = draw(&built, &mut rng).expect("resolves");
    assert_eq!(outcome.landings, [5]);
    assert_eq!(outcome.resolving_face, 5);
    assert_eq!(outcome.comic, pair(5, 105));
    assert_eq!(outcome.direct_face, 5);
    assert_eq!(rng.uppers, [20]);
}

#[test]
fn roll_again_lands_again_on_the_frozen_plan() {
    let built = plan(16, 20, Some(pair(3, 103)), Some(pair(9, 109)));
    let outcome = draw(&built, &mut ScriptRng::new(&[18, 17])).expect("resolves");
    assert_eq!(outcome.landings, [19, 18]);
    assert_eq!(outcome.comic, pair(9, 109));
    assert_eq!(outcome.direct_face, 9);
}

#[test]
fn visible_landings_are_bounded_and_the_tail_picks_a_resolving_face() {
    let built = plan(16, 20, Some(pair(3, 103)), Some(pair(9, 109)));
    // Three Roll Again landings, then the tail picks resolving index 17 (face 18).
    let mut rng = ScriptRng::new(&[18, 19, 18, 17]);
    let outcome = draw(&built, &mut rng).expect("resolves");
    assert_eq!(outcome.landings, [19, 20, 19]);
    assert_eq!(outcome.landings.len(), MAX_VISIBLE_LANDINGS);
    assert_eq!(outcome.resolving_face, 18);
    assert_eq!(outcome.comic, pair(9, 109));
    assert_eq!(rng.uppers, [20, 20, 20, 18]);
}

/// Scripted index source. Past the script it records the request and returns
/// 0 so the enumerator can branch on that request.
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Ratio(u128, u128);

impl Ratio {
    fn new(num: u128, den: u128) -> Self {
        let g = gcd(num, den).max(1);
        Ratio(num / g, den / g)
    }
    fn add(self, other: Ratio) -> Ratio {
        Ratio::new(self.0 * other.1 + other.0 * self.1, self.1 * other.1)
    }
}

fn gcd(a: u128, b: u128) -> u128 {
    if b == 0 {
        a
    } else {
        gcd(b, a % b)
    }
}

/// Exact probability of every outcome, by walking every pick sequence.
fn enumerate(plan: &FacePlan) -> Vec<(FaceDraw, Ratio)> {
    let mut leaves = Vec::new();
    let mut stack = vec![Vec::<usize>::new()];
    while let Some(prefix) = stack.pop() {
        let mut rng = ScriptRng::new(&prefix);
        let outcome = draw(plan, &mut rng).expect("two or more comics resolve");
        if rng.uppers.len() > prefix.len() {
            let upper = rng.uppers[prefix.len()];
            for value in 0..upper {
                let mut next = prefix.clone();
                next.push(value);
                stack.push(next);
            }
        } else {
            let den: u128 = rng.uppers.iter().map(|&u| u as u128).product();
            leaves.push((outcome, Ratio::new(1, den)));
        }
    }
    leaves
}

fn odds_by<K: PartialEq>(
    leaves: &[(FaceDraw, Ratio)],
    key: impl Fn(&FaceDraw) -> K,
) -> Vec<(K, Ratio)> {
    let mut totals: Vec<(K, Ratio)> = Vec::new();
    for (outcome, p) in leaves {
        let k = key(outcome);
        match totals.iter_mut().find(|(existing, _)| *existing == k) {
            Some((_, total)) => *total = total.add(*p),
            None => totals.push((k, *p)),
        }
    }
    totals
}

fn total(leaves: &[(FaceDraw, Ratio)]) -> Ratio {
    leaves.iter().fold(Ratio(0, 1), |acc, (_, p)| acc.add(*p))
}

#[test]
fn every_physical_face_is_equally_likely_on_the_first_landing() {
    let built = plan(16, 20, Some(pair(3, 103)), Some(pair(9, 109)));
    let leaves = enumerate(&built);
    assert_eq!(total(&leaves), Ratio(1, 1));
    let first = odds_by(&leaves, |d| d.landings[0]);
    assert_eq!(first.len(), 20);
    for (_, p) in first {
        assert_eq!(p, Ratio(1, 20));
    }
}

#[test]
fn sixteen_comics_two_ranked_two_rerolls_matches_the_contract_odds() {
    let separate = plan(16, 20, Some(pair(3, 103)), Some(pair(9, 109)));
    let leaves = enumerate(&separate);
    assert_eq!(total(&leaves), Ratio(1, 1));
    for (face, p) in odds_by(&leaves, |d| d.resolving_face) {
        assert!(face <= 18, "Roll Again never resolves");
        assert_eq!(p, Ratio(1, 18), "face {face}");
    }
    for (comic, p) in odds_by(&leaves, |d| d.comic) {
        let expected = if comic == pair(3, 103) || comic == pair(9, 109) {
            Ratio(2, 18)
        } else {
            Ratio(1, 18)
        };
        assert_eq!(p, Ratio::new(expected.0, expected.1), "{comic:?}");
    }

    let same = plan(16, 20, Some(pair(7, 107)), Some(pair(7, 107)));
    let leaves = enumerate(&same);
    assert_eq!(total(&leaves), Ratio(1, 1));
    for (comic, p) in odds_by(&leaves, |d| d.comic) {
        let expected = if comic == pair(7, 107) {
            Ratio::new(3, 18)
        } else {
            Ratio::new(1, 18)
        };
        assert_eq!(p, expected, "{comic:?}");
    }
}

#[test]
fn every_draw_path_is_bounded() {
    for count in [2, 10, 16, 19] {
        let built = plan(count, 20, Some(pair(1, 101)), Some(pair(2, 102)));
        for (outcome, _) in enumerate(&built) {
            assert!(!outcome.landings.is_empty());
            assert!(outcome.landings.len() <= MAX_VISIBLE_LANDINGS);
            assert_eq!(
                built.direct_face_of(outcome.comic),
                Some(outcome.direct_face)
            );
        }
    }
}

#[test]
fn system_rng_draws_resolve_to_a_comic_on_the_die() {
    let built = plan(16, 20, Some(pair(3, 103)), Some(pair(9, 109)));
    for _ in 0..50 {
        let outcome = draw(&built, &mut SystemFaceRng).expect("resolves");
        assert!(outcome.landings.len() <= MAX_VISIBLE_LANDINGS);
        assert_eq!(
            built.direct_face_of(outcome.comic),
            Some(outcome.direct_face)
        );
    }
}
