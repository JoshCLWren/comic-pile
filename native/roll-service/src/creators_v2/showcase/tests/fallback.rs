//! In-memory fallback regressions (#7223/#7224): normalized display cover
//! URLs drive exclusion against ranked scenes and dedupe within the fallback,
//! while the wire keeps each issue's exact stored cover URL.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::super::covers::display_cover_url;
use super::super::fallback::{scene_display_cover_urls, select_fallback_issues};
use super::super::{CreatorShowcaseIssue, CreatorShowcaseScene};
use crate::creators_v2::CreatorSummaryCoverage;
use std::collections::HashMap;

fn scene_with_issues(issues: Vec<CreatorShowcaseIssue>) -> CreatorShowcaseScene {
    CreatorShowcaseScene {
        canonical_creator_key: "creator:1".to_string(),
        display_name: "Scene".to_string(),
        average_rating: Some(4.0),
        ratings_count: issues.len() as i64,
        credited_roles: vec!["writer".to_string()],
        coverage: CreatorSummaryCoverage {
            rated_issues_total: 0,
            rated_issues_with_creator_metadata: 0,
            ratings_complete: true,
            read_unrated_issues_total: 0,
            read_unrated_issues_with_creator_metadata: 0,
            read_unrated_complete: true,
            unread_issues_total: 0,
            unread_issues_with_creator_metadata: 0,
            upcoming_complete: true,
        },
        issues,
    }
}

#[test]
fn fallback_dedupes_and_excludes_covers_by_normalized_display_url() {
    let candidate = |issue_id: i64, cover: Option<&str>| CreatorShowcaseIssue {
        issue_id,
        issue_number: issue_id.to_string(),
        thread_id: 1,
        thread_title: "Fallback Series".to_string(),
        effective_rating: None,
        cover_url: cover.map(str::to_owned),
    };
    // The ranked scene stores a non-display rendition of its asset, so only a
    // normalized scene set can match the fallback alias below.
    let scene_alias = "https://comicvine.gamespot.com/a/uploads/scale_large/1/2/scene-asset.jpg";
    let scene_cover_urls =
        scene_display_cover_urls(&[scene_with_issues(vec![candidate(99, Some(scene_alias))])]);
    assert_eq!(
        scene_cover_urls,
        [display_cover_url(scene_alias)].into_iter().collect(),
        "scene covers enter exclusion normalized"
    );
    let fallback_medium =
        "https://comicvine.gamespot.com/a/uploads/scale_medium/9/8/fallback-asset.jpg";
    let fallback_original =
        "https://comicvine.gamespot.com/a/uploads/original/9/8/fallback-asset.jpg";
    let candidates = vec![
        // Alias of the ranked scene's asset: excluded by normalized display URL.
        candidate(
            1,
            Some("https://comicvine.gamespot.com/a/uploads/original/1/2/scene-asset.jpg"),
        ),
        // First rendition of a fallback asset: kept, keeping its exact stored URL.
        candidate(2, Some(fallback_medium)),
        // Second rendition of that same fallback asset: deduped, not a second cover.
        candidate(3, Some(fallback_original)),
        // No stored cover: carried as an unranked issue like any other.
        candidate(4, None),
        // Distinct artwork: kept.
        candidate(5, Some("https://img/fallback-unique.jpg")),
    ];
    let covers: HashMap<i64, Option<String>> = candidates
        .iter()
        .map(|issue| (issue.issue_id, issue.cover_url.clone()))
        .collect();
    let chosen = select_fallback_issues(candidates.clone(), &covers, &scene_cover_urls, 6);
    let chosen_ids: Vec<i64> = chosen.iter().map(|issue| issue.issue_id).collect();
    assert_eq!(
        chosen_ids,
        vec![2, 4, 5],
        "scene alias excluded and fallback aliases deduped: {chosen:?}"
    );
    assert_eq!(
        chosen[0].cover_url.as_deref(),
        Some(fallback_medium),
        "the wire keeps the exact stored cover URL, not the normalized one"
    );
    // The leftover distinct-issue budget clamps the chosen count below the cap.
    let clamped = select_fallback_issues(candidates, &covers, &scene_cover_urls, 2);
    let clamped_ids: Vec<i64> = clamped.iter().map(|issue| issue.issue_id).collect();
    assert_eq!(
        clamped_ids,
        vec![2, 4],
        "a binding budget stops the fallback early: {clamped:?}"
    );
}
