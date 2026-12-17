#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Scene-semantics regressions for `GET /api/v2/creators/showcase` (#6513,
//! extended for the #7223 exhibition floors): cover-URL dedupe within each
//! ranked scene (never across creators, #6862) with the fallback still
//! excluding scene-shown issues/covers, shared-credit issues appearing in
//! both creators' scenes, the all-unrated library (mixed fallback with no
//! rating fields), partial coverage, creators below the six-rated-issue
//! floor (#7223), and seeded rating ties within a scene (#7224). Scene order
//! is a seeded shuffle (#6867), so these tests look scenes up by creator key.
//! The shared session, request and row-seeding harness lives in
//! `creators_showcase_support`. Requires `RUST_ROLL_TEST_DATABASE_URL` and
//! hard-fails without it.

#[allow(dead_code)]
mod creators_showcase_support;

use axum::http::StatusCode;
use creators_showcase_support::*;
use serde_json::json;

#[tokio::test]
async fn showcase_dedupes_cover_urls_within_scene_not_across_scenes() {
    let (state, token, csrf, user_id, _guard) = setup_user("showcase-cover-dedupe").await;
    let conn = state.pool.get().await.unwrap();

    // Each creator clears the six-rated-issue and six-distinct-cover floors
    // (#7223) with seven rated issues: six distinct covers plus one repeat of
    // the first cover. Both creators' sixth distinct cover is the SAME URL —
    // creator 200's scene must NOT lose it to creator 100's traversal
    // (#6862): cover distinctness applies within a scene, not across
    // creators, while each scene still collapses its own duplicate.
    let covers_a = [
        "https://img/shared.jpg",
        "https://img/a2.jpg",
        "https://img/a3.jpg",
        "https://img/a4.jpg",
        "https://img/a5.jpg",
        "https://img/a6.jpg",
        "https://img/shared.jpg",
    ];
    let covers_b = [
        "https://img/shared.jpg",
        "https://img/b2.jpg",
        "https://img/b3.jpg",
        "https://img/b4.jpg",
        "https://img/b5.jpg",
        "https://img/b6.jpg",
        "https://img/shared.jpg",
    ];
    let seed = |covers: &[&str], creator_id: i64, name: &str| {
        covers
            .iter()
            .enumerate()
            .map(|(index, cover)| SeedIssue {
                number: (index + 1).to_string(),
                credits: json!([writer(creator_id, name)]),
                cover: Some(cover.to_string()),
                rating: Some(5.0),
            })
            .collect::<Vec<_>>()
    };
    seed_thread_issues(
        &conn,
        user_id,
        "Cover A",
        &seed(&covers_a, 100, "Cover Writer A"),
    )
    .await;
    seed_thread_issues(
        &conn,
        user_id,
        "Cover B",
        &seed(&covers_b, 200, "Cover Writer B"),
    )
    .await;

    // Fallback candidates (unrated): one repeats the scene cover, one unique,
    // one duplicates the unique fallback cover.
    seed_thread_issues(
        &conn,
        user_id,
        "Cover C",
        &[
            SeedIssue {
                number: "1".into(),
                credits: json!([writer(300, "Cover Writer C")]),
                cover: Some("https://img/shared.jpg".to_string()),
                rating: None,
            },
            SeedIssue {
                number: "2".into(),
                credits: json!([writer(300, "Cover Writer C")]),
                cover: Some("https://img/unique.jpg".to_string()),
                rating: None,
            },
            SeedIssue {
                number: "3".into(),
                credits: json!([writer(300, "Cover Writer C")]),
                cover: Some("https://img/unique.jpg".to_string()),
                rating: None,
            },
        ],
    )
    .await;

    let (status, body) = send(&state, get("/api/v2/creators/showcase", &token, &csrf)).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");

    let scenes = body["scenes"].as_array().expect("scenes array");
    let fallback = body["fallback"]["issues"]
        .as_array()
        .expect("fallback issues array");

    // Both scenes survive: each collapses its own repeated cover (seven rated
    // issues, six distinct covers), but neither scene is consumed by the
    // other's traversal.
    for scene in scenes {
        let issues = scene["issues"].as_array().expect("issues array");
        assert_eq!(
            issues.len(),
            6,
            "the repeated cover collapses while the scene keeps its six \
             distinct covers: {scene:?}"
        );
        assert!(
            issues
                .iter()
                .any(|issue| issue["cover_url"] == "https://img/shared.jpg"),
            "the shared cover survives within each scene: {scene:?}"
        );
    }
    assert_eq!(scenes.len(), 2, "both creator scenes survive: {scenes:?}");
    assert_eq!(sorted_scene_keys(&body), ["creator:100", "creator:200"]);

    // Cover URLs are distinct within each scene and within the fallback, and
    // the fallback still excludes covers already shown in a ranked scene —
    // but the shared cover legitimately appears once per ranked scene.
    let mut scene_covers: Vec<String> = Vec::new();
    for scene in scenes {
        let mut within: Vec<String> = Vec::new();
        for issue in scene["issues"].as_array().expect("issues array") {
            let cover = issue["cover_url"].as_str().expect("scene cover");
            assert!(
                !within.iter().any(|existing| existing == cover),
                "duplicate cover URL within one scene: {cover} in {body:?}"
            );
            within.push(cover.to_owned());
            scene_covers.push(cover.to_owned());
        }
    }
    assert_eq!(
        scene_covers
            .iter()
            .filter(|c| c.as_str() == "https://img/shared.jpg")
            .count(),
        2,
        "shared cover appears once in each creator's scene: {scene_covers:?}"
    );

    // Fallback: the candidate repeating the scene cover is excluded, the
    // unique cover survives once, and its duplicate collapses.
    assert_eq!(fallback.len(), 1, "fallback issues: {fallback:?}");
    assert_eq!(
        fallback[0]["cover_url"], "https://img/unique.jpg",
        "{fallback:?}"
    );
}

