#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Wire-budget and parity regressions for `GET /api/v2/creators/showcase`
//! (#8355, ADR R8/R9): on a 1,000-series fixture the initial and subsequent
//! pages transfer at most 100,000 database wire bytes (warm; the cold first
//! read is measured and reported separately, and zero is unmeasured, never
//! a pass), unrelated library growth does not increase the same page's
//! transfer, and the seeded traversal still reaches every eligible creator
//! exactly once with honest full-population statistics. The counting pool
//! below is local to this suite: the shared counting-connector harness is
//! owned by #8358, and the production TLS-only counter never sees the plain
//! disposable test database (it would log a misleading zero).
//! Requires `RUST_ROLL_TEST_DATABASE_URL` and hard-fails without it.

#[allow(dead_code)]
mod creators_showcase_bounded_support;
#[allow(dead_code)]
mod creators_showcase_support;

use axum::http::StatusCode;
use comicpile_roll_service::test_support;
use creators_showcase_bounded_support::counting_state;
use creators_showcase_support::*;

/// ADR R8 budget asserted by this suite.
const WIRE_BUDGET: u64 = 100_000;

fn assert_wire_budget(scenario: &str, bytes: u64) {
    assert!(
        bytes > 0,
        "{scenario}: 0 database wire bytes measured; an unmeasured result \
         cannot pass a budget test"
    );
    assert!(
        bytes <= WIRE_BUDGET,
        "{scenario}: {bytes} database wire bytes exceed the {WIRE_BUDGET}-byte \
         R8 budget on the 1,000-series fixture"
    );
}

/// `count` unrelated rated-but-uncredited series in two bulk statements:
/// growth the old full-library read transferred wholesale.
async fn seed_bulk_series(conn: &Conn, user_id: i32, prefix: &str, count: i64) {
    let rows = conn
        .query(
            "WITH th AS (INSERT INTO threads (title, issues_remaining, queue_position, status, user_id) \
             SELECT $2 || ' ' || g::text, 0, 1, 'active', $1 FROM generate_series(1, $3::bigint) g \
             RETURNING id), \
             iss AS (INSERT INTO issues (thread_id, issue_number, status, created_at, position) \
             SELECT id, '1', 'read', NOW(), 1 FROM th RETURNING thread_id, id) \
             INSERT INTO events (type, timestamp, thread_id, issue_id, rating, user_id) \
             SELECT 'rate', NOW(), thread_id, id, 4.0, $1 FROM iss RETURNING id",
            &[&user_id, &prefix, &count],
        )
        .await
        .unwrap();
    assert_eq!(rows.len() as i64, count, "bulk series seeded");
}

