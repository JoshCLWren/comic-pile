#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Capacity and large-sample acceptance regressions for
//! `GET /api/v2/creators/showcase` (#7224): 6/15/64/80+ sample tiers with
//! 64-cover cap and rating-descending ranking, six covered of 56 rated issues
//! keeping full-population statistics, and exclusion of uncredited, unrated,
//! missing, duplicate and alias art with shared credits and reader isolation.
//! Requires `RUST_ROLL_TEST_DATABASE_URL` and hard-fails without it.

#[allow(dead_code)]
mod creators_showcase_support;

use axum::http::StatusCode;
use creators_showcase_support::*;
use serde_json::{json, Value};
use std::collections::HashSet;

fn response_issue_ids(body: &Value) -> HashSet<i64> {
    body["scenes"]
        .as_array()
        .expect("scenes array")
        .iter()
        .flat_map(issue_ids)
        .chain(
            body["fallback"]["issues"]
                .as_array()
                .expect("fallback issues")
                .iter()
                .map(|issue| issue["issue_id"].as_i64().unwrap()),
        )
        .collect()
}

fn all_scenes(pages: &[Value]) -> Vec<&Value> {
    pages
        .iter()
        .flat_map(|page| page["scenes"].as_array().expect("scenes array"))
        .collect()
}

