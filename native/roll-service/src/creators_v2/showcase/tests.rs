//! In-memory unit regressions for the exhibition floors, qualifying
//! population and credited-role union (#7223). The authenticated
//! DB-backed HTTP contract lives in `tests/creators_showcase_*`; these
//! tests pin the pure pool/scene rules without a database.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::*;
use crate::creators_v2::{CreatorCredit, CreatorLibrary, OwnedIssue};
use self::reference_pools::build_pools;
use std::collections::{HashMap, HashSet};

fn owned_issue(id: i64, thread_id: i64, number: &str) -> OwnedIssue {
    OwnedIssue {
        id,
        status: "read".to_string(),
        thread_id,
        thread_title: format!("Series {thread_id}"),
        issue_number: number.to_string(),
        queue_position: 1,
        position: 1,
    }
}

fn credit(external_id: i64, roles: &[&str]) -> CreatorCredit {
    CreatorCredit {
        external_id,
        roles: roles.iter().map(|role| role.to_string()).collect(),
        display_name: format!("Creator {external_id}"),
    }
}

fn library(
    issue_ids: &[i64],
    credits: HashMap<i64, Vec<CreatorCredit>>,
    ratings: HashMap<i64, f64>,
) -> CreatorLibrary {
    let issues: Vec<OwnedIssue> = issue_ids
        .iter()
        .enumerate()
        .map(|(index, id)| owned_issue(*id, index as i64 + 1, &(index + 1).to_string()))
        .collect();
    let issue_index = issues
        .iter()
        .enumerate()
        .map(|(index, issue)| (issue.id, index))
        .collect();
    let metadata_issues: HashSet<i64> = credits.keys().copied().collect();
    CreatorLibrary {
        issues,
        issue_index,
        credits,
        ratings,
        rating_timestamps: HashMap::new(),
        metadata_issues,
        missing_rating_causes: HashMap::new(),
        coverage_override: None,
    }
}

fn pool_for(pools: &[CreatorPool], creator_id: i64) -> Option<&CreatorPool> {
    pools
        .iter()
        .find(|pool| pool.key == format!("creator:{creator_id}"))
}

/// One rated, exhibited issue: a creator credit plus a personal rating.
fn rated_issue(
    issues: &mut Vec<i64>,
    credits: &mut HashMap<i64, Vec<CreatorCredit>>,
    ratings: &mut HashMap<i64, f64>,
    id: i64,
    creator_id: i64,
    roles: &[&str],
    rating: f64,
) {
    issues.push(id);
    credits
        .entry(id)
        .or_default()
        .push(credit(creator_id, roles));
    ratings.insert(id, rating);
}

#[test]
fn creators_below_six_rated_issues_are_rejected_before_cover_lookup() {
    let mut issues = Vec::new();
    let mut credits: HashMap<i64, Vec<CreatorCredit>> = HashMap::new();
    let mut ratings: HashMap<i64, f64> = HashMap::new();
    // The Scot Eaton shape: one rated penciler credit plus one artist credit
    // with no rating. The unrated issue can never fill the threshold.
    rated_issue(
        &mut issues,
        &mut credits,
        &mut ratings,
        1,
        100,
        &["penciler"],
        4.0,
    );
    issues.push(2);
    credits.entry(2).or_default().push(credit(100, &["artist"]));
    // A five-rated-issue creator: still one short of the floor.
    for id in 3..=7 {
        rated_issue(
            &mut issues,
            &mut credits,
            &mut ratings,
            id,
            150,
            &["writer"],
            4.0,
        );
    }
    // A second creator reaches the floor with six rated issues.
    for id in 8..=13 {
        rated_issue(
            &mut issues,
            &mut credits,
            &mut ratings,
            id,
            200,
            &["writer"],
            5.0,
        );
    }
    let library = library(&issues, credits, ratings);
    let pools = build_pools(&library);
    assert!(
        pool_for(&pools, 100).is_none(),
        "the Scot Eaton shape must be rejected before any cover lookup: {pools:?}"
    );
    assert!(
        pool_for(&pools, 150).is_none(),
        "five rated issues must be rejected before any cover lookup: {pools:?}"
    );
    let pool = pool_for(&pools, 200).expect("six rated issues qualify");
    assert_eq!(pool.ratings_count, 6);
    assert_eq!(pool.average_rating, 5.0);
    assert_eq!(pool.credited_roles, vec!["writer".to_string()]);
}

