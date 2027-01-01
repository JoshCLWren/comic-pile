//! Capacity and seeded tie-ordering regressions for #7224 (#7223 floors):
//! every eligible creator can fill up to 64 distinct usable covers, remains
//! ranked by personal rating descending, and keeps deterministic equal-rating
//! order within one exhibition seed while allowing it to vary across seeds.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::{credit, library, pool_for};
use super::reference_pools::build_pools;
use crate::creators_v2::showcase::{
    display_cover_url, order, scene_issues, CreatorPool, MAX_ISSUES_PER_SCENE,
};
use crate::creators_v2::CreatorCredit;
use std::collections::{HashMap, HashSet};

fn pool_with_ids(rated_issue_ids: Vec<i64>) -> CreatorPool {
    CreatorPool {
        key: "creator:1".to_string(),
        display_name: "Test".to_string(),
        average_rating: 4.0,
        ratings_count: rated_issue_ids.len() as i64,
        credited_roles: vec!["writer".to_string()],
        rated_issue_ids,
    }
}

#[test]
fn scene_capacity_tiers_cover_six_fifteen_sixty_four_and_eighty() {
    for (count, expected) in [(6usize, 6usize), (15, 15), (64, 64), (80, 64)] {
        let ids: Vec<i64> = (1..=count as i64).collect();
        let library = library(&ids, HashMap::new(), HashMap::new());
        let pool = pool_with_ids(ids.clone());
        let covers: HashMap<i64, Option<String>> = ids
            .iter()
            .map(|id| (*id, Some(format!("https://img/{id}.jpg"))))
            .collect();
        let shown = scene_issues(&pool, &library, &covers);
        assert_eq!(shown.len(), expected, "count {count}");
        let shown_ids: HashSet<i64> = shown.iter().map(|issue| issue.issue_id).collect();
        assert_eq!(shown_ids.len(), expected, "count {count}");
        let shown_covers: HashSet<&str> = shown
            .iter()
            .filter_map(|issue| issue.cover_url.as_deref())
            .collect();
        assert_eq!(shown_covers.len(), expected, "count {count}");
    }
}

#[test]
fn scene_continues_past_missing_duplicate_and_alias_art_until_its_cap() {
    let ids: Vec<i64> = (1..=80).collect();
    let library = library(&ids, HashMap::new(), HashMap::new());
    let pool = pool_with_ids(ids.clone());
    let mut covers: HashMap<i64, Option<String>> = HashMap::new();
    for id in &ids {
        let cover = match *id {
            1..=5 => None,
            6 => Some("   ".to_string()),
            7 | 8 => Some("https://img/dup.jpg".to_string()),
            9 => Some(
                "https://comicvine.gamespot.com/a/uploads/scale_medium/1/2/alias.jpg".to_string(),
            ),
            10 => {
                Some("https://comicvine.gamespot.com/a/uploads/original/1/2/alias.jpg".to_string())
            }
            _ => Some(format!("https://img/unique-{id}.jpg")),
        };
        covers.insert(*id, cover);
    }
    let shown = scene_issues(&pool, &library, &covers);
    assert_eq!(shown.len(), MAX_ISSUES_PER_SCENE);
    let shown_ids: Vec<i64> = shown.iter().map(|issue| issue.issue_id).collect();
    assert!(
        !shown_ids.iter().any(|id| *id <= 6),
        "missing or blank art is skipped: {shown_ids:?}"
    );
    let mut normalized: Vec<String> = shown
        .iter()
        .filter_map(|issue| issue.cover_url.as_deref().map(display_cover_url))
        .collect();
    normalized.sort();
    normalized.dedup();
    assert_eq!(
        normalized.len(),
        MAX_ISSUES_PER_SCENE,
        "normalized display covers stay distinct"
    );
}

#[test]
fn seeded_ties_are_stable_within_a_seed_vary_across_seeds_and_keep_rating_order() {
    let ids: Vec<i64> = (1..=20).collect();
    let mut credits: HashMap<i64, Vec<CreatorCredit>> = HashMap::new();
    let mut ratings: HashMap<i64, f64> = HashMap::new();
    for id in &ids {
        credits.insert(*id, vec![credit(1, &["writer"])]);
        ratings.insert(*id, if *id <= 12 { 5.0 } else { 4.0 });
    }
    let library = library(&ids, credits, ratings);
    let order_for = |seed: u32| {
        let mut pools = build_pools(&library);
        order::order_pool_issues(&mut pools, &library.ratings, seed);
        pool_for(&pools, 1).unwrap().rated_issue_ids.clone()
    };
    let seeds: Vec<u32> = (0..12).collect();
    let orders: Vec<Vec<i64>> = seeds.iter().map(|seed| order_for(*seed)).collect();
    for (seed, ordered) in seeds.iter().zip(&orders) {
        assert_eq!(
            &order_for(*seed),
            ordered,
            "seed {seed} repeats the equal-rating tie order"
        );
        let mut all_ids = ordered.clone();
        all_ids.sort_unstable();
        assert_eq!(&all_ids, &ids, "seed {seed} keeps every issue exactly once");
        let ordered_ratings: Vec<f64> = ordered
            .iter()
            .map(|id| library.ratings.get(id).copied().unwrap())
            .collect();
        assert!(
            ordered_ratings.windows(2).all(|pair| pair[0] >= pair[1]),
            "seed {seed}: rating stays primary: {ordered_ratings:?}"
        );
        // The 5.0 issues always occupy the top twelve, ordered by this seed's
        // tie key; a 4.0 issue never outranks a 5.0 one.
        let top: HashSet<i64> = ordered[..12].iter().copied().collect();
        let expected_top: HashSet<i64> = (1..=12).collect();
        assert_eq!(
            top, expected_top,
            "seed {seed}: no 4.0 issue outranks a 5.0 issue"
        );
        let mut expected_top_order: Vec<i64> = (1..=12).collect();
        expected_top_order.sort_by_cached_key(|id| (order::issue_tie_key(*seed, *id), *id));
        assert_eq!(
            &ordered[..12],
            &expected_top_order[..],
            "seed {seed}: 5.0 ties follow the seeded tie key"
        );
        let mut expected_bottom_order: Vec<i64> = (13..=20).collect();
        expected_bottom_order.sort_by_cached_key(|id| (order::issue_tie_key(*seed, *id), *id));
        assert_eq!(
            &ordered[12..],
            &expected_bottom_order[..],
            "seed {seed}: 4.0 ties follow the seeded tie key"
        );
    }
    let distinct: HashSet<&Vec<i64>> = orders.iter().collect();
    assert!(
        distinct.len() > 1,
        "equal-rated order varies across seeds: only {} distinct orders",
        distinct.len()
    );
}
