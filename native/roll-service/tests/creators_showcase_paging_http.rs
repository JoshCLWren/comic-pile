#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Paging regressions for `GET /api/v2/creators/showcase` (#6867, floors per
//! #7223, two scenes a page per #7224): one seed fixes a shuffled order of
//! every eligible creator, `next_page_token` walks it two scenes at a time,
//! and the traversal reaches each creator with usable art exactly once before
//! the token runs out. Covers tied scores, seeded tie ordering, issues shared
//! between creators, bounds, owner scope and bad tokens. Creators below the
//! six-rated-issue floor and a covered creator below the six-distinct-cover
//! floor never enter the traversal. Requires `RUST_ROLL_TEST_DATABASE_URL` and
//! hard-fails without it.

#[allow(dead_code)]
mod creators_showcase_support;

use axum::http::StatusCode;
use creators_showcase_support::*;
use serde_json::{json, Value};

/// Fourteen eligible creators with usable art: ties at 5.0 and 4.0, one
/// creator with ten issues, and one issue shared by creators 100 and 101.
/// Every eligible creator clears both exhibition floors (#7223). Creators
/// 198 (three rated issues) and 199 (six rated issues but no stored covers)
/// never exhibit.
async fn seed_exhibition(conn: &Conn, user_id: i32) -> Vec<String> {
    let mut keys: Vec<String> = Vec::new();
    for creator_id in 100..114i64 {
        let ratings: Vec<f64> = match creator_id {
            100..=103 => vec![5.0; 6],
            104..=107 => vec![4.0; 6],
            108 => vec![5.0, 5.0, 4.5, 4.5, 4.0, 4.0, 3.0, 3.0, 2.0, 2.0],
            _ => vec![3.5; 6],
        };
        let title = format!("Paged {creator_id}");
        seed_rated_series(conn, user_id, &title, creator_id, &title, &ratings).await;
        keys.push(format!("creator:{creator_id}"));
    }
    let shared_thread = thread(conn, user_id, "Shared", None).await;
    let shared = issue(conn, shared_thread, "1", 1, "read").await;
    let credits = json!([writer(100, "Paged 100"), writer(101, "Paged 101")]);
    credit_identity_with_cover(conn, shared, "cv-shared", credits, "https://img/shared.jpg").await;
    rate(conn, user_id, shared_thread, shared, 5.0).await;
    // Below the rated floor: three rated issues with usable art.
    let thin_thread = thread(conn, user_id, "Thin", None).await;
    for n in 1..=3 {
        let thin = issue(conn, thin_thread, &n.to_string(), n, "read").await;
        let cover = fixture_cover_url(&format!("thin-{n}.jpg"));
        credit_identity_with_cover(
            conn,
            thin,
            &format!("cv-thin-{n}"),
            json!([writer(198, "Thin")]),
            &cover,
        )
        .await;
        rate(conn, user_id, thin_thread, thin, 5.0).await;
    }
    // Below the cover floor: six rated issues but no stored covers at all.
    let bare_thread = thread(conn, user_id, "Bare", None).await;
    for n in 1..=6 {
        let bare = issue(conn, bare_thread, &n.to_string(), n, "read").await;
        credit_identity(
            conn,
            bare,
            &format!("cv-bare-{n}"),
            json!([writer(199, "Bare")]),
        )
        .await;
        rate(conn, user_id, bare_thread, bare, 5.0).await;
    }
    keys.sort();
    keys
}

fn traversal(pages: &[Value]) -> Vec<String> {
    pages.iter().flat_map(scene_keys).collect()
}

fn scene_issue_ids(pages: &[Value], key: &str) -> Vec<i64> {
    let page = pages
        .iter()
        .find(|page| scene_keys(page).iter().any(|k| k == key))
        .unwrap();
    scene_for(page, key)["issues"]
        .as_array()
        .unwrap()
        .iter()
        .map(|issue| issue["issue_id"].as_i64().unwrap())
        .collect()
}

