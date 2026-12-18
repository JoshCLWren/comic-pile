#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Exhibition-floor and honest-statistics regressions for
//! `GET /api/v2/creators/showcase` (#7223, capacity per #7224): six rated
//! issues AND six distinct normalized display covers are required before a
//! creator exhibits; provider size aliases cannot count twice; twelve rated
//! issues with six mapped covers report twelve, not six; duplicate identity
//! mappings, multi-role credits and undone ratings never double-count or
//! resurrect a stale rate; and the full qualifying population drives the
//! scene average, count and credited roles. Requires
//! `RUST_ROLL_TEST_DATABASE_URL` and hard-fails without it.

#[allow(dead_code)]
mod creators_showcase_support;

use axum::http::StatusCode;
use creators_showcase_support::*;
use serde_json::{json, Value};

fn credit(id: i64, name: &str, role: &str) -> Value {
    json!({"id": id, "name": name, "role": role})
}

/// The six-rated-issue floor rejects a creator whose sixth cover is only a
/// provider size alias of another's, while six genuinely distinct covers
/// qualify (#7223 acceptance).
#[tokio::test]
async fn showcase_size_alias_covers_cannot_fill_the_floor() {
    let (state, token, csrf, user_id, _guard) = setup_user("showcase-alias").await;
    let conn = state.pool.get().await.unwrap();

    // Creator 100: six rated issues, but the last two store the same asset
    // under two Comic Vine size segments — five distinct display URLs.
    let alias_issues: Vec<SeedIssue> = (1..=6)
        .map(|number| {
            let cover = match number {
                1..=4 => fixture_cover_url(&format!("alias-{number}.jpg")),
                5 => "https://comicvine.gamespot.com/a/uploads/scale_medium/1300/13001/1-cover.jpg"
                    .to_string(),
                _ => "https://comicvine.gamespot.com/a/uploads/original/1300/13001/1-cover.jpg"
                    .to_string(),
            };
            SeedIssue {
                number: number.to_string(),
                credits: json!([writer(100, "Alias Writer")]),
                cover: Some(cover),
                rating: Some(4.0),
            }
        })
        .collect();
    seed_thread_issues(&conn, user_id, "Alias Series", &alias_issues).await;

    // Creator 200: six rated issues with six genuinely distinct covers.
    seed_rated_series(
        &conn,
        user_id,
        "Distinct",
        200,
        "Distinct Writer",
        &[4.0; 6],
    )
    .await;

    let (status, body) = send(&state, get("/api/v2/creators/showcase", &token, &csrf)).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(
        sorted_scene_keys(&body),
        ["creator:200"],
        "five distinct display URLs stay below the floor while six qualify: {body:?}"
    );
    let scene = scene_for(&body, "creator:200");
    assert_eq!(scene["issues"].as_array().unwrap().len(), 6);
}

/// Twelve rated issues with six mapped covers qualify and report twelve, not
/// six: the statistics cover the full population, the scene only the art
/// that exists (#7223 acceptance).
#[tokio::test]
async fn showcase_twelve_rated_with_six_mapped_covers_reports_twelve() {
    let (state, token, csrf, user_id, _guard) = setup_user("showcase-12of6").await;
    let conn = state.pool.get().await.unwrap();

    // Six rated issues carry covers; six more are rated but artless.
    let mut issues: Vec<SeedIssue> = (1..=6)
        .map(|number| SeedIssue {
            number: number.to_string(),
            credits: json!([writer(100, "Half Writer")]),
            cover: Some(fixture_cover_url(&format!("half-{number}.jpg"))),
            rating: Some(5.0),
        })
        .collect();
    issues.extend((7..=12).map(|number| SeedIssue {
        number: number.to_string(),
        credits: json!([writer(100, "Half Writer")]),
        cover: None,
        rating: Some(3.0),
    }));
    seed_thread_issues(&conn, user_id, "Half Covered", &issues).await;

    let (status, body) = send(&state, get("/api/v2/creators/showcase", &token, &csrf)).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let scene = scene_for(&body, "creator:100");
    assert_eq!(
        scene["ratings_count"], 12,
        "the full rated population, not the six mapped covers: {scene:?}"
    );
    // (6*5 + 6*3) / 12 = 4.0
    assert_eq!(scene["average_rating"], 4.0);
    let shown = scene["issues"].as_array().unwrap();
    assert_eq!(
        shown.len(),
        6,
        "only the six issues with art display: {scene:?}"
    );
    for issue in shown {
        assert_eq!(issue["effective_rating"], 5.0, "{issue:?}");
    }
}