#[tokio::test]
async fn showcase_large_sample_tiers_cap_at_sixty_four_per_scene() {
    let (state, token, csrf, user_id, _guard) = setup_user("showcase-capacity").await;
    let conn = state.pool.get().await.unwrap();
    // Seed 5's creator shuffle puts 603 and 600 on page one: the two
    // sixty-four-cover scenes fill the full 128-distinct-issue budget there.
    for (creator_id, title, ratings) in [
        (600i64, "Cap SixtyFour", vec![4.0; 64]),
        (601, "Cap Fifteen", vec![4.0; 15]),
        (602, "Cap Six", vec![4.0; 6]),
        (603, "Cap Eighty", [vec![5.0; 70], vec![4.0; 10]].concat()),
    ] {
        seed_rated_series(
            &conn,
            user_id,
            title,
            creator_id,
            &format!("{title} Writer"),
            &ratings,
        )
        .await;
    }
    // Note: each page's fallback is the leftover budget for that page, and its
    // candidates are every attributed issue not shown in that page's scenes —
    // so the full-budget page has candidates (the other page's scenes' issues)
    // waiting yet must return none.
    let pages = showcase_pages(&state, &token, &csrf, 5).await;
    assert_eq!(
        pages.len(),
        2,
        "four creators at two scenes a page: {pages:?}"
    );
    let mut saw_full_budget = false;
    for page in &pages {
        let scenes = page["scenes"].as_array().expect("scenes array");
        assert!(scenes.len() <= 2, "at most two scenes per page: {page:?}");
        let mut scene_ids: HashSet<i64> = HashSet::new();
        let mut scene_refs = 0usize;
        for scene in scenes {
            let issues = scene["issues"].as_array().expect("issues array");
            assert!(issues.len() <= 64, "at most 64 covers per scene: {scene:?}");
            scene_refs += issues.len();
            let ids = issue_ids(scene);
            let unique: HashSet<i64> = ids.iter().copied().collect();
            assert_eq!(
                unique.len(),
                ids.len(),
                "one scene repeats an issue: {scene:?}"
            );
            scene_ids.extend(ids);
            let ratings: Vec<f64> = issues
                .iter()
                .map(|issue| issue["effective_rating"].as_f64().unwrap())
                .collect();
            assert!(
                ratings.windows(2).all(|pair| pair[0] >= pair[1]),
                "ratings descend within the scene: {scene:?}"
            );
        }
        assert!(scene_refs <= 128, "at most 2x64 scene references: {page:?}");
        let fallback = page["fallback"]["issues"]
            .as_array()
            .expect("fallback issues");
        assert!(fallback.len() <= 6, "fallback keeps its six cap: {page:?}");
        let mut distinct = scene_ids.clone();
        for issue in fallback {
            assert!(
                distinct.insert(issue["issue_id"].as_i64().unwrap()),
                "fallback repeats a scene issue or itself: {page:?}"
            );
        }
        assert!(
            distinct.len() <= 128,
            "overall distinct-issue budget stays 128: {page:?}"
        );
        if scene_ids.len() == 128 {
            saw_full_budget = true;
            assert!(
                fallback.is_empty(),
                "a full 128-issue scene budget leaves no room even with fallback \
                 candidates waiting: {page:?}"
            );
        } else {
            // The other page has leftover budget for a full six-issue fallback
            // from the issues the other page's scenes do not show.
            assert_eq!(scene_ids.len(), 21, "six-plus-fifteen scene page: {page:?}");
            assert_eq!(
                fallback.len(),
                6,
                "the non-full page admits the six-issue fallback: {page:?}"
            );
        }
    }
    assert!(
        saw_full_budget,
        "seed 5 must reach a page whose scenes fill the 128-issue budget: {pages:?}"
    );

    let scenes = all_scenes(&pages);
    let mut keys: Vec<String> = scenes
        .iter()
        .map(|scene| scene["canonical_creator_key"].as_str().unwrap().to_owned())
        .collect();
    keys.sort();
    assert_eq!(
        keys,
        ["creator:600", "creator:601", "creator:602", "creator:603"],
        "every eligible creator exhibits once: {pages:?}"
    );
    for (key, expected_shown, expected_count) in [
        ("creator:600", 64usize, 64i64),
        ("creator:601", 15, 15),
        ("creator:602", 6, 6),
        ("creator:603", 64, 80),
    ] {
        let scene = scenes
            .iter()
            .find(|scene| scene["canonical_creator_key"] == key)
            .unwrap();
        let issues = scene["issues"].as_array().expect("issues array");
        assert_eq!(issues.len(), expected_shown, "{key}: {scene:?}");
        assert_eq!(scene["ratings_count"], expected_count, "{key}: {scene:?}");
        let ids: HashSet<i64> = issue_ids(scene).into_iter().collect();
        assert_eq!(
            ids.len(),
            expected_shown,
            "{key} repeats an issue: {scene:?}"
        );
        let covers: HashSet<&str> = issues
            .iter()
            .map(|issue| issue["cover_url"].as_str().expect("usable cover"))
            .collect();
        assert_eq!(
            covers.len(),
            expected_shown,
            "{key} repeats a cover: {scene:?}"
        );
        if key == "creator:603" {
            assert!(
                issues.iter().all(|issue| issue["effective_rating"] == 5.0),
                "the 64 cap cuts lower-rated issues, never higher-rated ones: {scene:?}"
            );
        }
    }
}