/// #6862 acceptance: two creators credited on the same highly rated issues
/// both retain those issues and their covers; duplicate cover URLs within
/// one scene still collapse; a second reader sees none of the art.
#[tokio::test]
async fn showcase_shared_issues_and_covers_appear_in_both_creator_scenes() {
    let (state, token, csrf, user_id, _guard) = setup_user("showcase-shared").await;
    let (token_b, csrf_b, _user_b) = register_extra_user(&state, "showcase-shared-b").await;
    let conn = state.pool.get().await.unwrap();

    // Seven issues, every one credited to both creators 100 and 200 and
    // rated 5.0, so both creators clear the six-rated-issue and
    // six-distinct-cover floors (#7223) on the identical pool. The second
    // issue repeats the first issue's cover URL, which must collapse within
    // each scene without consuming the other scene's cover.
    let covers = [
        "https://img/shared-a.jpg",
        "https://img/shared-a.jpg",
        "https://img/shared-b.jpg",
        "https://img/shared-c.jpg",
        "https://img/shared-d.jpg",
        "https://img/shared-e.jpg",
        "https://img/shared-f.jpg",
    ];
    let thread_id = thread(&conn, user_id, "Shared Series", None).await;
    let mut shared_ids: Vec<i64> = Vec::new();
    for (index, cover) in covers.iter().enumerate() {
        let issue_id = issue(
            &conn,
            thread_id,
            &(index + 1).to_string(),
            index as i32 + 1,
            "read",
        )
        .await;
        credit_identity_with_cover(
            &conn,
            issue_id,
            &format!("cv-shared-{}", index + 1),
            json!([
                writer(100, "Shared Writer A"),
                writer(200, "Shared Writer B"),
            ]),
            cover,
        )
        .await;
        rate(&conn, user_id, thread_id, issue_id, 5.0).await;
        shared_ids.push(i64::from(issue_id));
    }
    // The duplicate-cover second issue collapses within each scene; seeded
    // rating ties decide which cover survives, deterministically per seed.
    let expected_covers: Vec<&str> = vec![
        "https://img/shared-a.jpg",
        "https://img/shared-b.jpg",
        "https://img/shared-c.jpg",
        "https://img/shared-d.jpg",
        "https://img/shared-e.jpg",
        "https://img/shared-f.jpg",
    ];
    let mut expected_sorted = expected_covers.clone();
    expected_sorted.sort_unstable();

    let (status, body) = send(&state, get("/api/v2/creators/showcase", &token, &csrf)).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let scenes = body["scenes"].as_array().expect("scenes array");
    assert_eq!(
        scenes.len(),
        2,
        "both creators sharing the issues are ranked: {scenes:?}"
    );
    // Scene order is a seeded shuffle (#6867); both creators exhibit.
    assert_eq!(sorted_scene_keys(&body), ["creator:100", "creator:200"]);

    let mut scene_orders: Vec<Vec<i64>> = Vec::new();
    for scene in scenes {
        assert_eq!(scene["average_rating"], 5.0, "{scene:?}");
        assert_eq!(
            scene["ratings_count"], 7,
            "the full qualifying population, not the displayed covers: {scene:?}"
        );
        let issues = scene["issues"].as_array().expect("issues array");
        assert_eq!(issues.len(), 6, "{scene:?}");
        let ids: Vec<i64> = issues
            .iter()
            .map(|issue| issue["issue_id"].as_i64().unwrap())
            .collect();
        assert!(
            ids.iter().all(|id| shared_ids.contains(id)),
            "each creator retains the shared issues: {ids:?}"
        );
        let duplicate_pair = [shared_ids[0], shared_ids[1]];
        assert_eq!(
            ids.iter().filter(|id| duplicate_pair.contains(id)).count(),
            1,
            "the duplicate-cover pair contributes one issue per scene: {ids:?}"
        );
        let scene_covers: Vec<&str> = issues
            .iter()
            .map(|issue| issue["cover_url"].as_str().unwrap())
            .collect();
        let mut distinct_covers = scene_covers.clone();
        distinct_covers.sort_unstable();
        distinct_covers.dedup();
        assert_eq!(
            distinct_covers, expected_sorted,
            "neither scene loses covers to the other's traversal: {scene:?}"
        );
        scene_orders.push(ids);
    }
    assert_eq!(
        scene_orders[0], scene_orders[1],
        "both scenes share the same seeded tie order: {scene_orders:?}"
    );

    // Every attributed issue was already shown in a ranked scene, so the
    // mixed fallback stays empty.
    assert_eq!(
        body["fallback"]["issues"]
            .as_array()
            .expect("fallback issues array")
            .len(),
        0,
        "fallback draws only from unshown issues: {body:?}"
    );

    // No cross-owner art: a second reader's showcase is entirely empty.
    let (status_b, body_b) =
        send(&state, get("/api/v2/creators/showcase", &token_b, &csrf_b)).await;
    assert_eq!(status_b, StatusCode::OK, "{body_b:?}");
    assert_eq!(
        body_b["scenes"].as_array().expect("scenes array").len(),
        0,
        "second reader must not see the shared scenes: {body_b:?}"
    );
    assert_eq!(
        body_b["fallback"]["issues"]
            .as_array()
            .expect("fallback issues array")
            .len(),
        0,
        "second reader must not see fallback art: {body_b:?}"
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

/// Partial coverage: six rated issues carry creator metadata, but one more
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
        &[4.0; 6],
    )
    .await;
    // A second rated issue with no creator metadata at all.
    let thread_x = thread(&conn, user_id, "Partial Extra", None).await;
    let extra = issue(&conn, thread_x, "1", 1, "read").await;
    rate(&conn, user_id, thread_x, extra, 5.0).await;

    let (status, body) = send(&state, get("/api/v2/creators/showcase", &token, &csrf)).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let scenes = body["scenes"].as_array().expect("scenes array");
    assert_eq!(scenes.len(), 1, "one eligible scene: {scenes:?}");
    let scene = &scenes[0];
    assert_eq!(scene["canonical_creator_key"], "creator:100");
    // Library-wide coverage: 7 rated total, 6 with creator metadata.
    assert_eq!(scene["coverage"]["rated_issues_total"], 7);
    assert_eq!(scene["coverage"]["rated_issues_with_creator_metadata"], 6);
    assert_eq!(scene["coverage"]["ratings_complete"], false);
    // Creator 100's exhibition average covers its six credited issues; the
    // uncredited rated issue belongs to no creator's population.
    assert_eq!(scene["average_rating"], 4.0);
    assert_eq!(scene["ratings_count"], 6);
}

