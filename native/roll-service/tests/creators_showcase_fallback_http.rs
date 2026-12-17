#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Fallback regressions for `GET /api/v2/creators/showcase` (#7223, #7224):
//! the six-issue fallback may only use the distinct-issue budget the ranked
//! scenes leave over, and its cover exclusion/dedupe compares normalized
//! display URLs while the wire keeps exact stored URLs. Requires
//! `RUST_ROLL_TEST_DATABASE_URL` and hard-fails without it.

#[allow(dead_code)]
mod creators_showcase_support;

use axum::http::StatusCode;
use creators_showcase_support::*;
use serde_json::json;
use std::collections::HashSet;

#[tokio::test]
async fn showcase_fallback_budget_clamps_below_six_when_scenes_fill_125_distinct_issues() {
    let (state, token, csrf, user_id, _guard) = setup_user("showcase-midbudget").await;
    let conn = state.pool.get().await.unwrap();

    // Creator 700: 64 rated issues, three of them shared with creator 701.
    // Creator 701: those three plus 61 of its own = two full 64-cover scenes
    // whose distinct-issue union is 64 + 61 = 125.
    let shared = [1usize, 2, 3];
    let issues_700: Vec<SeedIssue> = (1..=64usize)
        .map(|number| SeedIssue {
            number: number.to_string(),
            credits: if shared.contains(&number) {
                json!([writer(700, "Mid 700"), writer(701, "Mid 701")])
            } else {
                json!([writer(700, "Mid 700")])
            },
            cover: Some(fixture_cover_url(&format!("mid-700-{number}.jpg"))),
            rating: Some(4.0),
        })
        .collect();
    seed_thread_issues(&conn, user_id, "Mid 700 Series", &issues_700).await;
    let issues_701: Vec<SeedIssue> = (65..=125usize)
        .map(|number| SeedIssue {
            number: number.to_string(),
            credits: json!([writer(701, "Mid 701")]),
            cover: Some(fixture_cover_url(&format!("mid-701-{number}.jpg"))),
            rating: Some(4.0),
        })
        .collect();
    seed_thread_issues(&conn, user_id, "Mid 701 Series", &issues_701).await;

    // Six unrated attributed issues outside both scenes: more candidates than
    // the leftover budget of three, so the clamp genuinely binds.
    let fallback_candidates: Vec<SeedIssue> = (1..=6usize)
        .map(|number| SeedIssue {
            number: number.to_string(),
            credits: json!([writer(702, "Mid Fallback")]),
            cover: Some(fixture_cover_url(&format!("mid-fallback-{number}.jpg"))),
            rating: None,
        })
        .collect();
    let fallback_candidate_ids: HashSet<i64> =
        seed_thread_issues(&conn, user_id, "Mid Fallback Series", &fallback_candidates)
            .await
            .into_iter()
            .collect();
    assert_eq!(fallback_candidate_ids.len(), 6);

    let (status, body) = send(
        &state,
        get("/api/v2/creators/showcase?seed=5", &token, &csrf),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let scenes = body["scenes"].as_array().expect("scenes array");
    assert_eq!(scenes.len(), 2, "both creators on one page: {body:?}");
    let mut scene_ids: HashSet<i64> = HashSet::new();
    for scene in scenes {
        let ids = issue_ids(scene);
        assert_eq!(ids.len(), 64, "full sixty-four-cover scene: {scene:?}");
        scene_ids.extend(ids.iter().copied());
    }
    assert_eq!(
        scene_ids.len(),
        125,
        "two sixty-four-cover scenes share three issues: {body:?}"
    );

    let fallback = body["fallback"]["issues"]
        .as_array()
        .expect("fallback issues array");
    assert_eq!(
        fallback.len(),
        3,
        "leftover budget of 128 - 125 = 3 clamps the six-issue fallback: {body:?}"
    );
    let fallback_ids: HashSet<i64> = fallback
        .iter()
        .map(|issue| issue["issue_id"].as_i64().unwrap())
        .collect();
    assert_eq!(
        fallback_ids.len(),
        3,
        "fallback issues stay distinct: {body:?}"
    );
    assert!(
        fallback_ids.is_subset(&fallback_candidate_ids),
        "only unshown candidates enter the fallback: {body:?}"
    );
    let mut distinct = scene_ids.clone();
    distinct.extend(fallback_ids.iter().copied());
    assert_eq!(
        distinct.len(),
        128,
        "scenes plus fallback fill exactly the 128 distinct-issue budget: {body:?}"
    );
    let fallback_covers: HashSet<&str> = fallback
        .iter()
        .map(|issue| issue["cover_url"].as_str().expect("usable cover"))
        .collect();
    assert_eq!(
        fallback_covers.len(),
        3,
        "fallback covers stay distinct: {body:?}"
    );
    assert!(distinct.len() <= 128);
    assert!(
        fallback.len() < 6,
        "the clamp binds below the six-issue fallback cap: {body:?}"
    );
}

/// #7223/#7224: fallback cover exclusion and dedupe compare normalized display
/// URLs, like ranked scenes. A fallback issue storing a different Comic Vine
/// size alias of a ranked scene's asset is excluded, two fallback aliases of one
/// asset collapse to one, and the surviving wire value keeps its exact stored
/// URL rather than the normalized display URL.
#[tokio::test]
async fn showcase_fallback_excludes_and_dedupes_covers_by_normalized_display_url() {
    let (state, token, csrf, user_id, _guard) = setup_user("showcase-alias").await;
    let conn = state.pool.get().await.unwrap();

    // A non-display rendition: exclusion only matches if both the scene set and
    // the fallback candidate are normalized before comparing.
    let scene_cover = "https://comicvine.gamespot.com/a/uploads/scale_large/1/2/scene-asset.jpg";
    let scene_issues: Vec<SeedIssue> = (1..=6)
        .map(|number| SeedIssue {
            number: number.to_string(),
            credits: json!([writer(100, "Alias Scene Writer")]),
            cover: Some(if number == 6 {
                scene_cover.to_string()
            } else {
                fixture_cover_url(&format!("alias-scene-{number}.jpg"))
            }),
            rating: Some(4.0),
        })
        .collect();
    seed_thread_issues(&conn, user_id, "Alias Scene Series", &scene_issues).await;

    let fallback_original =
        "https://comicvine.gamespot.com/a/uploads/original/9/8/fallback-asset.jpg";
    let fallback_medium =
        "https://comicvine.gamespot.com/a/uploads/scale_medium/9/8/fallback-asset.jpg";
    let fallback_covers = [
        // Size alias of the ranked scene's stored scale_large cover: excluded.
        "https://comicvine.gamespot.com/a/uploads/original/1/2/scene-asset.jpg".to_string(),
        // First alias of a distinct fallback asset: kept with its stored URL.
        fallback_medium.to_string(),
        // Second alias of that fallback asset: deduped against the medium one.
        fallback_original.to_string(),
        // A separate fallback artwork: kept.
        "https://img/fallback-unique.jpg".to_string(),
    ];
    let fallback_issues: Vec<SeedIssue> = fallback_covers
        .iter()
        .enumerate()
        .map(|(index, cover)| SeedIssue {
            number: (index + 1).to_string(),
            credits: json!([writer(300, "Alias Fallback Writer")]),
            cover: Some(cover.clone()),
            rating: None,
        })
        .collect();
    let seeded_fallback =
        seed_thread_issues(&conn, user_id, "Alias Fallback Series", &fallback_issues).await;

    let (status, body) = send(&state, get("/api/v2/creators/showcase", &token, &csrf)).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let scene = scene_for(&body, "creator:100");
    assert_eq!(
        scene["issues"].as_array().expect("issues array").len(),
        6,
        "ranked scene survives: {scene:?}"
    );

    let fallback = body["fallback"]["issues"]
        .as_array()
        .expect("fallback issues array");
    let fallback_ids: Vec<i64> = fallback
        .iter()
        .map(|issue| issue["issue_id"].as_i64().unwrap())
        .collect();
    assert_eq!(
        fallback_ids,
        vec![seeded_fallback[1], seeded_fallback[3]],
        "the scene-alias candidate is excluded and the fallback aliases collapse \
         to one: {fallback:?}"
    );
    assert_eq!(
        fallback[0]["cover_url"], fallback_medium,
        "the fallback wire keeps the exact stored medium alias: {fallback:?}"
    );
    assert_eq!(
        fallback[1]["cover_url"], "https://img/fallback-unique.jpg",
        "the distinct fallback artwork survives: {fallback:?}"
    );
}