#[tokio::test]
async fn showcase_pages_reach_every_covered_creator_once_per_seed() {
    let (state, token, csrf, user_id, _guard) = setup_user("showcase-paging").await;
    let (token_b, csrf_b, _user_b) = register_extra_user(&state, "showcase-paging-b").await;
    let conn = state.pool.get().await.unwrap();
    let expected = seed_exhibition(&conn, user_id).await;

    let pages = showcase_pages(&state, &token, &csrf, 11).await;
    assert_eq!(
        pages.len(),
        7,
        "14 creators at two scenes a page: {pages:?}"
    );
    for page in &pages {
        let scenes = page["scenes"].as_array().unwrap();
        assert!(!scenes.is_empty() && scenes.len() <= 2, "{page:?}");
        for scene in scenes {
            let issues = scene["issues"].as_array().unwrap();
            assert!(!issues.is_empty() && issues.len() <= 64, "{scene:?}");
            // Highest-rated art first within each scene.
            let ratings: Vec<f64> = issues
                .iter()
                .map(|issue| issue["effective_rating"].as_f64().unwrap())
                .collect();
            assert!(ratings.windows(2).all(|w| w[0] >= w[1]), "{scene:?}");
        }
    }
    let order = traversal(&pages);
    let mut reached = order.clone();
    reached.sort();
    assert_eq!(
        reached, expected,
        "each covered creator exactly once: {order:?}"
    );

    // The shared issue is not excluded globally: both co-creators show it.
    for key in ["creator:100", "creator:101"] {
        let page = pages
            .iter()
            .find(|page| scene_keys(page).iter().any(|k| k == key))
            .unwrap();
        let shown = scene_for(page, key)["issues"]
            .as_array()
            .unwrap()
            .iter()
            .any(|issue| issue["cover_url"] == "https://img/shared.jpg");
        assert!(shown, "{key} keeps the shared issue: {page:?}");
    }

    // Full-population statistics are unchanged by paging, and every ranked
    // scene now carries an honest average (#7223).
    let page = pages
        .iter()
        .find(|p| scene_keys(p).iter().any(|k| k == "creator:108"))
        .unwrap();
    assert_eq!(scene_for(page, "creator:108")["ratings_count"], 10);
    assert_eq!(scene_for(page, "creator:108")["average_rating"], 3.7);
    let mid = pages
        .iter()
        .find(|p| scene_keys(p).iter().any(|k| k == "creator:110"))
        .unwrap();
    assert_eq!(scene_for(mid, "creator:110")["average_rating"], 3.5);
    assert_eq!(scene_for(mid, "creator:110")["ratings_count"], 6);
    // Creators below either floor never enter the traversal.
    for thin_key in ["creator:198", "creator:199"] {
        assert!(
            !order.iter().any(|key| key == thin_key),
            "{thin_key} must never exhibit: {order:?}"
        );
    }

    // The same seed repeats the same creator order and tie order; across many
    // seeds the traversal and equal-rating issue order both vary, while every
    // seed still reaches each covered creator once and keeps ratings primary.
    let again = showcase_pages(&state, &token, &csrf, 11).await;
    assert_eq!(traversal(&again), order);
    let tied_order = scene_issue_ids(&pages, "creator:100");
    assert_eq!(scene_issue_ids(&again, "creator:100"), tied_order);
    let mut tied_sorted = tied_order.clone();
    tied_sorted.sort_unstable();

    let seeds: Vec<u32> = (12..18).collect();
    let mut traversals: Vec<Vec<String>> = vec![order.clone()];
    let mut tie_orders: Vec<Vec<i64>> = vec![tied_order.clone()];
    for seed in seeds {
        let other = showcase_pages(&state, &token, &csrf, seed).await;
        for page in &other {
            for scene in page["scenes"].as_array().unwrap() {
                let ratings: Vec<f64> = scene["issues"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|issue| issue["effective_rating"].as_f64().unwrap())
                    .collect();
                assert!(
                    ratings.windows(2).all(|w| w[0] >= w[1]),
                    "seed {seed} keeps ratings descending within the scene: {scene:?}"
                );
            }
        }
        let this_traversal = traversal(&other);
        let mut reached_this = this_traversal.clone();
        reached_this.sort();
        assert_eq!(
            reached_this, expected,
            "seed {seed} reaches every covered creator exactly once: {this_traversal:?}"
        );
        let this_ties = scene_issue_ids(&other, "creator:100");
        let mut this_ties_sorted = this_ties.clone();
        this_ties_sorted.sort_unstable();
        assert_eq!(
            this_ties_sorted, tied_sorted,
            "seed {seed} shows the same tied issues, only reordered: {this_ties:?}"
        );
        traversals.push(this_traversal);
        tie_orders.push(this_ties);
    }

    // A second seed repeats its creator traversal and tie order too.
    let repeated_seed = 14u32;
    let repeated = showcase_pages(&state, &token, &csrf, repeated_seed).await;
    let repeated_index = (repeated_seed - 11) as usize;
    assert_eq!(
        traversal(&repeated),
        traversals[repeated_index],
        "seed {repeated_seed} repeats its creator traversal"
    );
    assert_eq!(
        scene_issue_ids(&repeated, "creator:100"),
        tie_orders[repeated_index],
        "seed {repeated_seed} repeats its tie order"
    );

    let distinct_traversals: std::collections::HashSet<&Vec<String>> = traversals.iter().collect();
    assert!(
        distinct_traversals.len() > 1,
        "different seeds vary the creator traversal: {traversals:?}"
    );
    let distinct_ties: std::collections::HashSet<&Vec<i64>> = tie_orders.iter().collect();
    assert!(
        distinct_ties.len() > 1,
        "different seeds vary tied cover ordering: {tie_orders:?}"
    );

    // Owner scope: another reader's traversal is one empty page.
    let other = showcase_pages(&state, &token_b, &csrf_b, 11).await;
    assert_eq!(other.len(), 1, "{other:?}");
    assert!(other[0]["scenes"].as_array().unwrap().is_empty());
}

