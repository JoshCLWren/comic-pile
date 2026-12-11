#![allow(clippy::unwrap_used, clippy::expect_used)]
//! PostgreSQL-backed HTTP regressions for `GET /api/v2/creators/showcase`
//! (#6513): authentication, the 4x6 / 24-distinct-issue bound with dedupe,
//! average/count parity with the creator summaries endpoint, and second-reader
//! isolation. Scene semantics (cover dedupe, all-unrated fallback, partial
//! coverage, insufficient sample, ties) live in
//! `creators_showcase_scenes_http.rs`; the shared session, request and
//! row-seeding harness lives in `creators_showcase_support`. Requires
//! `RUST_ROLL_TEST_DATABASE_URL` and hard-fails without it.

#[allow(dead_code)]
mod creators_showcase_support;

use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use creators_showcase_support::*;
use serde_json::Value;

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
async fn showcase_is_bounded_to_4x6_and_deduplicated() {
    let (state, token, csrf, user_id, _guard) = setup_user("showcase-bound").await;
    let conn = state.pool.get().await.unwrap();
    // Five reliable creators (five-plus headline ratings each) with seven
    // rated issues apiece: only four scenes survive, each capped at six
    // covers, and the 24-distinct-issue cap leaves no room for the fallback.
    for creator_id in [100i64, 200, 300, 400, 500] {
        let rating = if creator_id == 100 { 5.0 } else { 4.0 };
        seed_rated_series(
            &conn,
            user_id,
            &format!("Bound Series {creator_id}"),
            creator_id,
            &format!("Bound Writer {creator_id}"),
            &[rating; 7],
        )
        .await;
    }

    let (status, body) = send(&state, get("/api/v2/creators/showcase", &token, &csrf)).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");

    let scenes = body["scenes"].as_array().expect("scenes array");
    assert_eq!(scenes.len(), 4, "at most 4 scenes: {scenes:?}");

    let mut total_issues = 0usize;
    let mut seen_ids: Vec<Value> = Vec::new();
    let mut seen_covers: Vec<String> = Vec::new();
    for scene in scenes {
        let issues = scene["issues"].as_array().expect("issues array");
        assert!(issues.len() <= 6, "at most 6 issues per scene: {scene:?}");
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
    assert!(
        total_issues <= 24,
        "at most 24 distinct scene issues: {total_issues}"
    );
    assert!(
        seen_ids.len() <= 24,
        "at most 24 distinct issues overall: {}",
        seen_ids.len()
    );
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
        "creator 300 is below the reliability threshold: {scenes:?}"
    );

    // Creators 100 and 200 tie at average 4.5; the deterministic tie-break is
    // the stable creator key (100 < 200).
    let top = &scenes[0];
    assert_eq!(top["canonical_creator_key"], "creator:100");
    assert_eq!(top["average_rating"], 4.5);
    assert_eq!(top["ratings_count"], 6);
    // Ranked scenes exclude unrated issues and rank by personal rating desc,
    // ties by issue id; every ranked issue carries its rating field.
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
    // creators (never recomputed from the sampled covers).
    for (key, expected_count) in [("creator:100", 6i64), ("creator:200", 5)] {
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
