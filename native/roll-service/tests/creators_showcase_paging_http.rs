#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Paging regressions for `GET /api/v2/creators/showcase` (#6867, floors per
//! #7223): one seed fixes a shuffled order of every eligible creator,
//! `next_page_token` walks it four scenes at a time, and the traversal
//! reaches each creator with usable art exactly once before the token runs
//! out. Covers tied scores, issues shared between creators, bounds, owner
//! scope and bad tokens. Creators below the six-rated-issue floor and a
//! covered creator below the six-distinct-cover floor never enter the
//! traversal. Requires `RUST_ROLL_TEST_DATABASE_URL` and hard-fails without it.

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

#[tokio::test]
async fn showcase_pages_reach_every_covered_creator_once_per_seed() {
    let (state, token, csrf, user_id, _guard) = setup_user("showcase-paging").await;
    let (token_b, csrf_b, _user_b) = register_extra_user(&state, "showcase-paging-b").await;
    let conn = state.pool.get().await.unwrap();
    let expected = seed_exhibition(&conn, user_id).await;

    let pages = showcase_pages(&state, &token, &csrf, 11).await;
    assert_eq!(
        pages.len(),
        4,
        "14 creators at four scenes a page: {pages:?}"
    );
    for page in &pages {
        let scenes = page["scenes"].as_array().unwrap();
        assert!(!scenes.is_empty() && scenes.len() <= 4, "{page:?}");
        for scene in scenes {
            let issues = scene["issues"].as_array().unwrap();
            assert!(!issues.is_empty() && issues.len() <= 8, "{scene:?}");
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

    // The same seed repeats the same order; some other seed changes it.
    assert_eq!(
        traversal(&showcase_pages(&state, &token, &csrf, 11).await),
        order
    );
    let mut varied = false;
    for seed in 12..20 {
        if traversal(&showcase_pages(&state, &token, &csrf, seed).await) != order {
            varied = true;
            break;
        }
    }
    assert!(varied, "a different seed can vary the order");

    // Owner scope: another reader's traversal is one empty page.
    let other = showcase_pages(&state, &token_b, &csrf_b, 11).await;
    assert_eq!(other.len(), 1, "{other:?}");
    assert!(other[0]["scenes"].as_array().unwrap().is_empty());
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
    assert_eq!(body["scenes"].as_array().unwrap().len(), 4, "{body:?}");
}