/// #7224 acceptance: five eligible creators interleaved with rated-thin and
/// cover-thin creators traverse as pages 1/2/3 under one fixed seed, never
/// losing or double-exhibiting an eligible creator and never exceeding the
/// per-page scene, cover, fallback or overall distinct-issue bounds.
#[tokio::test]
async fn showcase_pages_skip_interleaved_thin_creators_across_three_pages() {
    let (state, token, csrf, user_id, _guard) = setup_user("showcase-interleaved").await;
    let conn = state.pool.get().await.unwrap();

    let mut eligible: Vec<String> = Vec::new();
    for creator_id in 100..105i64 {
        let name = format!("Eligible {creator_id}");
        seed_rated_series(
            &conn,
            user_id,
            &format!("Eligible Series {creator_id}"),
            creator_id,
            &name,
            &[4.0; 7],
        )
        .await;
        eligible.push(format!("creator:{creator_id}"));
    }
    // Below the six-rated-issue floor: never enter the creator pools.
    for creator_id in 200..205i64 {
        let name = format!("Rated Thin {creator_id}");
        seed_rated_series(
            &conn,
            user_id,
            &format!("Rated Thin Series {creator_id}"),
            creator_id,
            &name,
            &[5.0; 3],
        )
        .await;
    }
    // Six rated issues but one repeated cover: enter the pools, fail the
    // six-distinct-cover floor during traversal, and must be skipped.
    for creator_id in 205..210i64 {
        let name = format!("Cover Thin {creator_id}");
        seed_cover_series(
            &conn,
            user_id,
            &format!("Cover Thin Series {creator_id}"),
            creator_id,
            &name,
            &[4.0; 6],
            "https://img/thin-shared.jpg",
        )
        .await;
    }

    let pages = showcase_pages(&state, &token, &csrf, 7).await;
    assert_eq!(pages.len(), 3, "five creators at 2/2/1: {pages:?}");
    let counts: Vec<usize> = pages
        .iter()
        .map(|page| page["scenes"].as_array().expect("scenes").len())
        .collect();
    assert_eq!(counts, vec![2, 2, 1], "{pages:?}");
    assert!(pages[0]["next_page_token"].is_string(), "{:?}", pages[0]);
    assert!(pages[1]["next_page_token"].is_string(), "{:?}", pages[1]);
    assert!(pages[2]["next_page_token"].is_null(), "{:?}", pages[2]);

    let mut reached: Vec<String> = Vec::new();
    for page in &pages {
        let scenes = page["scenes"].as_array().expect("scenes array");
        assert!(scenes.len() <= 2, "two scenes per page: {page:?}");
        let mut scene_refs = 0usize;
        let mut distinct: std::collections::HashSet<i64> = std::collections::HashSet::new();
        for scene in scenes {
            let issues = scene["issues"].as_array().expect("issues array");
            assert_eq!(issues.len(), 7, "all eligible issues fit: {scene:?}");
            assert!(issues.len() <= 64, "64 covers per scene: {scene:?}");
            scene_refs += issues.len();
            let ids: std::collections::HashSet<i64> = issues
                .iter()
                .map(|issue| issue["issue_id"].as_i64().unwrap())
                .collect();
            assert_eq!(
                ids.len(),
                issues.len(),
                "no within-scene repeats: {scene:?}"
            );
            distinct.extend(ids);
        }
        assert!(scene_refs <= 128, "at most 2x64 scene references: {page:?}");
        let fallback = page["fallback"]["issues"].as_array().expect("fallback");
        assert!(
            fallback.len() <= 6,
            "fallback stays capped at six: {page:?}"
        );
        for issue in fallback {
            assert!(
                distinct.insert(issue["issue_id"].as_i64().unwrap()),
                "fallback never repeats a scene issue or itself: {page:?}"
            );
        }
        assert!(distinct.len() <= 128, "overall distinct budget: {page:?}");
        reached.extend(scene_keys(page));
    }

    let mut sorted = reached.clone();
    sorted.sort();
    assert_eq!(sorted, eligible, "every eligible creator once: {reached:?}");
    for thin in (200..210i64).map(|id| format!("creator:{id}")) {
        assert!(
            !reached.contains(&thin),
            "{thin} must never exhibit: {reached:?}"
        );
    }

    let again = showcase_pages(&state, &token, &csrf, 7).await;
    assert_eq!(traversal(&again), reached, "same seed repeats traversal");
}

