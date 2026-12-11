#![allow(clippy::unwrap_used, clippy::expect_used)]
//! PostgreSQL-backed HTTP regressions for `GET /api/v2/creators/showcase` (#6513)
//! scene semantics: cover-URL dedupe across scenes and fallback, the all-unrated
//! mixed fallback (with no rating fields), partial coverage, and ranking ties
//! plus the five-rated-issue insufficient-sample threshold. Requires
//! `RUST_ROLL_TEST_DATABASE_URL` and hard-fails without it.

#[allow(dead_code)]
mod creators_showcase_support;

use axum::http::StatusCode;
use creators_showcase_support::{
    credit_identity, credit_identity_with_cover, get, issue, rate, send, setup_user, thread,
    writer, Conn,
};
use serde_json::json;

const SHOWCASE: &str = "/api/v2/creators/showcase";

/// Seed `count` read issues for `creator_id` in one thread titled
/// `Series {tag}`, each rated `rating`, and return their issue IDs.
async fn seed_rated_series(
    conn: &Conn,
    user_id: i32,
    creator_id: i64,
    creator_name: &str,
    tag: &str,
    count: usize,
    rating: f64,
) -> Vec<i32> {
    let thread_id = thread(conn, user_id, &format!("Series {tag}"), None).await;
    let mut ids = Vec::new();
    for index in 0..count {
        let issue_id = issue(
            conn,
            thread_id,
            &format!("{}", index + 1),
            index as i32 + 1,
            "read",
        )
        .await;
        credit_identity(
            conn,
            issue_id,
            &format!("cv-{tag}{}", index + 1),
            json!([writer(creator_id, creator_name)]),
        )
        .await;
        rate(conn, user_id, thread_id, issue_id, rating).await;
        ids.push(issue_id);
    }
    ids
}