/// #7223: creators below the six-rated-issue floor never exhibit, eligible
/// creators always show an honest full-population average, and the unranked
/// fallback keeps carrying the skipped creators' attributed issues for
/// non-Roll consumers.
#[tokio::test]
async fn showcase_creators_below_the_floor_never_exhibit_and_eligible_ones_show_honest_averages() {
    let (state, token, csrf, user_id, _guard) = setup_user("showcase-floors").await;
    let conn = state.pool.get().await.unwrap();

    // Below the floor: one rated issue, then five rated issues.
    seed_rated_series(&conn, user_id, "Thin A", 100, "Thin Writer A", &[5.0]).await;
    seed_rated_series(&conn, user_id, "Thin B", 200, "Thin Writer B", &[5.0; 5]).await;
    // Eligible tie: six rated issues each at the same average (5.0).
    seed_rated_series(&conn, user_id, "Tie A", 300, "Tie Writer A", &[5.0; 6]).await;
    seed_rated_series(&conn, user_id, "Tie B", 400, "Tie Writer B", &[5.0; 6]).await;

    let (status, body) = send(&state, get("/api/v2/creators/showcase", &token, &csrf)).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    // Only the two eligible creators exhibit (#7223); their order is a
    // seeded shuffle (#6867), not a ranking.
    assert_eq!(
        sorted_scene_keys(&body),
        ["creator:300", "creator:400"],
        "{body:?}"
    );
    let tie = scene_for(&body, "creator:300");
    assert_eq!(tie["average_rating"], 5.0);
    assert_eq!(tie["ratings_count"], 6);
    // Within a scene all ratings tie at 5.0, so the seeded tie order decides;
    // all six issue ids remain distinct and no issue is lost.
    let ids: Vec<i64> = tie["issues"]
        .as_array()
        .expect("issues array")
        .iter()
        .map(|issue| issue["issue_id"].as_i64().unwrap())
        .collect();
    let mut distinct = ids.clone();
    distinct.sort_unstable();
    distinct.dedup();
    assert_eq!(
        distinct.len(),
        ids.len(),
        "issue ids stay distinct: {body:?}"
    );
    assert_eq!(ids.len(), 6, "all six rated issues exhibit: {body:?}");

    // The summary contract still reports the raw average/count for the
    // sub-floor creator; the showcase floor does not change canonical
    // analytics.
    let (status, summaries) = send(
        &state,
        get("/api/v2/creators/summaries?keys=creator:100", &token, &csrf),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{summaries:?}");
    let summary = &summaries["summaries"]["creator:100"];
    assert_eq!(summary["average_rating"], 5.0);
    assert_eq!(summary["ratings_count"], 1);

    // The skipped creators' attributed issues still reach the unranked
    // fallback with their personal ratings (one + five, under the six-issue
    // fallback cap).
    let fallback = body["fallback"]["issues"]
        .as_array()
        .expect("fallback issues array");
    assert_eq!(fallback.len(), 6, "{fallback:?}");
    for issue in fallback {
        assert_eq!(
            issue["effective_rating"], 5.0,
            "fallback keeps every personal rating: {issue:?}"
        );
    }
}