#[test]
fn cover_only_creators_qualify_on_the_same_floors() {
    let mut issues = Vec::new();
    let mut credits: HashMap<i64, Vec<CreatorCredit>> = HashMap::new();
    let mut ratings: HashMap<i64, f64> = HashMap::new();
    for id in 1..=6 {
        rated_issue(
            &mut issues,
            &mut credits,
            &mut ratings,
            id,
            300,
            &["cover"],
            4.5,
        );
    }
    // An editor-only credit is not an exhibiting role, however many issues.
    for id in 7..=12 {
        rated_issue(
            &mut issues,
            &mut credits,
            &mut ratings,
            id,
            400,
            &["editor"],
            5.0,
        );
    }
    let library = library(&issues, credits, ratings);
    let pools = build_pools(&library);
    let cover_artist = pool_for(&pools, 300).expect("cover-only creator qualifies");
    assert_eq!(cover_artist.ratings_count, 6);
    assert_eq!(cover_artist.average_rating, 4.5);
    assert_eq!(cover_artist.credited_roles, vec!["cover".to_string()]);
    assert!(
        pool_for(&pools, 400).is_none(),
        "editor-only credits never exhibit"
    );
}

#[test]
fn multi_role_credits_count_once_and_union_the_qualifying_roles() {
    let mut issues = Vec::new();
    let mut credits: HashMap<i64, Vec<CreatorCredit>> = HashMap::new();
    let mut ratings: HashMap<i64, f64> = HashMap::new();
    // Six issues, one multi-role credit mix; one credit also carries a
    // contract-defined non-exhibiting role on an otherwise qualifying issue.
    rated_issue(
        &mut issues,
        &mut credits,
        &mut ratings,
        1,
        500,
        &["writer", "artist"],
        5.0,
    );
    rated_issue(
        &mut issues,
        &mut credits,
        &mut ratings,
        2,
        500,
        &["writer"],
        4.0,
    );
    rated_issue(
        &mut issues,
        &mut credits,
        &mut ratings,
        3,
        500,
        &["cover"],
        4.0,
    );
    rated_issue(
        &mut issues,
        &mut credits,
        &mut ratings,
        4,
        500,
        &["penciler"],
        3.0,
    );
    rated_issue(
        &mut issues,
        &mut credits,
        &mut ratings,
        5,
        500,
        &["inker"],
        3.0,
    );
    rated_issue(
        &mut issues,
        &mut credits,
        &mut ratings,
        6,
        500,
        &["letterer"],
        3.0,
    );
    credits
        .entry(1)
        .or_default()
        .push(credit(500, &["writer", "editor"]));
    // The same creator on a seventh issue through a different creator id is
    // a different creator; here only the duplicate-role credit matters.
    let library = library(&issues, credits, ratings);
    let pools = build_pools(&library);
    let pool = pool_for(&pools, 500).expect("qualifying creator");
    assert_eq!(
        pool.ratings_count, 6,
        "multi-role credits never multiply one issue: {pool:?}"
    );
    assert_eq!(
        pool.credited_roles,
        vec![
            "artist".to_string(),
            "cover".to_string(),
            "editor".to_string(),
            "inker".to_string(),
            "letterer".to_string(),
            "penciler".to_string(),
            "writer".to_string(),
        ],
        "the role union is stable-ordered and deduplicated: {pool:?}"
    );
    // (5 + 4 + 4 + 3 + 3 + 3) / 6 = 3.67 (round-half-even on 3.666...)
    assert_eq!(pool.average_rating, 3.67);
    // Ranked by rating desc, then issue id asc.
    assert_eq!(pool.rated_issue_ids, vec![1, 2, 3, 4, 5, 6]);
}

#[test]
fn full_population_statistics_ignore_uncredited_and_unrated_issues() {
    let mut issues = Vec::new();
    let mut credits: HashMap<i64, Vec<CreatorCredit>> = HashMap::new();
    let mut ratings: HashMap<i64, f64> = HashMap::new();
    // The Alan Moore shape: 56 distinct rated issues, 50 at 5.0 and 6 at
    // 3.0, writer/artist roles mixed.
    for id in 1..=50i64 {
        rated_issue(
            &mut issues,
            &mut credits,
            &mut ratings,
            id,
            600,
            &["writer"],
            5.0,
        );
    }
    for id in 51..=56i64 {
        let roles = if id % 2 == 0 {
            &["writer", "artist"][..]
        } else {
            &["artist"][..]
        };
        rated_issue(&mut issues, &mut credits, &mut ratings, id, 600, roles, 3.0);
    }
    // An unrelated highly rated title and an unrated credited issue must not
    // move the creator's statistics.
    rated_issue(
        &mut issues,
        &mut credits,
        &mut ratings,
        57,
        601,
        &["writer"],
        5.0,
    );
    issues.push(58);
    credits
        .entry(58)
        .or_default()
        .push(credit(600, &["writer"]));
    let library = library(&issues, credits, ratings);
    let pools = build_pools(&library);
    let pool = pool_for(&pools, 600).expect("qualifying creator");
    assert_eq!(pool.ratings_count, 56);
    // (50*5 + 6*3) / 56 = 4.785714... rounds half-even to 4.79.
    assert_eq!(pool.average_rating, 4.79);
    assert_eq!(
        pool.credited_roles,
        vec!["artist".to_string(), "writer".to_string()]
    );
    assert_eq!(pool.rated_issue_ids.len(), 56);
    assert!(!pool.rated_issue_ids.contains(&57));
    assert!(!pool.rated_issue_ids.contains(&58));
}