/// Two live issue rows sharing one confirmed ComicVine identity are one
/// canonical comic: rated twice, they still count once, the canonical row's
/// rating wins, and the suppressed row never surfaces (#7223 acceptance).
#[tokio::test]
async fn showcase_duplicate_identity_mapping_counts_one_canonical_issue() {
    let (state, token, csrf, user_id, _guard) = setup_user("showcase-dupmap").await;
    let conn = state.pool.get().await.unwrap();

    // One ComicVine identity, two live rows mapped to it in separate threads.
    let thread_x = thread(&conn, user_id, "Duplicate X", None).await;
    let issue_x = issue(&conn, thread_x, "1", 1, "read").await;
    let thread_y = thread(&conn, user_id, "Duplicate Y", None).await;
    let issue_y = issue(&conn, thread_y, "1", 1, "read").await;
    let identity: i32 = conn
        .query_one(
            "INSERT INTO external_identities (provider, entity_type, external_id, \
             metadata_json, created_at, updated_at) \
             VALUES ('comicvine', 'issue', 'cv-duplicate', $1, NOW(), NOW()) RETURNING id",
            &[&json!({
                "creator_credits": json!([writer(100, "Dup Writer")]),
                "cover_image_url": "https://img/dup-canonical.jpg",
            })],
        )
        .await
        .unwrap()
        .get(0);
    for issue_id in [issue_x, issue_y] {
        conn.execute(
            "INSERT INTO issue_external_identity_mappings (issue_id, external_identity_id, \
             status, created_at, updated_at, evidence_json) \
             VALUES ($1, $2, 'confirmed', NOW(), NOW(), '{}'::json)",
            &[&issue_id, &identity],
        )
        .await
        .unwrap();
    }
    // The same comic rated in both copies: 5.0 on the canonical row, 4.0 on
    // the duplicate.
    rate(&conn, user_id, thread_x, issue_x, 5.0).await;
    rate(&conn, user_id, thread_y, issue_y, 4.0).await;

    // Five more solo rated issues bring the creator to six distinct comics.
    let solo: Vec<SeedIssue> = (1..=5)
        .map(|number| SeedIssue {
            number: number.to_string(),
            credits: json!([writer(100, "Dup Writer")]),
            cover: Some(fixture_cover_url(&format!("dup-solo-{number}.jpg"))),
            rating: Some(if number == 5 { 4.0 } else { 5.0 }),
        })
        .collect();
    seed_thread_issues(&conn, user_id, "Dup Solo", &solo).await;

    let (status, body) = send(&state, get("/api/v2/creators/showcase", &token, &csrf)).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let scene = scene_for(&body, "creator:100");
    assert_eq!(
        scene["ratings_count"], 6,
        "the duplicate mapping counts its canonical comic once: {scene:?}"
    );
    // (5*4 + 4 + 5) / 6: the canonical row keeps its own 5.0 rating.
    assert_eq!(scene["average_rating"], 4.83);
    let shown_ids: Vec<i64> = scene["issues"]
        .as_array()
        .unwrap()
        .iter()
        .map(|issue| issue["issue_id"].as_i64().unwrap())
        .collect();
    assert_eq!(shown_ids.len(), 6);
    assert!(
        shown_ids.contains(&i64::from(issue_x)),
        "the canonical row exhibits: {shown_ids:?}"
    );
    let all_shown: Vec<i64> = body["scenes"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|scene| {
            scene["issues"]
                .as_array()
                .unwrap()
                .iter()
                .map(|issue| issue["issue_id"].as_i64().unwrap())
        })
        .chain(
            body["fallback"]["issues"]
                .as_array()
                .unwrap()
                .iter()
                .map(|issue| issue["issue_id"].as_i64().unwrap()),
        )
        .collect();
    assert!(
        !all_shown.contains(&i64::from(issue_y)),
        "the suppressed duplicate row never surfaces: {all_shown:?}"
    );
}