#[tokio::test]
async fn showcase_pages_stay_within_wire_budget_on_thousand_series_fixture() {
    let (state, meter) = counting_state().await;
    let _guard = test_support::reset_for_test(&state).await;
    let username = format!(
        "showcase-bounded-{}-{}",
        std::process::id(),
        unique_suffix()
    );
    let (token, csrf, user_id) = register_user(&state, &username).await;
    let conn = state.pool.get().await.unwrap();
    // Twelve eligible creators, six rated issues each, distinct covers.
    for creator_id in 100..112i64 {
        let ratings: Vec<f64> = match creator_id {
            100 => vec![5.0, 5.0, 4.5, 4.5, 4.0, 4.0],
            101 => vec![3.5; 6],
            _ => vec![4.0; 6],
        };
        seed_rated_series(
            &conn,
            user_id,
            &format!("Bounded {creator_id}"),
            creator_id,
            &format!("Bounded Writer {creator_id}"),
            &ratings,
        )
        .await;
    }
    // One manual-credit creator (typed cover identity, no typed person
    // credits, thread manual credits as the fallback source): six rated
    // issues with usable covers must exhibit under the manual creator id.
    let manual_thread = thread(
        &conn,
        user_id,
        "Manual Series",
        Some(serde_json::json!([
            {"name": "Manual Writer", "roles": ["writer"]}
        ])),
    )
    .await;
    for number in 1..=6i32 {
        let manual_issue = issue(
            &conn,
            manual_thread,
            &number.to_string(),
            number,
            "read",
        )
        .await;
        credit_identity_with_cover(
            &conn,
            manual_issue,
            &format!("cv-manual-{number}"),
            serde_json::json!([]),
            &fixture_cover_url(&format!("manual-{number}.jpg")),
        )
        .await;
        rate(&conn, user_id, manual_thread, manual_issue, 4.0).await;
    }
    // 988 unrelated series: 1,000 series in all (988 bulk + 12 credited +
    // the manual thread), 1,066 rated issues.
    seed_bulk_series(&conn, user_id, "Bulk", 988).await;
    drop(conn);
    analyze_showcase_fixture().await;

    let first_path = "/api/v2/creators/showcase?seed=7";
    // Cold read (first measured request): reported, never asserted as warm.
    let ((status, _cold_body), cold) = meter
        .measure(send(&state, get(first_path, &token, &csrf)))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert!(cold > 0, "cold read must be measured, got {cold}");
    eprintln!("#8355 showcase fixture=1000 series: cold={cold}");

    // Warm initial page.
    let ((status, first), warm) = meter
        .measure(send(&state, get(first_path, &token, &csrf)))
        .await;
    assert_eq!(status, StatusCode::OK, "{first:?}");
    assert_wire_budget("warm initial page", warm);
    eprintln!("#8355 showcase fixture=1000 series: warm_initial={warm}");
    let scenes = first["scenes"].as_array().expect("scenes");
    assert_eq!(scenes.len(), 2, "{first:?}");
    for scene in scenes {
        assert_eq!(scene["ratings_count"], 6, "{scene:?}");
        assert_eq!(
            scene["coverage"]["rated_issues_total"], 1066,
            "72 typed credited + 6 manual credited + 988 bulk rated: {scene:?}"
        );
        assert_eq!(
            scene["coverage"]["rated_issues_with_creator_metadata"], 78,
            "{scene:?}"
        );
        assert_eq!(scene["coverage"]["ratings_complete"], false, "{scene:?}");
        let covers: Vec<&str> = scene["issues"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|issue| issue["cover_url"].as_str())
            .collect();
        let mut distinct = covers.clone();
        distinct.sort();
        distinct.dedup();
        assert_eq!(covers.len(), distinct.len(), "no duplicate covers: {scene:?}");
    }

    // Warm subsequent page.
    let next = first["next_page_token"]
        .as_str()
        .expect("more pages")
        .to_owned();
    let ((status, second), warm_second) = meter
        .measure(send(
            &state,
            get(
                &format!("/api/v2/creators/showcase?page_token={next}"),
                &token,
                &csrf,
            ),
        ))
        .await;
    assert_eq!(status, StatusCode::OK, "{second:?}");
    assert_wire_budget("warm subsequent page", warm_second);
    eprintln!("#8355 showcase fixture=1000 series: warm_second={warm_second}");
    assert_eq!(second["scenes"].as_array().unwrap().len(), 2, "{second:?}");
    let mut overlapped = scene_keys(&first);
    overlapped.extend(scene_keys(&second));
    let mut deduped = overlapped.clone();
    deduped.sort();
    deduped.dedup();
    assert_eq!(overlapped.len(), deduped.len(), "pages never repeat a creator");

    // Parity: the full seeded traversal reaches every eligible creator
    // exactly once with honest full-population statistics.
    let pages = showcase_pages(&state, &token, &csrf, 7).await;
    assert_eq!(pages.len(), 7, "13 creators at two scenes a page: {pages:?}");
    let mut reached: Vec<String> = pages.iter().flat_map(scene_keys).collect();
    reached.sort();
    let mut expected: Vec<String> = (100..112).map(|id| format!("creator:{id}")).collect();
    let manual_key = reached
        .iter()
        .find(|key| !expected.contains(key))
        .expect("the manual creator's key")
        .clone();
    expected.push(manual_key);
    expected.sort();
    assert_eq!(reached, expected, "every eligible creator exactly once");
    let manual_scene = pages
        .iter()
        .flat_map(|page| page["scenes"].as_array().unwrap().iter())
        .find(|scene| scene["display_name"] == "Manual Writer")
        .expect("manual creator exhibits");
    assert_eq!(manual_scene["ratings_count"], 6, "{manual_scene:?}");
    assert_eq!(
        manual_scene["credited_roles"],
        serde_json::json!(["writer"]),
        "{manual_scene:?}"
    );
    for page in &pages {
        for key in ["creator:100", "creator:101"] {
            if scene_keys(page).iter().any(|scene| scene == key) {
                let scene = scene_for(page, key);
                assert_eq!(scene["ratings_count"], 6, "{scene:?}");
                assert_eq!(scene["credited_roles"], serde_json::json!(["writer"]), "{scene:?}");
            }
        }
    }
    let page100 = pages
        .iter()
        .find(|page| scene_keys(page).iter().any(|key| key == "creator:100"))
        .unwrap();
    assert_eq!(scene_for(page100, "creator:100")["average_rating"], 4.5);
    let page101 = pages
        .iter()
        .find(|page| scene_keys(page).iter().any(|key| key == "creator:101"))
        .unwrap();
    assert_eq!(scene_for(page101, "creator:101")["average_rating"], 3.5);

    // Unrelated growth: 1,000 more bulk series must not increase the same
    // page's transfer, and the page itself is unchanged.
    let conn = state.pool.get().await.unwrap();
    seed_bulk_series(&conn, user_id, "Growth", 1000).await;
    drop(conn);
    analyze_showcase_fixture().await;
    let ((status, grown), grown_bytes) = meter
        .measure(send(&state, get(first_path, &token, &csrf)))
        .await;
    assert_eq!(status, StatusCode::OK, "{grown:?}");
    assert_wire_budget("grown-library initial page", grown_bytes);
    assert!(
        grown_bytes <= warm,
        "unrelated growth increased transfer: warm={warm} grown={grown_bytes}"
    );
    eprintln!("#8355 showcase after growth to 2000 series: warm_initial={warm} grown={grown_bytes}");
    assert_eq!(scene_keys(&grown), scene_keys(&first), "{grown:?}");

    // Ownership: another reader's traversal is one empty page.
    let (token_b, csrf_b, _user_b) = register_extra_user(&state, "showcase-bounded-b").await;
    let (status, body_b) = send(&state, get(first_path, &token_b, &csrf_b)).await;
    assert_eq!(status, StatusCode::OK, "{body_b:?}");
    assert!(body_b["scenes"].as_array().unwrap().is_empty(), "{body_b:?}");
    assert!(
        body_b["fallback"]["issues"].as_array().unwrap().is_empty(),
        "{body_b:?}"
    );
}
