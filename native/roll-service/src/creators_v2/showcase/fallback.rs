//! Cover-aware selection for the unranked mixed fallback scene (#7223, #7224).
//!
//! Ranked scenes judge cover distinctness on normalized display URLs; the
//! fallback must do the same or a provider size alias could appear once as a
//! scene cover and again as fallback art. Normalization is only ever used for
//! exclusion and distinctness: the wire keeps each issue's exact stored URL.

use super::{
    covers::{display_cover_url, usable_cover},
    CreatorShowcaseIssue, CreatorShowcaseScene,
};
use std::collections::{HashMap, HashSet};

/// Normalized display URL of every cover the ranked scenes show (#7223). The
/// fallback exclusion compares this value, never the exact stored URL: a
/// provider size alias of a scene cover is still that scene's artwork.
pub(super) fn scene_display_cover_urls(scenes: &[CreatorShowcaseScene]) -> HashSet<String> {
    scenes
        .iter()
        .flat_map(|scene| scene.issues.iter())
        .filter_map(|issue| issue.cover_url.as_deref())
        .map(display_cover_url)
        .collect()
}

/// Choose the unranked fallback issues (#7223, #7224): drop issues and covers a
/// ranked scene already shows, dedupe covers within the fallback itself by
/// normalized display URL so two provider size aliases of one artwork count
/// once, and stop at the leftover distinct-issue budget. The wire keeps each
/// issue's exact stored cover URL; only exclusion and distinctness use the
/// normalized display value.
pub(super) fn select_fallback_issues(
    candidates: Vec<CreatorShowcaseIssue>,
    covers: &HashMap<i64, Option<String>>,
    scene_cover_urls: &HashSet<String>,
    budget: usize,
) -> Vec<CreatorShowcaseIssue> {
    let mut chosen: Vec<CreatorShowcaseIssue> = Vec::new();
    let mut seen_covers: HashSet<String> = HashSet::new();
    for mut issue in candidates {
        if chosen.len() >= budget {
            break;
        }
        issue.cover_url = covers.get(&issue.issue_id).cloned().flatten();
        if let Some(display) = usable_cover(issue.cover_url.as_ref()).map(display_cover_url) {
            if scene_cover_urls.contains(&display) || !seen_covers.insert(display) {
                continue;
            }
        }
        chosen.push(issue);
    }
    chosen
}
