#![allow(clippy::unwrap_used, clippy::expect_used)]
//! DB-backed regressions for shared preview facts on CBL source rows (#7359).
//!
//! Two Green Lantern orders must be told apart before either is opened: each
//! row carries up to three distinct safe catalog covers in source order and
//! its declared publication year range. Nothing is invented: a list with no
//! matched art or no years keeps an empty strip and no range, a repeated image
//! appears once, and an unsafe or empty URL never takes a slot.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{config::Config, router, test_support, AppState};
use serde_json::Value;
use std::sync::Arc;
use tower::ServiceExt;

async fn setup() -> (Arc<AppState>, String, tokio::sync::MutexGuard<'static, ()>) {
    let url = test_support::database_url().await;
    let state = Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some(test_support::TEST_JWT_SECRET.into()),
            "RUST_ROLL_POOL_SIZE" => Some("2".into()),
            // Fixture-only budget (cf. #7068): register runs a debug-build
            // bcrypt hash inside the request budget, which can exceed the
            // production timeouts under CI parallel load.
            "RUST_ROLL_POOL_TIMEOUT_MS" => Some("10000".into()),
            "RUST_ROLL_REQUEST_TIMEOUT_MS" => Some("30000".into()),
            _ => None,
        })
        .unwrap(),
    ));
    let guard = test_support::reset_for_test(&state).await;

    let suffix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let username = format!("cbl-preview-7359-{suffix}");
    let (token, _csrf, _id) =
        comicpile_roll_service::test_support::seeded_user::seed_user(&state, &username).await;

    seed_catalog(&state).await;
    (state, token, guard)
}