/// A multi-role creator counts each issue once while the credited-role union
/// covers the full qualifying population (#7223 acceptance).
#[tokio::test]
async fn showcase_multi_role_creator_counts_each_issue_once() {
    let (state, token, csrf, user_id, _guard) = setup_user("showcase-multRole").await;
    let conn = state.pool.get().await.unwrap();

    let roles = [
        ("writer, artist", 5.0),
        ("artist", 4.0),
        ("penciler, inker", 4.0),
        ("colorist", 3.0),
        ("letterer", 3.0),
        ("cover", 3.0),
    ];
    let issues: Vec<SeedIssue> = roles
        .iter()
        .enumerate()
        .map(|(index, (role, rating))| SeedIssue {
            number: (index + 1).to_string(),
            credits: json!([credit(100, "Multi Role", role)]),
            cover: Some(fixture_cover_url(&format!("multi-{index}.jpg"))),
            rating: Some(*rating),
        })
        .collect();
    seed_thread_issues(&conn, user_id, "Multi Series", &issues).await;

    let (status, body) = send(&state, get("/api/v2/creators/showcase", &token, &csrf)).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let scene = scene_for(&body, "creator:100");
    assert_eq!(
        scene["ratings_count"], 6,
        "six issues, however many roles: {scene:?}"
    );
    // (5 + 4 + 4 + 3 + 3 + 3) / 6 = 3.67 (round-half-even on 3.666...)
    assert_eq!(scene["average_rating"], 3.67);
    assert_eq!(
        scene["credited_roles"],
        json!(["artist", "colorist", "cover", "inker", "letterer", "penciler", "writer"]),
        "the stable deduplicated role union of the qualifying population: {scene:?}"
    );
}

/// An undone rating never counts and never resurrects a stale rate: a creator
/// whose seventh issue was undone still exhibits with six, while a creator
/// dropped to five effective ratings never exhibits (#7223 acceptance).
#[tokio::test]
async fn showcase_undone_ratings_never_count() {
    let (state, token, csrf, user_id, _guard) = setup_user("showcase-undone").await;
    let conn = state.pool.get().await.unwrap();

    // Creator 100: six normal ratings plus one undone rating.
    let issues: Vec<SeedIssue> = (1..=6)
        .map(|number| SeedIssue {
            number: number.to_string(),
            credits: json!([writer(100, "Undo Writer")]),
            cover: Some(fixture_cover_url(&format!("undo-{number}.jpg"))),
            rating: Some(4.0),
        })
        .collect();
    seed_thread_issues(&conn, user_id, "Undo Series", &issues).await;
    let undone_thread = thread(&conn, user_id, "Undo Extra", None).await;
    let undone = issue(&conn, undone_thread, "1", 1, "read").await;
    credit_identity_with_cover(
        &conn,
        undone,
        "cv-undo-extra",
        json!([writer(100, "Undo Writer")]),
        "https://img/undo-extra.jpg",
    )
    .await;
    rate_undone(&conn, user_id, undone_thread, undone, 5.0).await;

    // Creator 200: six credited issues, one undone — five effective ratings.
    let thin: Vec<SeedIssue> = (1..=5)
        .map(|number| SeedIssue {
            number: number.to_string(),
            credits: json!([writer(200, "Thin Undo Writer")]),
            cover: Some(fixture_cover_url(&format!("thin-undo-{number}.jpg"))),
            rating: Some(5.0),
        })
        .collect();
    seed_thread_issues(&conn, user_id, "Thin Undo", &thin).await;
    let thin_thread = thread(&conn, user_id, "Thin Undo Extra", None).await;
    let thin_undone = issue(&conn, thin_thread, "1", 1, "read").await;
    credit_identity_with_cover(
        &conn,
        thin_undone,
        "cv-thin-undo-extra",
        json!([writer(200, "Thin Undo Writer")]),
        "https://img/thin-undo-extra.jpg",
    )
    .await;
    rate_undone(&conn, user_id, thin_thread, thin_undone, 5.0).await;

    let (status, body) = send(&state, get("/api/v2/creators/showcase", &token, &csrf)).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(
        sorted_scene_keys(&body),
        ["creator:100"],
        "the undone rating drops creator 200 below the floor and never \
         re-admits creator 100's undone issue: {body:?}"
    );
    let scene = scene_for(&body, "creator:100");
    assert_eq!(scene["ratings_count"], 6);
    let shown_ids: Vec<i64> = scene["issues"]
        .as_array()
        .unwrap()
        .iter()
        .map(|issue| issue["issue_id"].as_i64().unwrap())
        .collect();
    assert!(
        !shown_ids.contains(&i64::from(undone)),
        "the undone issue must not exhibit: {shown_ids:?}"
    );
}

