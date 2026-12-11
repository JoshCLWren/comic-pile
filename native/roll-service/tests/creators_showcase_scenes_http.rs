#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Scene-semantics regressions for `GET /api/v2/creators/showcase` (#6513):
//! cover-URL dedupe across scenes and the fallback, the all-unrated library
//! (mixed fallback with no rating fields), partial coverage, the
//! five-rated-issue insufficient-sample response, and deterministic ties.
//! The shared session, request and row-seeding harness lives in
//! `creators_showcase_support`. Requires `RUST_ROLL_TEST_DATABASE_URL` and
//! hard-fails without it.

#[allow(dead_code)]
mod creators_showcase_support;

use axum::http::StatusCode;
use creators_showcase_support::*;
use serde_json::{json, Value};

#[tokio::test]
async fn showcase_dedupes_cover_urls_across_scenes_and_fallback() {
    let (state, token, csrf, user_id, _guard) = setup_user("showcase-cover-dedupe").await;
    let conn = state.pool.get().await.unwrap();

    // Creator 100's five rated issues share one cover URL, so its scene keeps
    // only the first cover; creator 200's five rated issues share the same
    // cover, so its scene empties and is dropped.
    seed_cover_series(
        &conn,
        user_id,
        "Cover A",
        100,
        "Cover Writer A",
        &[5.0; 5],
        "https://img/shared.jpg",
    )
    .await;
    seed_cover_series(
        &conn,
        user_id,
        "Cover B",
        200,
        "Cover Writer B",
        &[4.0; 5],
        "https://img/shared.jpg",
    )
    .await;

    // Fallback candidates (unrated): one repeats the scene cover, one unique,
    // one duplicates the unique fallback cover.
    let thread_c = thread(&conn, user_id, "Cover C", None).await;
    let c1 = issue(&conn, thread_c, "1", 1, "read").await;
    let c2 = issue(&conn, thread_c, "2", 2, "read").await;
    let c3 = issue(&conn, thread_c, "3", 3, "read").await;
    credit_identity_with_cover(
        &conn,
        c1,
        "cv-cd3",
        json!([writer(300, "Cover Writer C")]),
        "https://img/shared.jpg",
    )
    .await;
    credit_identity_with_cover(
        &conn,
        c2,
        "cv-cd4",
        json!([writer(300, "Cover Writer C")]),
        "https://img/unique.jpg",
    )
    .await;
    credit_identity_with_cover(
        &conn,
        c3,
        "cv-cd5",
        json!([writer(300, "Cover Writer C")]),
        "https://img/unique.jpg",
    )
    .await;

    let (status, body) = send(&state, get("/api/v2/creators/showcase", &token, &csrf)).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");

    let scenes = body["scenes"].as_array().expect("scenes array");
    let fallback = body["fallback"]["issues"]
        .as_array()
        .expect("fallback issues array");

    // No empty scenes survive cover-URL dedupe; only creator 100's does.
    for scene in scenes {
        let issues = scene["issues"].as_array().expect("issues array");
        assert!(!issues.is_empty(), "scene must not be empty: {scene:?}");
    }
    assert_eq!(
        scenes.len(),
        1,
        "creator 200's scene must be dropped: {scenes:?}"
    );
    assert_eq!(scenes[0]["canonical_creator_key"], "creator:100");

    // Every cover URL appears at most once across scenes + fallback.
    let mut seen: Vec<String> = Vec::new();
    let mut collect = |issues: &Value| {
        for issue in issues.as_array().expect("issues array") {
            if let Some(cover) = issue["cover_url"].as_str() {
                assert!(
                    !seen.iter().any(|existing| existing == cover),
                    "duplicate cover URL across scenes+fallback: {cover} in {body:?}"
                );
                seen.push(cover.to_owned());
            }
        }
    };
    for scene in scenes {
        collect(&scene["issues"]);
    }
    collect(&body["fallback"]["issues"]);
    let _ = fallback;

    // The shared cover survives exactly once (in creator 100's scene) and the
    // unique fallback cover survives exactly once.
    assert_eq!(
        seen.iter()
            .filter(|c| c.as_str() == "https://img/shared.jpg")
            .count(),
        1,
        "shared cover must appear exactly once: {seen:?}"
    );
    assert_eq!(
        seen.iter()
            .filter(|c| c.as_str() == "https://img/unique.jpg")
            .count(),
        1,
        "unique cover must appear exactly once: {seen:?}"
    );
}

#[tokio::test]
async fn showcase_all_unrated_library_returns_mixed_fallback_without_rating_fields() {
    let (state, token, csrf, user_id, _guard) = setup_user("showcase-unrated").await;
    let conn = state.pool.get().await.unwrap();
    let thread = thread(&conn, user_id, "Unrated Series", None).await;
    let i1 = issue(&conn, thread, "1", 1, "read").await;
    let i2 = issue(&conn, thread, "2", 2, "unread").await;
    credit_identity(&conn, i1, "cv-u1", json!([writer(100, "Unrated Writer")])).await;
    credit_identity(&conn, i2, "cv-u2", json!([writer(100, "Unrated Writer")])).await;
    // No rate events: the whole library is unrated.

    let (status, body) = send(&state, get("/api/v2/creators/showcase", &token, &csrf)).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let scenes = body["scenes"].as_array().expect("scenes array");
    assert_eq!(
        scenes.len(),
        0,
        "no ranked scenes for an all-unrated library: {scenes:?}"
    );

    let fallback_issues = body["fallback"]["issues"]
        .as_array()
        .expect("fallback issues array");
    assert_eq!(
        fallback_issues.len(),
        2,
        "the mixed fallback carries every attributed issue: {fallback_issues:?}"
    );
    // Unrated fallback issues omit the rating field entirely (no null).
    for issue in fallback_issues {
        let object = issue.as_object().expect("fallback issue object");
        assert!(
            !object.contains_key("effective_rating"),
            "unrated fallback issue must not carry a rating field at all: {issue:?}"
        );
    }
}