#[tokio::test]
async fn showcase_six_covered_of_fifty_six_reports_full_population_stats() {
    let (state, token, csrf, user_id, _guard) = setup_user("showcase-six56").await;
    let conn = state.pool.get().await.unwrap();
    let issues: Vec<SeedIssue> = (1..=56i64)
        .map(|number| SeedIssue {
            number: number.to_string(),
            credits: json!([writer(700, "FiftySix Writer")]),
            cover: (number > 50).then(|| fixture_cover_url(&format!("six56-{number}.jpg"))),
            rating: Some(if number <= 50 { 5.0 } else { 3.0 }),
        })
        .collect();
    let seeded = seed_thread_issues(&conn, user_id, "FiftySix Series", &issues).await;

    let (status, body) = send(
        &state,
        get("/api/v2/creators/showcase?seed=9", &token, &csrf),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let scene = scene_for(&body, "creator:700");
    assert_eq!(scene["ratings_count"], 56, "{scene:?}");
    assert_eq!(scene["average_rating"], 4.79, "{scene:?}");
    let shown = issue_ids(scene);
    assert_eq!(shown.len(), 6, "six covered issues out of 56: {scene:?}");
    let expected: HashSet<i64> = seeded[50..].iter().copied().collect();
    let shown_set: HashSet<i64> = shown.iter().copied().collect();
    assert_eq!(
        shown_set, expected,
        "only the six covered issues display: {scene:?}"
    );
    for issue in scene["issues"].as_array().expect("issues array") {
        assert_eq!(issue["effective_rating"], 3.0, "{issue:?}");
        assert!(issue["cover_url"].as_str().is_some(), "{issue:?}");
    }
}

#[tokio::test]
async fn showcase_named_scenes_exclude_uncredited_unrated_and_bad_or_alias_art() {
    let (state, token_a, csrf_a, user_a, _guard) = setup_user("showcase-contam-a").await;
    let (token_b, csrf_b, user_b) = register_extra_user(&state, "showcase-contam-b").await;
    let conn = state.pool.get().await.unwrap();

    let mut issues: Vec<SeedIssue> = Vec::new();
    let shared_credits = json!([writer(100, "Contam Writer"), writer(200, "Shared Writer"),]);
    for number in 1..=6 {
        issues.push(SeedIssue {
            number: number.to_string(),
            credits: shared_credits.clone(),
            cover: Some(fixture_cover_url(&format!("clean-{number}.jpg"))),
            rating: Some(4.0),
        });
    }
    for _ in 0..2 {
        issues.push(SeedIssue {
            number: (issues.len() + 1).to_string(),
            credits: json!([writer(100, "Contam Writer")]),
            cover: Some("https://img/dup.jpg".to_string()),
            rating: Some(4.8),
        });
    }
    for cover in [
        "https://comicvine.gamespot.com/a/uploads/scale_medium/1/2/alias.jpg",
        "https://comicvine.gamespot.com/a/uploads/original/1/2/alias.jpg",
    ] {
        issues.push(SeedIssue {
            number: (issues.len() + 1).to_string(),
            credits: json!([writer(100, "Contam Writer")]),
            cover: Some(cover.to_string()),
            rating: Some(4.7),
        });
    }
    issues.push(SeedIssue {
        number: (issues.len() + 1).to_string(),
        credits: json!([writer(100, "Contam Writer")]),
        cover: None,
        rating: Some(5.0),
    });
    issues.push(SeedIssue {
        number: (issues.len() + 1).to_string(),
        credits: json!([writer(100, "Contam Writer")]),
        cover: Some("   ".to_string()),
        rating: Some(5.0),
    });
    issues.push(SeedIssue {
        number: (issues.len() + 1).to_string(),
        credits: json!([writer(100, "Contam Writer")]),
        cover: Some("https://img/unrated.jpg".to_string()),
        rating: None,
    });
    issues.push(SeedIssue {
        number: (issues.len() + 1).to_string(),
        credits: json!([]),
        cover: Some("https://img/uncredited.jpg".to_string()),
        rating: Some(5.5),
    });
    let seeded_a = seed_thread_issues(&conn, user_a, "Contam Series", &issues).await;
    assert_eq!(seeded_a.len(), 14);

    let reader_b_issues: Vec<SeedIssue> = (1..=6)
        .map(|number| SeedIssue {
            number: number.to_string(),
            credits: json!([writer(100, "Reader B Writer")]),
            cover: Some(fixture_cover_url(&format!("reader-b-{number}.jpg"))),
            rating: Some(5.0),
        })
        .collect();
    let seeded_b = seed_thread_issues(&conn, user_b, "Reader B Series", &reader_b_issues).await;

    let (status_b, body_b) =
        send(&state, get("/api/v2/creators/showcase", &token_b, &csrf_b)).await;
    assert_eq!(status_b, StatusCode::OK, "{body_b:?}");
    let scene_b = scene_for(&body_b, "creator:100");
    let ids_b = issue_ids(scene_b);
    assert_eq!(
        ids_b.len(),
        6,
        "reader B sees only their own six: {scene_b:?}"
    );
    let expected_b: HashSet<i64> = seeded_b.iter().copied().collect();
    assert_eq!(
        ids_b.iter().copied().collect::<HashSet<_>>(),
        expected_b,
        "reader B never sees reader A's issues: {scene_b:?}"
    );
    assert_eq!(scene_b["ratings_count"], 6);
    assert_eq!(scene_b["average_rating"], 5.0);

    let (status_a, body_a) =
        send(&state, get("/api/v2/creators/showcase", &token_a, &csrf_a)).await;
    assert_eq!(status_a, StatusCode::OK, "{body_a:?}");
    assert_eq!(
        sorted_scene_keys(&body_a),
        ["creator:100", "creator:200"],
        "both readers of the shared credits exhibit: {body_a:?}"
    );
    let scene_a = scene_for(&body_a, "creator:100");
    assert_eq!(scene_a["ratings_count"], 12, "{scene_a:?}");
    assert_eq!(scene_a["average_rating"], 4.42, "{scene_a:?}");
    assert_eq!(scene_a["credited_roles"], json!(["writer"]));
    let issues_a = scene_a["issues"].as_array().expect("issues array");
    assert_eq!(
        issues_a.len(),
        8,
        "six clean + one duplicate + one alias: {scene_a:?}"
    );
    let ratings_a: Vec<f64> = issues_a
        .iter()
        .map(|issue| issue["effective_rating"].as_f64().unwrap())
        .collect();
    assert_eq!(
        ratings_a,
        vec![4.8, 4.7, 4.0, 4.0, 4.0, 4.0, 4.0, 4.0],
        "missing-art top ratings never displace usable lower-rated art: {scene_a:?}"
    );
    let ids_a = issue_ids(scene_a);
    let shared_set: HashSet<i64> = seeded_a[..6].iter().copied().collect();
    assert!(
        shared_set.iter().all(|id| ids_a.contains(id)),
        "shared credited issues appear in creator 100's scene: {ids_a:?}"
    );
    assert!(
        ids_a
            .iter()
            .filter(|id| seeded_a[6..8].contains(id))
            .count()
            == 1,
        "one of the duplicate-cover issues collapses: {scene_a:?}"
    );
    assert!(
        ids_a
            .iter()
            .filter(|id| seeded_a[8..10].contains(id))
            .count()
            == 1,
        "one of the two Comic Vine size aliases collapses: {scene_a:?}"
    );
    for forbidden in &seeded_a[10..] {
        assert!(
            !ids_a.contains(forbidden),
            "missing, blank, unrated or uncredited issue contaminated the scene: {scene_a:?}"
        );
    }
    let covers_a: HashSet<&str> = issues_a
        .iter()
        .map(|issue| issue["cover_url"].as_str().expect("usable cover"))
        .collect();
    assert_eq!(
        covers_a.len(),
        8,
        "covers stay distinct within the scene: {scene_a:?}"
    );

    let scene_shared = scene_for(&body_a, "creator:200");
    let shared_ids: HashSet<i64> = issue_ids(scene_shared).into_iter().collect();
    assert_eq!(
        shared_ids, shared_set,
        "creator 200 keeps the shared issues and none of creator 100's noise: {scene_shared:?}"
    );
    assert_eq!(scene_shared["ratings_count"], 6);
    assert_eq!(scene_shared["average_rating"], 4.0);

    let reader_b_ids = response_issue_ids(&body_b);
    let reader_a_ids = response_issue_ids(&body_a);
    assert!(
        reader_a_ids.is_disjoint(&reader_b_ids),
        "the two readers' showcase libraries never mix: A={reader_a_ids:?} B={reader_b_ids:?}"
    );
}