#[test]
fn scene_issues_enforce_the_six_distinct_cover_floor() {
    let library_issues: Vec<i64> = (1..=9).collect();
    let library = library(
        &library_issues,
        HashMap::new(),
        (1..=9).map(|id| (id, 4.0)).collect(),
    );
    let pool = CreatorPool {
        key: "creator:1".to_string(),
        display_name: "Test".to_string(),
        average_rating: 4.0,
        ratings_count: 9,
        credited_roles: vec!["writer".to_string()],
        rated_issue_ids: (1..=9).collect(),
    };
    let mut all: HashMap<i64, Option<String>> = HashMap::new();
    for id in 1..=9 {
        all.insert(id, Some(format!("https://img/{id}.jpg")));
    }
    // Six distinct usable covers fill the floor.
    let mut six: HashMap<i64, Option<String>> = HashMap::new();
    for id in 1..=6 {
        six.insert(id, all[&id].clone());
    }
    assert_eq!(
        scene_issues(&pool, &library, &six).len(),
        MIN_EXHIBITION_COVERS
    );
    // One missing cover leaves five usable issues: below the floor.
    let mut missing = six.clone();
    missing.insert(6, None);
    assert_eq!(scene_issues(&pool, &library, &missing).len(), 5);
    // A blank cover is unusable too.
    let mut blank = six.clone();
    blank.insert(6, Some("   ".to_string()));
    assert_eq!(scene_issues(&pool, &library, &blank).len(), 5);
    // Six rated issues whose stored covers include two size aliases of one
    // asset: five distinct display URLs stay below the floor.
    let mut aliases: HashMap<i64, Option<String>> = HashMap::new();
    for id in 1..=4 {
        aliases.insert(id, Some(format!("https://img/{id}.jpg")));
    }
    aliases.insert(
        5,
        Some("https://comicvine.gamespot.com/a/uploads/scale_medium/1/2/3/cover.jpg".to_string()),
    );
    aliases.insert(
        6,
        Some("https://comicvine.gamespot.com/a/uploads/original/1/2/3/cover.jpg".to_string()),
    );
    let alias_issues = scene_issues(&pool, &library, &aliases);
    assert_eq!(
        alias_issues.len(),
        MIN_EXHIBITION_COVERS - 1,
        "size aliases cannot count twice: {alias_issues:?}"
    );
    // With more usable art than the floor, every distinct cover is kept and
    // the wire keeps the exact stored URL.
    let mut distinct = all.clone();
    distinct.insert(
        9,
        Some("https://comicvine.gamespot.com/a/uploads/original/1/2/3/other.jpg".to_string()),
    );
    let filled = scene_issues(&pool, &library, &distinct);
    assert_eq!(filled.len(), 9);
    assert_eq!(
        filled.first().and_then(|issue| issue.cover_url.as_deref()),
        Some("https://img/1.jpg"),
        "the wire keeps the exact stored cover URL"
    );
    let distinct_covers: HashSet<&str> = filled
        .iter()
        .filter_map(|issue| issue.cover_url.as_deref())
        .collect();
    assert_eq!(distinct_covers.len(), 9);
}

#[test]
fn scene_issues_keep_rating_order_and_skip_issues_without_art() {
    let issues: Vec<i64> = (1..=8).collect();
    let library = library(&issues, HashMap::new(), HashMap::new());
    // Rating desc, id asc order as built by build_pools.
    let pool = CreatorPool {
        key: "creator:1".to_string(),
        display_name: "Test".to_string(),
        average_rating: 4.0,
        ratings_count: 8,
        credited_roles: vec!["writer".to_string()],
        rated_issue_ids: vec![8, 3, 5, 1, 2, 4, 6, 7],
    };
    let mut covers: HashMap<i64, Option<String>> = HashMap::new();
    for id in 1..=8 {
        covers.insert(id, Some(format!("https://img/{id}.jpg")));
    }
    covers.insert(3, None);
    let shown = scene_issues(&pool, &library, &covers);
    let ids: Vec<i64> = shown.iter().map(|issue| issue.issue_id).collect();
    assert_eq!(
        ids,
        vec![8, 5, 1, 2, 4, 6, 7],
        "pool order preserved, issue 3 skipped: {ids:?}"
    );
}

mod bounded_index_path;
mod capacity;
mod fallback;
mod reference_pools;