async fn send(state: &Arc<AppState>, request: Request<Body>) -> (StatusCode, Value) {
    let response = router(state.clone()).oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

async fn get(state: &Arc<AppState>, token: &str, uri: &str) -> (StatusCode, Value) {
    send(
        state,
        Request::builder()
            .method("GET")
            .uri(uri)
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .body(Body::empty())
            .unwrap(),
    )
    .await
}

async fn seed_catalog(state: &Arc<AppState>) {
    let conn = state.pool.get().await.unwrap();
    let sql = String::from(
        "INSERT INTO cbl_sources (id, repository, revision_sha, synced_at, created_at, updated_at)
         VALUES (1, 'JoshCLWren/CBL-ReadingLists', 'rev-1', NOW(), NOW(), NOW());
         INSERT INTO cbl_source_lists
           (id, source_id, source_path, name, declared_issue_count, content_hash,
            revision_sha, active, created_at, updated_at)
         VALUES
           (1, 1, 'DC/Green Lantern by Geoff Johns.cbl', 'Green Lantern', 6, 'h-1', 'rev-1', TRUE, NOW(), NOW()),
           (2, 1, 'DC/Green Lantern (1990).cbl', 'Green Lantern', 1, 'h-2', 'rev-1', TRUE, NOW(), NOW()),
           (3, 1, 'DC/Unknown Order.cbl', 'Unknown Order', 1, 'h-3', 'rev-1', TRUE, NOW(), NOW());
         INSERT INTO external_identities
           (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
         SELECT n, 'comicvine', 'issue', '4000-' || n, '{}'::json, NOW(), NOW()
         FROM generate_series(1, 8) n;
         -- The normalize trigger already made the typed rows; set their art.
         UPDATE comicvine_issues ci SET cover_image_url = v.url
         FROM (VALUES
           (1, 1, '1', 'https://comicvine.test/gl-2005-1.jpg'),
           (2, 2, '2', 'javascript:alert(1)'),
           (3, 3, '3', ''),
           (4, 4, '4', 'https://comicvine.test/gl-2005-4.jpg'),
           (5, 5, '5', 'https://comicvine.test/gl-2005-1.jpg'),
           (6, 6, '6', 'https://comicvine.test/gl-2005-6.jpg'),
           (7, 7, '7', 'https://comicvine.test/gl-2005-7.jpg'),
           (8, 8, '48', 'https://comicvine.test/gl-1990-48.jpg')
         ) AS v(id, cv, num, url)
         WHERE ci.external_identity_id = v.id;
         INSERT INTO cbl_source_entries
           (id, list_id, \"position\", series_name, issue_number, volume_year,
            publication_year, external_issue_identity_id, created_at)
         VALUES
           -- Source positions start at 1, like the importer. Unsafe and empty
           -- art never takes a slot; the first eligible cover belongs to the
           -- second entry; a repeated image appears once; the strip stops at
           -- three; an unmatched entry still counts toward the year range.
           (1, 1, 1, 'Green Lantern Rebirth', '1', 2004, 2004, 2, NOW()),
           (2, 1, 2, 'Green Lantern', '1', 2005, 2005, 1, NOW()),
           (3, 1, 3, 'Green Lantern', '3', 2005, 2005, 3, NOW()),
           (4, 1, 4, 'Green Lantern', '4', 2005, 2005, 5, NOW()),
           (5, 1, 5, 'Green Lantern', '4', 2005, 2006, 4, NOW()),
           (6, 1, 6, 'Green Lantern', '6', 2005, 2006, 6, NOW()),
           (7, 1, 7, 'Green Lantern', '7', 2005, 2007, 7, NOW()),
           (8, 1, 8, 'Green Lantern', '67', 2011, 2013, NULL, NOW()),
           (9, 2, 1, 'Green Lantern', '48', 1990, 1994, 8, NOW()),
           -- No years and no matched art: no range and an empty strip.
           (10, 3, 1, 'Mystery', '1', NULL, NULL, NULL, NOW());",
    );
    conn.batch_execute(&sql).await.unwrap();
}

fn row<'a>(body: &'a Value, source_path: &str) -> &'a Value {
    body["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["source_path"] == source_path)
        .unwrap_or_else(|| panic!("{source_path} missing from {body}"))
}

fn cover_urls(item: &Value) -> Vec<&str> {
    // An empty strip is omitted from the row, never filled.
    item.get("preview_covers")
        .map_or(&[][..], |covers| covers.as_array().unwrap().as_slice())
        .iter()
        .map(|cover| cover["cover_image_url"].as_str().unwrap())
        .collect()
}

#[tokio::test]
async fn source_rows_carry_distinct_safe_covers_and_declared_years() {
    let (state, token, _guard) = setup().await;
    let (status, body) = get(&state, &token, "/api/v2/cblSources?filter=all&page_size=50").await;
    assert_eq!(status, StatusCode::OK, "{body}");

    let johns = row(&body, "DC/Green Lantern by Geoff Johns.cbl");
    assert_eq!(
        cover_urls(johns),
        [
            "https://comicvine.test/gl-2005-1.jpg",
            "https://comicvine.test/gl-2005-4.jpg",
            "https://comicvine.test/gl-2005-6.jpg",
        ]
    );
    let positions: Vec<i64> = johns["preview_covers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|cover| cover["position"].as_i64().unwrap())
        .collect();
    // pos 4 repeats pos 2's image, so the second distinct cover is pos 5.
    assert_eq!(positions, [2, 5, 6]);
    let first = &johns["preview_covers"][0];
    assert_eq!(first["position"], 2);
    assert_eq!(first["series_name"], "Green Lantern");
    assert_eq!(first["issue_number"], "1");
    assert_eq!(
        (johns["year_start"].clone(), johns["year_end"].clone()),
        (2004.into(), 2013.into())
    );

    // The second order with the same title is distinguishable by its own data.
    let older = row(&body, "DC/Green Lantern (1990).cbl");
    assert_eq!(cover_urls(older), ["https://comicvine.test/gl-1990-48.jpg"]);
    assert_eq!(
        (older["year_start"].clone(), older["year_end"].clone()),
        (1994.into(), 1994.into())
    );

    let unknown = row(&body, "DC/Unknown Order.cbl");
    assert!(unknown.get("preview_covers").is_none(), "{unknown}");
    assert!(unknown["year_start"].is_null() && unknown["year_end"].is_null());
}

#[tokio::test]
async fn folder_browse_rows_carry_the_same_preview_facts() {
    let (state, token, _guard) = setup().await;
    for uri in [
        "/api/v2/cblSources?filter=folder:DC&page_size=50",
        "/api/v1/issue-identity/cbl-sources/browse?folder=DC&page_size=50",
    ] {
        let (status, body) = get(&state, &token, uri).await;
        assert_eq!(status, StatusCode::OK, "{uri}: {body}");
        let johns = row(&body, "DC/Green Lantern by Geoff Johns.cbl");
        assert_eq!(cover_urls(johns).len(), 3, "{uri}");
        assert_eq!(johns["year_end"], 2013, "{uri}");
    }
}