#[tokio::test]
async fn showcase_dedupes_cover_urls_across_scenes_and_fallback() {
    let (state, token, csrf, user_id, _guard) = setup_user("showcase-cover-dedupe").await;
    let conn = state.pool.get().await.unwrap();

    // Scene candidate: creator 100, five rated issues; the top one carries a
    // cover URL shared with another scene's issue.
    let thread_a = thread(&conn, user_id, "Series A", None).await;
    let a1 = issue(&conn, thread_a, "1", 1, "read").await;
    credit_identity_with_cover(
        &conn,
        a1,
        "cv-d1",
        json!([writer(100, "Writer One")]),
        "https://img/shared.jpg",
    )
    .await;
    rate(&conn, user_id, thread_a, a1, 5.0).await;
    for index in 2..=5 {
        let issue_id = issue(&conn, thread_a, &format!("{index}"), index, "read").await;
        credit_identity(
            &conn,
            issue_id,
            &format!("cv-d1-{index}"),
            json!([writer(100, "Writer One")]),
        )
        .await;
        rate(&conn, user_id, thread_a, issue_id, 4.5).await;
    }

    // Second scene candidate whose top issue repeats the SAME cover URL; that
    // issue must be dropped from its scene by cross-scene cover dedupe.
    let thread_b = thread(&conn, user_id, "Series B", None).await;
    let b1 = issue(&conn, thread_b, "1", 1, "read").await;
    credit_identity_with_cover(
        &conn,
        b1,
        "cv-d2",
        json!([writer(200, "Writer Two")]),
        "https://img/shared.jpg",
    )
    .await;
    rate(&conn, user_id, thread_b, b1, 4.0).await;
    for index in 2..=5 {
        let issue_id = issue(&conn, thread_b, &format!("{index}"), index, "read").await;
        credit_identity(
            &conn,
            issue_id,
            &format!("cv-d2-{index}"),
            json!([writer(200, "Writer Two")]),
        )
        .await;
        rate(&conn, user_id, thread_b, issue_id, 4.0).await;
    }

    // Fallback candidates (unrated): one repeats the scene cover, one unique,
    // one duplicates the unique fallback cover.
    let thread_c = thread(&conn, user_id, "Series C", None).await;
    let c1 = issue(&conn, thread_c, "1", 1, "read").await;
    let c2 = issue(&conn, thread_c, "2", 2, "read").await;
    let c3 = issue(&conn, thread_c, "3", 3, "read").await;
    credit_identity_with_cover(
        &conn,
        c1,
        "cv-d3",
        json!([writer(300, "Writer Three")]),
        "https://img/shared.jpg",
    )
    .await;
    credit_identity_with_cover(
        &conn,
        c2,
        "cv-d4",
        json!([writer(300, "Writer Three")]),
        "https://img/unique.jpg",
    )
    .await;
    credit_identity_with_cover(
        &conn,
        c3,
        "cv-d5",
        json!([writer(300, "Writer Three")]),
        "https://img/unique.jpg",
    )
    .await;

    let (status, body) = send(&state, get(SHOWCASE, &token, &csrf)).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");

    let scenes = body["scenes"].as_array().expect("scenes array");
    let fallback = body["fallback"]["issues"]
        .as_array()
        .expect("fallback issues array");

    // No empty scenes survive cover-URL dedupe.
    for scene in scenes {
        let issues = scene["issues"].as_array().expect("issues array");
        assert!(!issues.is_empty(), "scene must not be empty: {scene:?}");
    }

    // Collect every cover URL across scenes + fallback and assert uniqueness.
    let mut seen: Vec<String> = Vec::new();
    for scene in scenes {
        for issue in scene["issues"].as_array().unwrap() {
            if let Some(cover) = issue["cover_url"].as_str() {
                assert!(
                    !seen.iter().any(|existing| existing == cover),
                    "duplicate cover URL across scenes+fallback: {cover} in {body:?}"
                );
                seen.push(cover.to_owned());
            }
        }
    }
    for issue in fallback {
        if let Some(cover) = issue["cover_url"].as_str() {
            assert!(
                !seen.iter().any(|existing| existing == cover),
                "duplicate cover URL across scenes+fallback: {cover} in {body:?}"
            );
            seen.push(cover.to_owned());
        }
    }

    // The unique fallback cover survives; the shared/duplicate ones do not.
    assert!(
        seen.iter().any(|c| c == "https://img/shared.jpg"),
        "shared cover should appear once: {seen:?}"
    );
    assert!(
        seen.iter().any(|c| c == "https://img/unique.jpg"),
        "unique fallback cover should appear once: {seen:?}"
    );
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
async fn showcase_all_unrated_library_returns_mixed_fallback() {
    let (state, token, csrf, user_id, _guard) = setup_user("showcase-unrated").await;
    let conn = state.pool.get().await.unwrap();
    let thread = thread(&conn, user_id, "Unrated Series", None).await;
    let i1 = issue(&conn, thread, "1", 1, "read").await;
    let i2 = issue(&conn, thread, "2", 2, "unread").await;
    credit_identity(&conn, i1, "cv-u1", json!([writer(100, "Unrated Writer")])).await;
    credit_identity(&conn, i2, "cv-u2", json!([writer(100, "Unrated Writer")])).await;
    // No rate events: all unrated.

    let (status, body) = send(&state, get(SHOWCASE, &token, &csrf)).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let scenes = body["scenes"].as_array().expect("scenes array");
    // No rated issues -> no ranked scenes.
    assert_eq!(
        scenes.len(),
        0,
        "no ranked scenes for all-unrated: {scenes:?}"
    );

    let fallback = body["fallback"].as_object().expect("fallback object");
    let fallback_issues = fallback["issues"].as_array().expect("fallback issues");
    assert!(
        !fallback_issues.is_empty(),
        "fallback should contain issues"
    );
    // Fallback issues carry no rating fields at all: the key must be absent,
    // not null.
    for issue in fallback_issues {
        assert!(
            issue.get("effective_rating").is_none(),
            "unrated fallback issue must omit effective_rating: {issue:?}"
        );
    }
}

/// Partial coverage: one rated issue lacks creator metadata, so
/// `ratings_complete` is false in the scene coverage.
#[tokio::test]
async fn showcase_reports_partial_coverage() {
    let (state, token, csrf, user_id, _guard) = setup_user("showcase-partial").await;
    let conn = state.pool.get().await.unwrap();

    // Creator 100 writes five rated issues with metadata (4.0 each). A sixth
    // rated issue exists in the library but has no creator metadata at all, so
    // library coverage is partial (ratings_complete = false).
    let thread_a = thread(&conn, user_id, "Partial Series", None).await;
    for index in 1..=5 {
        let issue_id = issue(&conn, thread_a, &format!("{index}"), index, "read").await;
        credit_identity(
            &conn,
            issue_id,
            &format!("cv-p{index}"),
            json!([writer(100, "Partial Writer")]),
        )
        .await;
        rate(&conn, user_id, thread_a, issue_id, 4.0).await;
    }
    let a6 = issue(&conn, thread_a, "6", 6, "read").await;
    // a6 has no credit_identity call: no creator metadata.
    rate(&conn, user_id, thread_a, a6, 5.0).await;

    let (status, body) = send(&state, get(SHOWCASE, &token, &csrf)).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let scenes = body["scenes"].as_array().expect("scenes array");
    assert!(!scenes.is_empty(), "should have a scene: {scenes:?}");
    let scene = &scenes[0];
    assert_eq!(scene["canonical_creator_key"], "creator:100");
    // Library-wide coverage: 6 rated total, 5 with creator metadata.
    assert_eq!(scene["coverage"]["rated_issues_total"], 6);
    assert_eq!(scene["coverage"]["rated_issues_with_creator_metadata"], 5);
    assert_eq!(scene["coverage"]["ratings_complete"], false);
    // Creator 100's headline average: only the five credited issues count.
    assert_eq!(scene["average_rating"], 4.0);
    assert_eq!(scene["ratings_count"], 5);
}

/// Two rankable creators tie on average; the tie breaks deterministically by
/// creator key. A creator with a single rated issue is below the canonical
/// five-rated-issue reliability threshold: it gets no ranked scene (its
/// issue surfaces only in the unranked fallback) while the summaries endpoint
/// still reports its average and count, matching the creator summary contract.
#[tokio::test]
async fn showcase_insufficient_sample_and_ties() {
    let (state, token, csrf, user_id, _guard) = setup_user("showcase-ties").await;
    let conn = state.pool.get().await.unwrap();

    // Creator 100: five rated issues at 5.0 (reliable sample).
    seed_rated_series(
        &conn,
        user_id,
        "Tie Series A",
        100,
        "Tie Writer A",
        "ta",
        5,
        5.0,
    )
    .await;
    // Creator 200: five rated issues at 5.0 (tie average with 100).
    seed_rated_series(
        &conn,
        user_id,
        "Tie Series B",
        200,
        "Tie Writer B",
        "tb",
        5,
        5.0,
    )
    .await;
    // Creator 300: one rated issue at 4.0 (insufficient sample of 1 < 5).
    seed_rated_series(
        &conn,
        user_id,
        "Tie Series C",
        300,
        "Tie Writer C",
        "tc",
        1,
        4.0,
    )
    .await;

    let (status, body) = send(&state, get(SHOWCASE, &token, &csrf)).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let scenes = body["scenes"].as_array().expect("scenes array");
    assert_eq!(
        scenes.len(),
        2,
        "only reliable creators get scenes: {scenes:?}"
    );
    // Same average (5.0); tie broken by creator key (100 < 200).
    assert_eq!(scenes[0]["canonical_creator_key"], "creator:100");
    assert_eq!(scenes[0]["average_rating"], 5.0);
    assert_eq!(scenes[0]["ratings_count"], 5);
    assert_eq!(scenes[1]["canonical_creator_key"], "creator:200");
    assert_eq!(scenes[1]["average_rating"], 5.0);
    assert_eq!(scenes[1]["ratings_count"], 5);
    // The insufficient-sample creator never appears as a ranked scene.
    assert!(
        !scenes
            .iter()
            .any(|scene| scene["canonical_creator_key"] == "creator:300"),
        "creator:300 has an insufficient sample: {scenes:?}"
    );
    // Its issue is still surfaced through the unranked mixed fallback.
    let fallback_ids: Vec<i64> = body["fallback"]["issues"]
        .as_array()
        .expect("fallback issues")
        .iter()
        .filter_map(|issue| issue["issue_id"].as_i64())
        .collect();
    let c_issue: i64 = conn
        .query_one(
            "SELECT i.id::bigint FROM issues i JOIN threads t ON t.id = i.thread_id \
             WHERE t.title = 'Tie Series C' AND i.issue_number = '1' AND t.user_id = $1",
            &[&user_id],
        )
        .await
        .unwrap()
        .get(0);
    assert!(
        fallback_ids.contains(&c_issue),
        "insufficient-sample creator's issue must appear in the fallback: {fallback_ids:?} vs {c_issue}"
    );

    // The creator summary contract still reports the insufficient-sample
    // creator with its average and count (it is never dropped).
    let (status, summaries) = send(
        &state,
        get("/api/v2/creators/summaries?keys=creator:300", &token, &csrf),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{summaries:?}");
    let summary = &summaries["summaries"]["creator:300"];
    assert_eq!(summary["average_rating"], 4.0);
    assert_eq!(summary["ratings_count"], 1);
}