/// The illustrative Alan Moore fixture (#7223 acceptance): 56 distinct rated
/// issues, 50 at 5.0 and 6 at 3.0, writer/artist roles mixed, a shared
/// collaborating creator, an unrelated high-rated title and missing metadata.
/// The scene reports the full-population mean 4.79 and count 56 while the
/// displayed sample carries only his credited rated issues.
#[tokio::test]
async fn showcase_full_population_statistics_for_a_large_credential() {
    let (state, token, csrf, user_id, _guard) = setup_user("showcase-moore").await;
    let conn = state.pool.get().await.unwrap();

    // Moore's 56 issues: 1..=50 rated 5.0, 51..=56 rated 3.0. Roles mix
    // single and multi-role writer/artist credits; issues 1..=8 are also
    // credited to the collaborator below.
    let moore_issues: Vec<SeedIssue> = (1..=56i64)
        .map(|number| {
            let role = match number {
                1..=30 => "writer",
                31..=50 => "artist",
                51..=53 => "writer, artist",
                _ => "writer",
            };
            let mut credits = vec![credit(600, "Alan Moore", role)];
            if number <= 8 {
                credits.push(credit(602, "Collaborator", "writer"));
            }
            SeedIssue {
                number: number.to_string(),
                credits: json!(credits),
                cover: Some(fixture_cover_url(&format!("moore-{number}.jpg"))),
                rating: Some(if number <= 50 { 5.0 } else { 3.0 }),
            }
        })
        .collect();
    let seeded = seed_thread_issues(&conn, user_id, "Moore Universe", &moore_issues).await;
    assert_eq!(seeded.len(), 56);

    // The collaborator's own six-issue series.
    let collaborator_issues: Vec<SeedIssue> = (1..=6)
        .map(|number| SeedIssue {
            number: number.to_string(),
            credits: json!([credit(602, "Collaborator", "artist")]),
            cover: Some(fixture_cover_url(&format!("collab-{number}.jpg"))),
            rating: Some(5.0),
        })
        .collect();
    seed_thread_issues(&conn, user_id, "Collab Series", &collaborator_issues).await;

    // An unrelated highly rated title (below the floor, never in Moore's
    // sample) and a rated issue with missing creator metadata.
    seed_rated_series(
        &conn,
        user_id,
        "Unrelated",
        601,
        "Unrelated Writer",
        &[5.0; 3],
    )
    .await;
    let orphan_thread = thread(&conn, user_id, "Orphan", None).await;
    let orphan = issue(&conn, orphan_thread, "1", 1, "read").await;
    rate(&conn, user_id, orphan_thread, orphan, 5.0).await;

    let (status, body) = send(&state, get("/api/v2/creators/showcase", &token, &csrf)).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(
        sorted_scene_keys(&body),
        ["creator:600", "creator:602"],
        "the unrelated title stays below the floor: {body:?}"
    );

    let moore = scene_for(&body, "creator:600");
    assert_eq!(
        moore["average_rating"], 4.79,
        "(50*5 + 6*3) / 56 rounds half-even to 4.79: {moore:?}"
    );
    assert_eq!(moore["ratings_count"], 56);
    assert_eq!(moore["credited_roles"], json!(["artist", "writer"]));
    let moore_shown: Vec<i64> = moore["issues"]
        .as_array()
        .unwrap()
        .iter()
        .map(|issue| issue["issue_id"].as_i64().unwrap())
        .collect();
    assert_eq!(
        moore_shown.len(),
        56,
        "all 56 covered issues fit under the 64-cover cap: {moore:?}"
    );
    assert!(
        moore_shown.iter().all(|id| seeded.contains(id)),
        "the sample carries only credited rated issues: {moore_shown:?}"
    );
    assert!(
        !moore_shown.contains(&i64::from(orphan)),
        "missing metadata never exhibits: {moore_shown:?}"
    );

    // The shared collaborator exhibits too: 14 rated issues (6 own + 8
    // shared), all at 5.0, and the shared issues appear in both scenes.
    let collab = scene_for(&body, "creator:602");
    assert_eq!(collab["ratings_count"], 14, "{collab:?}");
    assert_eq!(collab["average_rating"], 5.0);
    assert_eq!(collab["credited_roles"], json!(["artist", "writer"]));
    let collab_shown: Vec<i64> = collab["issues"]
        .as_array()
        .unwrap()
        .iter()
        .map(|issue| issue["issue_id"].as_i64().unwrap())
        .collect();
    assert_eq!(
        collab_shown.len(),
        14,
        "all 14 covered collaborator issues display: {collab:?}"
    );
    let shared: Vec<i64> = seeded[..8].to_vec();
    assert!(
        shared.iter().all(|id| collab_shown.contains(id)),
        "the shared issues reach the collaborator's scene: {collab_shown:?}"
    );
    assert!(
        shared.iter().all(|id| moore_shown.contains(id)),
        "the shared issues reach Moore's top-rated sample: {moore_shown:?}"
    );
}