/// Partial coverage: five rated issues carry creator metadata, but one more
/// rated issue has none, so `ratings_complete` is false in the scene coverage.
#[tokio::test]
async fn showcase_reports_partial_coverage() {
    let (state, token, csrf, user_id, _guard) = setup_user("showcase-partial").await;
    let conn = state.pool.get().await.unwrap();
    seed_rated_series(
        &conn,
        user_id,
        "Partial Series",
        100,
        "Partial Writer",
        &[4.0; 5],
    )
    .await;
    // A second rated issue with no creator metadata at all.
    let thread_x = thread(&conn, user_id, "Partial Extra", None).await;
    let extra = issue(&conn, thread_x, "1", 1, "read").await;
    rate(&conn, user_id, thread_x, extra, 5.0).await;

    let (status, body) = send(&state, get("/api/v2/creators/showcase", &token, &csrf)).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let scenes = body["scenes"].as_array().expect("scenes array");
    assert_eq!(scenes.len(), 1, "one reliable scene: {scenes:?}");
    let scene = &scenes[0];
    assert_eq!(scene["canonical_creator_key"], "creator:100");
    // Library-wide coverage: 6 rated total, 5 with creator metadata.
    assert_eq!(scene["coverage"]["rated_issues_total"], 6);
    assert_eq!(scene["coverage"]["rated_issues_with_creator_metadata"], 5);
    assert_eq!(scene["coverage"]["ratings_complete"], false);
    // Creator 100's headline average covers only its five credited issues.
    assert_eq!(scene["average_rating"], 4.0);
    assert_eq!(scene["ratings_count"], 5);
}

#[tokio::test]
async fn showcase_insufficient_sample_is_not_ranked_and_ties_break_by_key() {
    let (state, token, csrf, user_id, _guard) = setup_user("showcase-ties").await;
    let conn = state.pool.get().await.unwrap();

    // Insufficient sample: one rated issue each, below the canonical
    // five-rated-issue reliability threshold.
    seed_rated_series(&conn, user_id, "Thin A", 100, "Thin Writer A", &[5.0]).await;
    seed_rated_series(&conn, user_id, "Thin B", 200, "Thin Writer B", &[5.0]).await;
    // Reliable tie: five rated issues each at the same average (5.0).
    seed_rated_series(&conn, user_id, "Tie A", 300, "Tie Writer A", &[5.0; 5]).await;
    seed_rated_series(&conn, user_id, "Tie B", 400, "Tie Writer B", &[5.0; 5]).await;

    let (status, body) = send(&state, get("/api/v2/creators/showcase", &token, &csrf)).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let scenes = body["scenes"].as_array().expect("scenes array");

    // Only the two reliable creators are ranked; the average tie breaks
    // deterministically by stable creator key (300 < 400).
    assert_eq!(
        scenes.len(),
        2,
        "insufficient samples must not be ranked: {scenes:?}"
    );
    assert_eq!(scenes[0]["canonical_creator_key"], "creator:300");
    assert_eq!(scenes[1]["canonical_creator_key"], "creator:400");
    assert_eq!(scenes[0]["average_rating"], 5.0);
    assert_eq!(scenes[0]["ratings_count"], 5);
    // Within a scene all ratings tie at 5.0, so issues order by issue id.
    let ids: Vec<i64> = scenes[0]["issues"]
        .as_array()
        .expect("issues array")
        .iter()
        .map(|issue| issue["issue_id"].as_i64().unwrap())
        .collect();
    let mut sorted = ids.clone();
    sorted.sort_unstable();
    assert_eq!(ids, sorted, "rating ties break by issue id: {scenes:?}");

    // The summary contract still reports the raw average/count for the
    // insufficient-sample creator...
    let (status, summaries) = send(
        &state,
        get("/api/v2/creators/summaries?keys=creator:100", &token, &csrf),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{summaries:?}");
    let summary = &summaries["summaries"]["creator:100"];
    assert_eq!(summary["average_rating"], 5.0);
    assert_eq!(summary["ratings_count"], 1);

    // ...while the showcase surfaces those issues only in the unranked mixed
    // fallback, keeping their rating fields.
    let fallback = body["fallback"]["issues"]
        .as_array()
        .expect("fallback issues array");
    assert_eq!(
        fallback.len(),
        2,
        "insufficient-sample issues land in the fallback: {fallback:?}"
    );
    for issue in fallback {
        assert_eq!(
            issue["effective_rating"], 5.0,
            "rated fallback issues keep their rating: {issue:?}"
        );
    }
}
