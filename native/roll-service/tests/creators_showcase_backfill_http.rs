#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Cover backfill regressions for `GET /api/v2/creators/showcase` (#6864,
//! floors per #7223): top-ranked issues with no stored cover and repeated
//! cover URLs are skipped so later usable issues fill the scene, and a
//! creator with no usable art gives its slot to the next eligible creator,
//! including one found in a later batch of candidates. Every seeded creator
//! clears the six-rated-issue floor so the traversal exercises the cover
//! floor, not the rated floor. Requires `RUST_ROLL_TEST_DATABASE_URL` and
//! hard-fails without it.

#[allow(dead_code)]
mod creators_showcase_support;

use axum::http::StatusCode;
use creators_showcase_support::*;
use serde_json::{json, Value};
use std::collections::HashSet;

/// A rated headline series whose issues have no stored cover at all.
async fn seed_coverless_series(
    conn: &Conn,
    user_id: i32,
    title: &str,
    creator_id: i64,
    ratings: &[f64],
) {
    let thread_id = thread(conn, user_id, title, None).await;
    for (index, rating) in ratings.iter().enumerate() {
        let number = index + 1;
        let issue_id = issue(conn, thread_id, &number.to_string(), number as i32, "read").await;
        credit_identity(
            conn,
            issue_id,
            &format!("cv-{title}-{number}"),
            json!([writer(creator_id, &format!("{title} Writer"))]),
        )
        .await;
        rate(conn, user_id, thread_id, issue_id, *rating).await;
    }
}

/// Every ranked issue carries a non-blank cover and no scene repeats one.
fn assert_scene_covers_usable_and_distinct(body: &Value) {
    for scene in body["scenes"].as_array().expect("scenes array") {
        let mut within: HashSet<String> = HashSet::new();
        for issue in scene["issues"].as_array().expect("issues array") {
            let cover = issue["cover_url"]
                .as_str()
                .unwrap_or_else(|| panic!("ranked issue without a cover: {issue:?}"));
            assert!(!cover.trim().is_empty(), "blank cover: {issue:?}");
            assert!(
                within.insert(cover.to_owned()),
                "cover repeated within one scene: {cover} in {scene:?}"
            );
        }
    }
}

#[tokio::test]
async fn showcase_backfills_missing_and_duplicate_covers_and_skips_coverless_creators() {
    let (state, token, csrf, user_id, _guard) = setup_user("showcase-backfill").await;
    let conn = state.pool.get().await.unwrap();

    // Creator 200 ranks first (5.0), clears the rated floor, but has no
    // usable art anywhere.
    seed_coverless_series(&conn, user_id, "Bare", 200, &[5.0; 6]).await;

    // Creator 100 (average 57/13): its three best issues have no cover, the
    // next two share one cover, then eight issues carry unique covers.
    let thread_a = thread(&conn, user_id, "Gaps", None).await;
    let mut gaps: Vec<i64> = Vec::new();
    for number in 1..=13i32 {
        let issue_id = issue(&conn, thread_a, &number.to_string(), number, "read").await;
        let credits = json!([writer(100, "Gaps Writer")]);
        let external_id = format!("cv-gaps-{number}");
        match number {
            1..=3 => credit_identity(&conn, issue_id, &external_id, credits).await,
            4 | 5 => {
                credit_identity_with_cover(
                    &conn,
                    issue_id,
                    &external_id,
                    credits,
                    "https://img/gaps-dup.jpg",
                )
                .await
            }
            _ => {
                let cover = format!("https://img/gaps-{number}.jpg");
                credit_identity_with_cover(&conn, issue_id, &external_id, credits, &cover).await
            }
        }
        let rating = if number <= 5 { 5.0 } else { 4.0 };
        rate(&conn, user_id, thread_a, issue_id, rating).await;
        gaps.push(i64::from(issue_id));
    }

    // Three more covered creators fill the remaining slots; a fourth ranks
    // below them and stays out because the page holds four scenes.
    for (creator_id, title) in [(300i64, "Fill C"), (400, "Fill D"), (500, "Fill E")] {
        let name = format!("{title} Writer");
        seed_rated_series(&conn, user_id, title, creator_id, &name, &[4.0; 6]).await;
    }
    seed_rated_series(&conn, user_id, "Spare", 600, "Spare Writer", &[3.0; 6]).await;

    // Walk the whole seeded traversal (#6867): the coverless creator never
    // takes a slot, and every covered creator exhibits exactly once.
    let pages = showcase_pages(&state, &token, &csrf, 7).await;
    let mut keys: Vec<String> = Vec::new();
    for page in &pages {
        assert_scene_covers_usable_and_distinct(page);
        assert!(scene_keys(page).len() <= 4, "{page:?}");
        keys.extend(scene_keys(page));
    }
    keys.sort();
    assert_eq!(
        keys,
        [
            "creator:100",
            "creator:300",
            "creator:400",
            "creator:500",
            "creator:600"
        ],
        "the coverless creator gives its slot to the next eligible one: {pages:?}"
    );
    let body = pages
        .iter()
        .find(|page| scene_keys(page).iter().any(|key| key == "creator:100"))
        .expect("page with creator 100");
    let first = scene_for(body, "creator:100");

    // Creator 100 skips its three coverless issues and the repeated cover,
    // then fills all eight slots from later usable issues.
    let ids: Vec<i64> = first["issues"]
        .as_array()
        .expect("issues array")
        .iter()
        .map(|issue| issue["issue_id"].as_i64().unwrap())
        .collect();
    let mut expected = vec![gaps[3]];
    expected.extend_from_slice(&gaps[5..12]);
    assert_eq!(ids, expected, "{body:?}");
    // Averages still cover the full rated population, not the shown covers.
    assert_eq!(first["ratings_count"], 13, "{body:?}");

    // Covered creators with fewer than eight issues stop when they run out.
    for page in &pages {
        for scene in page["scenes"].as_array().unwrap() {
            if scene["canonical_creator_key"] != "creator:100" {
                assert_eq!(scene["issues"].as_array().unwrap().len(), 6, "{scene:?}");
            }
        }
    }
}

#[tokio::test]
async fn showcase_reaches_a_covered_creator_beyond_the_first_cover_batch() {
    let (state, token, csrf, user_id, _guard) = setup_user("showcase-batch").await;
    let conn = state.pool.get().await.unwrap();

    // Nine creators with no art come first in seed 4's order (#6867), more
    // than one cover batch holds; creator 900 comes tenth. Each bare creator
    // clears the rated floor so only the cover floor skips it (#7223).
    for creator_id in 100..109i64 {
        let title = format!("Bare {creator_id}");
        seed_coverless_series(&conn, user_id, &title, creator_id, &[5.0; 6]).await;
    }
    seed_rated_series(&conn, user_id, "Late", 900, "Late Writer", &[4.0; 6]).await;

    let path = "/api/v2/creators/showcase?seed=4";
    let (status, body) = send(&state, get(path, &token, &csrf)).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_scene_covers_usable_and_distinct(&body);
    let scenes = body["scenes"].as_array().expect("scenes array");
    assert_eq!(scenes.len(), 1, "only one creator has usable art: {body:?}");
    assert_eq!(scenes[0]["canonical_creator_key"], "creator:900");
    assert_eq!(scenes[0]["issues"].as_array().unwrap().len(), 6);
    assert!(
        body["next_page_token"].is_null(),
        "every creator was reached: {body:?}"
    );
}
