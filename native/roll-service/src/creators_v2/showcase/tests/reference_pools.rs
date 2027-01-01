//! In-memory reference pool builder for the showcase unit regressions.
//! The production reads push the same qualifying-population rules into SQL
//! (`bounded.rs`, #8355); these pure tests still pin the population
//! definition directly.

use super::super::{CreatorPool, MIN_EXHIBITION_RATED_ISSUES};
use crate::creators_v2::{
    all_creator_ids, attribution, mean, round2, CreatorCredit, CreatorLibrary, HEADLINE_ROLES,
};
use std::collections::BTreeSet;

/// Credit roles that make a rated issue part of a creator's exhibition
/// (#6866, #7223): the canonical headline roles plus cover artists. Cover
/// authorship is never inferred from an interior credit; the `cover` role
/// must be explicitly present in the stored credit.
fn exhibits_issue(role: &str) -> bool {
    role == "cover" || HEADLINE_ROLES.contains(&role)
}

/// Build the creator pools from the library (#7223). One creator's qualifying
/// population is every distinct canonical personally rated issue on which the
/// creator carries a verified exhibiting credit (writer, artist, penciler,
/// inker, colorist, letterer or cover); multi-role credits count their issue
/// once. A creator below [`MIN_EXHIBITION_RATED_ISSUES`] rated issues is
/// rejected here, before any cover lookup, so an unrated or thinly credited
/// creator never reaches cover resolution. Cover-only creators qualify on the
/// same floors. The scene statistics describe this full population: the mean
/// and count come from every qualifying rating (never the sampled covers),
/// and `credited_roles` is the deduplicated stable union of the normalized
/// roles on those credits. Exhibition statistics stay showcase-specific; the
/// canonical headline-only detail/analytics semantics and their minimum
/// reliability rules live in `creators_v2.rs` and are untouched.
pub(super) fn build_pools(library: &CreatorLibrary) -> Vec<CreatorPool> {
    let mut pools: Vec<CreatorPool> = Vec::new();
    for creator_id in all_creator_ids(library) {
        let Some(attr) = attribution(library, creator_id) else {
            continue;
        };
        let mut ratings: Vec<f64> = Vec::new();
        let mut roles: BTreeSet<String> = BTreeSet::new();
        let mut rated_ids: Vec<i64> = Vec::new();
        for issue_id in &attr.issue_ids {
            let Some(credits) = library.credits.get(issue_id) else {
                continue;
            };
            // This creator's credits on the issue; a multi-role credit still
            // qualifies the issue once.
            let mine: Vec<&CreatorCredit> = credits
                .iter()
                .filter(|credit| credit.external_id == creator_id)
                .collect();
            if !mine
                .iter()
                .any(|credit| credit.roles.iter().any(|role| exhibits_issue(role)))
            {
                continue;
            }
            let Some(rating) = library.ratings.get(issue_id) else {
                continue;
            };
            rated_ids.push(*issue_id);
            ratings.push(*rating);
            roles.extend(mine.iter().flat_map(|credit| credit.roles.iter().cloned()));
        }
        if rated_ids.len() < MIN_EXHIBITION_RATED_ISSUES {
            continue;
        }
        rated_ids.sort_by(|a, b| {
            library
                .ratings
                .get(b)
                .copied()
                .partial_cmp(&library.ratings.get(a).copied())
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(a.cmp(b))
        });
        pools.push(CreatorPool {
            key: format!("creator:{creator_id}"),
            display_name: attr.display_name.clone(),
            average_rating: round2(mean(&ratings)),
            ratings_count: rated_ids.len() as i64,
            credited_roles: roles.into_iter().collect(),
            rated_issue_ids: rated_ids,
        });
    }
    pools
}
