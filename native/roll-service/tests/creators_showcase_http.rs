#![allow(clippy::unwrap_used, clippy::expect_used)]
//! PostgreSQL-backed HTTP regressions for `GET /api/v2/creators/showcase` (#6513):
//! authentication, owner scoping, the 4x6/24 bounding and dedup, and average/count
//! parity with the creator summary endpoint. Requires `RUST_ROLL_TEST_DATABASE_URL`
//! and hard-fails without it.

#[allow(dead_code)]
mod creators_showcase_support;

use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use creators_showcase_support::{
    get, register_extra_user, seed_showcase, send, setup_user,
};
use serde_json::{json, Value};

const SHOWCASE: &str = "/api/v2/creators/showcase";

#[tokio::test]
async fn showcase_requires_authentication() {
    let (state, _token, _csrf, _user_id, _guard) = setup_user("showcase-auth").await;
    let (status, _body) = send(
        &state,
        Request::builder()
            .method("GET")
            .uri(SHOWCASE)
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
    seed_showcase(&conn, user_id).await;

    let (status, body) = send(&state, get(SHOWCASE, &token, &csrf)).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");

    let scenes = body["scenes"].as_array().expect("scenes array");
    assert!(scenes.len() <= 4, "at most 4 scenes: {scenes:?}");

    let mut total_issues = 0;
    let mut seen_ids: Vec<Value> = Vec::new();
    let mut seen_covers: Vec<Value> = Vec::new();
    for scene in scenes {
        let issues = scene["issues"].as_array().expect("issues array");
        assert!(issues.len() <= 6, "at most 6 issues per scene: {issues:?}");
        total_issues += issues.len();
        for issue in issues {
            seen_ids.push(issue["issue_id"].clone());
            if let Some(cover) = issue["cover_url"].as_str() {
                if !cover.is_empty() {
                    seen_covers.push(json!(cover));
                }
            }
        }
    }
    assert!(
        total_issues <= 24,
        "at most 24 distinct issues: {total_issues}"
    );

    // Issues must be deduplicated.
    let mut id_set: Vec<Value> = Vec::new();
    for id in &seen_ids {
        if !id_set.iter().any(|existing| existing == id) {
            id_set.push(id.clone());
        }
    }
    assert_eq!(
        seen_ids.len(),
        id_set.len(),
        "no duplicate issue ids: {seen_ids:?}"
    );

    // Cover URLs must be deduplicated across scenes.
    let mut cover_set: Vec<Value> = Vec::new();
    for cover in &seen_covers {
        if !cover_set.iter().any(|existing| existing == cover) {
            cover_set.push(cover.clone());
        }
    }
    assert_eq!(
        seen_covers.len(),
        cover_set.len(),
        "no duplicate cover urls: {seen_covers:?}"
    );

    // Fallback scene exists.
    let _fallback = body["fallback"].as_object().expect("fallback object");
}

#[tokio::test]
async fn showcase_averages_match_summary_endpoint() {
    let (state, token, csrf, user_id, _guard) = setup_user("showcase-avg").await;
    let conn = state.pool.get().await.unwrap();
    seed_showcase(&conn, user_id).await;

    let (status, showcase) = send(&state, get(SHOWCASE, &token, &csrf)).await;
    assert_eq!(status, StatusCode::OK, "{showcase:?}");
    let scenes = showcase["scenes"].as_array().expect("scenes array");

    // Top scene should be creator 100 (avg 4.5, tie with 200 but key 100 < 200).
    let top = &scenes[0];
    assert_eq!(top["canonical_creator_key"], "creator:100");
    assert_eq!(top["average_rating"], 4.5);
    assert_eq!(top["ratings_count"], 5);

    // Cross-check against the summaries endpoint.
    let (status, summaries) = send(
        &state,
        get("/api/v2/creators/summaries?keys=creator:100", &token, &csrf),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{summaries:?}");
    let summary = &summaries["summaries"]["creator:100"];
    assert_eq!(top["average_rating"], summary["average_rating"]);
    assert_eq!(top["ratings_count"], summary["ratings_count"]);
}

#[tokio::test]
async fn showcase_second_reader_library_never_appears() {
    let (state, token_a, csrf_a, user_a, _guard) = setup_user("showcase-iso-a").await;
    let (token_b, csrf_b, user_b) = register_extra_user(&state, "showcase-iso-b").await;
    let conn = state.pool.get().await.unwrap();
    seed_showcase(&conn, user_a).await;

    // Reader B has no library at all.
    let (status, body_b) = send(&state, get(SHOWCASE, &token_b, &csrf_b)).await;
    assert_eq!(status, StatusCode::OK, "{body_b:?}");
    let scenes_b = body_b["scenes"].as_array().expect("scenes array");
    assert_eq!(scenes_b.len(), 0, "B's scenes must be empty: {scenes_b:?}");

    // Reader A sees their own library.
    let (status, body_a) = send(&state, get(SHOWCASE, &token_a, &csrf_a)).await;
    assert_eq!(status, StatusCode::OK, "{body_a:?}");
    let scenes_a = body_a["scenes"].as_array().expect("scenes array");
    assert!(!scenes_a.is_empty(), "A's scenes must be non-empty");
    let _ = user_b;
}