#[tokio::test]
async fn showcase_rejects_bad_page_tokens_and_picks_a_seed_when_none_is_sent() {
    let (state, token, csrf, user_id, _guard) = setup_user("showcase-paging-bad").await;
    let conn = state.pool.get().await.unwrap();
    seed_exhibition(&conn, user_id).await;

    let base = "/api/v2/creators/showcase";
    let (status, first) = send(&state, get(&format!("{base}?seed=3"), &token, &csrf)).await;
    assert_eq!(status, StatusCode::OK, "{first:?}");
    let next = first["next_page_token"]
        .as_str()
        .expect("more pages")
        .to_owned();

    for bad in ["garbage", "v1.3", "v1.3.x", "v9.3.4"] {
        let (status, body) = send(
            &state,
            get(&format!("{base}?page_token={bad}"), &token, &csrf),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{bad}: {body:?}");
    }
    let mismatch = format!("{base}?seed=4&page_token={next}");
    let (status, body) = send(&state, get(&mismatch, &token, &csrf)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body:?}");
    let (status, body) = send(&state, get(&format!("{base}?seed=abc"), &token, &csrf)).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body:?}");

    // A token past the end is an empty last page, not an error.
    let (status, body) = send(
        &state,
        get(&format!("{base}?page_token=v1.3.999"), &token, &csrf),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert!(body["scenes"].as_array().unwrap().is_empty(), "{body:?}");
    assert!(body["next_page_token"].is_null(), "{body:?}");

    // With no seed and no token the server picks one and reports it.
    let (status, body) = send(&state, get(base, &token, &csrf)).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert!(body["seed"].as_u64().is_some(), "{body:?}");
    assert_eq!(body["scenes"].as_array().unwrap().len(), 2, "{body:?}");
}
