#![allow(clippy::unwrap_used, clippy::expect_used)]
//! PostgreSQL-backed HTTP regressions for `GET /api/v2/creators/showcase`
//! (#6513, extended to 2x64/128 by #7224): authentication, the per-page
//! two-scene bound with dedupe and second-reader isolation, ranked membership
//! with full-population average/count, the six-issue fallback cap, and
//! average/count parity with the creator summaries endpoint. Scene semantics
//! (cover dedupe, all-unrated fallback, partial coverage, insufficient sample,
//! ties) live in `creators_showcase_scenes_http.rs`; capacity tiers live in
//! `creators_showcase_capacity_http.rs`; the shared session, request and
//! row-seeding harness lives in `creators_showcase_support`. Requires
//! `RUST_ROLL_TEST_DATABASE_URL` and hard-fails without it.

#[allow(dead_code)]
mod creators_showcase_support;

use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use creators_showcase_support::*;
use serde_json::{json, Value};

#[tokio::test]
async fn showcase_requires_authentication() {
    let (state, _token, _csrf, _user_id, _guard) = setup_user("showcase-auth").await;
    let (status, _body) = send(
        &state,
        Request::builder()
            .method("GET")
            .uri("/api/v2/creators/showcase")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn showcase_is_bounded_to_two_scenes_and_deduplicated() {
    let (state, token, csrf, user_id, _guard) = setup_user("showcase-bound").await;
    let (token_b, csrf_b, _user_b) = register_extra_user(&state, "showcase-bound-b").await;
    let conn = state.pool.get().await.unwrap();
    // Five reliable creators (five-plus headline ratings each) with nine
    // rated issues apiece: only two scenes survive on a page, the fallback
    // stays within its six-issue and overall 128-distinct-issue budget.
    for creator_id in [100i64, 200, 300, 400, 500] {
        let rating = if creator_id == 100 { 5.0 } else { 4.0 };
        seed_rated_series(
            &conn,
            user_id,
            &format!("Bound Series {creator_id}"),
            creator_id,
            &format!("Bound Writer {creator_id}"),
            &[rating; 9],
        )
        .await;
    }

    let (status, body) = send(&state, get("/api/v2/creators/showcase", &token, &csrf)).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");

    let scenes = body["scenes"].as_array().expect("scenes array");
    assert_eq!(scenes.len(), 2, "at most 2 scenes per page: {scenes:?}");
    assert!(
        body["next_page_token"].is_string(),
        "more eligible creators remain for the next page: {body:?}"
    );

    let mut total_issues = 0usize;
    let mut seen_ids: Vec<Value> = Vec::new();
    let mut seen_covers: Vec<String> = Vec::new();
    for scene in scenes {
        let issues = scene["issues"].as_array().expect("issues array");
        assert_eq!(
            issues.len(),
            9,
            "all nine eligible issues fit within the 64-cover cap: {scene:?}"
        );
        collect_issues(
            &scene["issues"],
            &body,
            true,
            &mut total_issues,
            &mut seen_ids,
            &mut seen_covers,
        );
    }
    collect_issues(
        &body["fallback"]["issues"],
        &body,
        false,
        &mut total_issues,
        &mut seen_ids,
        &mut seen_covers,
    );
    assert_eq!(
        total_issues, 18,
        "2 scenes x 9 covers = 18 ranked references: {total_issues}"
    );
    let fallback_len = body["fallback"]["issues"]
        .as_array()
        .expect("fallback issues array")
        .len();
    assert!(fallback_len <= 6, "fallback stays capped: {body:?}");
    assert!(
        seen_ids.len() <= 128,
        "at most 128 distinct issues overall: {}",
        seen_ids.len()
    );

    // A second reader never sees any of the first reader's issues.
    let (status_b, body_b) =
        send(&state, get("/api/v2/creators/showcase", &token_b, &csrf_b)).await;
    assert_eq!(status_b, StatusCode::OK, "{body_b:?}");
    assert_eq!(
        body_b["scenes"].as_array().expect("scenes array").len(),
        0,
        "second reader's scenes must be empty: {body_b:?}"
    );
    assert_eq!(
        body_b["fallback"]["issues"]
            .as_array()
            .expect("fallback issues array")
            .len(),
        0,
        "second reader's fallback must be empty: {body_b:?}"
    );
}

/// #7224 acceptance: one creator with ten eligible issues returns all ten in
/// rating-descending order (under the 64-cover cap), while the scene's
/// average/count still describe the full rated population, not the displayed
/// covers.
#[tokio::test]
async fn showcase_returns_all_ten_with_full_population_stats() {
    let (state, token, csrf, user_id, _guard) = setup_user("showcase-top8").await;
    let conn = state.pool.get().await.unwrap();
    // Ten eligible rated headline issues for creator 100; the population mean
    // is 3.6 while the displayed highest-rated sample would be higher.
    seed_rated_series(
        &conn,
        user_id,
        "Top8 Series",
        100,
        "Top8 Writer",
        &[5.0, 5.0, 4.0, 4.0, 4.0, 4.0, 3.0, 3.0, 2.0, 2.0],
    )
    .await;

    let (status, body) = send(&state, get("/api/v2/creators/showcase", &token, &csrf)).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");

    let scenes = body["scenes"].as_array().expect("scenes array");
    assert_eq!(scenes.len(), 1, "one reliable creator: {scenes:?}");
    let scene = &scenes[0];
    assert_eq!(scene["canonical_creator_key"], "creator:100");
    assert_eq!(
        scene["ratings_count"], 10,
        "count covers the full rated population, not the covers: {scene:?}"
    );
    assert_eq!(
        scene["average_rating"], 3.6,
        "average covers the full rated population, not the covers: {scene:?}"
    );

    let issues = scene["issues"].as_array().expect("issues array");
    assert_eq!(
        issues.len(),
        10,
        "all ten fit within the 64-cover cap: {scene:?}"
    );
    let ratings: Vec<f64> = issues
        .iter()
        .map(|issue| issue["effective_rating"].as_f64().unwrap())
        .collect();
    assert_eq!(
        ratings,
        vec![5.0, 5.0, 4.0, 4.0, 4.0, 4.0, 3.0, 3.0, 2.0, 2.0],
        "rating desc ranking: {scene:?}"
    );
    let top_two: Vec<f64> = issues[..2]
        .iter()
        .map(|issue| issue["effective_rating"].as_f64().unwrap())
        .collect();
    assert_eq!(
        top_two,
        vec![5.0, 5.0],
        "rating ties stay deterministic per same seed: {top_two:?}"
    );

    // Parity with the creator summaries endpoint for the same creator.
    let (status, summaries) = send(
        &state,
        get("/api/v2/creators/summaries?keys=creator:100", &token, &csrf),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{summaries:?}");
    let summary = &summaries["summaries"]["creator:100"];
    assert_eq!(summary["ratings_count"], 10, "{summary:?}");
    assert_eq!(
        scene["average_rating"], summary["average_rating"],
        "{summary:?}"
    );
    assert_eq!(
        scene["ratings_count"], summary["ratings_count"],
        "{summary:?}"
    );
}

/// #6687 acceptance: the unranked mixed fallback keeps its original
/// six-issue cap even when more attributed issues exist.
#[tokio::test]
async fn showcase_fallback_stays_capped_at_six() {
    let (state, token, csrf, user_id, _guard) = setup_user("showcase-fallback6").await;
    let conn = state.pool.get().await.unwrap();
    // All-unrated library: ten attributed issues, so no ranked scene exists.
    let thread_id = thread(&conn, user_id, "Fallback Series", None).await;
    for index in 1..=10i32 {
        let issue_id = issue(&conn, thread_id, &index.to_string(), index, "read").await;
        credit_identity(
            &conn,
            issue_id,
            &format!("cv-fb-{index}"),
            json!([writer(300, "Fallback Writer")]),
        )
        .await;
    }

    let (status, body) = send(&state, get("/api/v2/creators/showcase", &token, &csrf)).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(
        body["scenes"].as_array().expect("scenes array").len(),
        0,
        "no ranked scenes for an all-unrated library: {body:?}"
    );
    let fallback = body["fallback"]["issues"]
        .as_array()
        .expect("fallback issues array");
    assert_eq!(
        fallback.len(),
        6,
        "the fallback stays capped at six issues: {fallback:?}"
    );
    for issue in fallback {
        assert!(
            !issue
                .as_object()
                .expect("fallback issue object")
                .contains_key("effective_rating"),
            "unrated fallback issue must not carry a rating field: {issue:?}"
        );
    }
}

/// Fold one issue list into the response-wide dedupe/bound accumulators.
fn collect_issues(
    issues: &Value,
    body: &Value,
    scene_issues: bool,
    total_issues: &mut usize,
    seen_ids: &mut Vec<Value>,
    seen_covers: &mut Vec<String>,
) {
    for issue in issues.as_array().expect("issues array") {
        if scene_issues {
            *total_issues += 1;
        }
        let id = issue["issue_id"].clone();
        assert!(
            !seen_ids.contains(&id),
            "duplicate issue id across the response: {id} in {body:?}"
        );
        seen_ids.push(id);
        if let Some(cover) = issue["cover_url"].as_str() {
            if !cover.is_empty() {
                assert!(
                    !seen_covers.contains(&cover.to_owned()),
                    "duplicate cover URL across the response: {cover} in {body:?}"
                );
                seen_covers.push(cover.to_owned());
            }
        }
    }
}

#[tokio::test]
async fn showcase_averages_match_summary_endpoint() {
    let (state, token, csrf, user_id, _guard) = setup_user("showcase-avg").await;
    let conn = state.pool.get().await.unwrap();
    seed_showcase(&conn, user_id).await;

    let (status, showcase) = send(&state, get("/api/v2/creators/showcase", &token, &csrf)).await;
    assert_eq!(status, StatusCode::OK, "{showcase:?}");
    let scenes = showcase["scenes"].as_array().expect("scenes array");
    assert_eq!(
        scenes.len(),
        2,
        "creator 300 has no rated issue and never exhibits (#7223): {scenes:?}"
    );

    // Creators 100 and 200 tie at average 4.5; scene order is a seeded
    // shuffle (#6867), so look creator 100 up by key.
    let top = scene_for(&showcase, "creator:100");
    assert_eq!(top["average_rating"], 4.5);
    assert_eq!(top["ratings_count"], 6);
    // Ranked scenes exclude unrated issues and rank by personal rating desc,
    // ties in seeded order; every ranked issue carries its rating field.
    let top_ratings: Vec<f64> = top["issues"]
        .as_array()
        .expect("issues array")
        .iter()
        .map(|issue| {
            assert!(
                issue.get("effective_rating").is_some(),
                "ranked issues always carry a rating field: {issue:?}"
            );
            issue["effective_rating"].as_f64().unwrap()
        })
        .collect();
    assert_eq!(top_ratings, vec![5.0, 5.0, 4.5, 4.5, 4.0, 4.0], "{top:?}");

    // Averages and counts equal the creator summary endpoint's for the same
    // creators (never recomputed from the sampled covers). Both creators
    // carry headline-only writer credits, so the exhibition population and
    // the canonical headline population coincide.
    for (key, expected_count) in [("creator:100", 6i64), ("creator:200", 6)] {
        let (status, summaries) = send(
            &state,
            get(
                &format!("/api/v2/creators/summaries?keys={key}"),
                &token,
                &csrf,
            ),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{summaries:?}");
        let summary = &summaries["summaries"][key];
        assert_eq!(summary["ratings_count"], expected_count, "{key}");
        let scene = scenes
            .iter()
            .find(|scene| scene["canonical_creator_key"] == *key)
            .expect("scene for key");
        assert_eq!(scene["average_rating"], summary["average_rating"], "{key}");
        assert_eq!(scene["ratings_count"], summary["ratings_count"], "{key}");
    }
}

#[tokio::test]
async fn showcase_second_reader_library_never_appears() {
    let (state, token_a, csrf_a, user_a, _guard) = setup_user("showcase-iso-a").await;
    let (token_b, csrf_b, _user_b) = register_extra_user(&state, "showcase-iso-b").await;
    let conn = state.pool.get().await.unwrap();
    seed_showcase(&conn, user_a).await;

    // Reader B has no library at all: no scenes and no fallback issues.
    let (status, body_b) = send(&state, get("/api/v2/creators/showcase", &token_b, &csrf_b)).await;
    assert_eq!(status, StatusCode::OK, "{body_b:?}");
    assert_eq!(
        body_b["scenes"].as_array().expect("scenes array").len(),
        0,
        "B's scenes must be empty: {body_b:?}"
    );
    assert_eq!(
        body_b["fallback"]["issues"]
            .as_array()
            .expect("fallback issues")
            .len(),
        0,
        "B's fallback must be empty: {body_b:?}"
    );

    // Reader A sees their own library: two reliable ranked scenes plus the
    // unrated Series C issue in the mixed fallback.
    let (status, body_a) = send(&state, get("/api/v2/creators/showcase", &token_a, &csrf_a)).await;
    assert_eq!(status, StatusCode::OK, "{body_a:?}");
    let scenes_a = body_a["scenes"].as_array().expect("scenes array");
    assert_eq!(scenes_a.len(), 2, "A's scenes: {scenes_a:?}");
    let fallback_a = body_a["fallback"]["issues"]
        .as_array()
        .expect("fallback issues");
    assert_eq!(fallback_a.len(), 1, "A's fallback: {fallback_a:?}");
}
