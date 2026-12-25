#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Queue maintenance projection regressions for mixed-volume thread membership
//! (#6346 / #6345).
//!
//! Identity existence comes from persisted confirmed mappings, while the cover
//! comes from the canonical ComicVine metadata projection. A thread may hold
//! issues from several provider volumes, and a confirmed non-ComicVine identity
//! is still mapped. Hard-fails without `RUST_ROLL_TEST_DATABASE_URL`.

mod series_mapping_support;

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::router;
use serde_json::{json, Value};
use series_mapping_support as support;
use tower::ServiceExt;
#[path = "support/comicvine_fixture_id.rs"]
mod comicvine_fixture_id;
use comicvine_fixture_id::comicvine_fixture_id;

async fn get_json(ctx: &support::Ctx, uri: &str) -> (StatusCode, Value) {
    let response = router(ctx.state.clone())
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(uri)
                .header(header::AUTHORIZATION, format!("Bearer {}", ctx.token))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 256 * 1024).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

fn titles(body: &Value) -> Vec<String> {
    body["threads"]
        .as_array()
        .unwrap()
        .iter()
        .map(|thread| thread["title"].as_str().unwrap().to_owned())
        .collect()
}

fn row<'a>(body: &'a Value, title: &str) -> &'a Value {
    body["threads"]
        .as_array()
        .unwrap()
        .iter()
        .find(|thread| thread["title"] == title)
        .unwrap_or_else(|| panic!("missing thread {title}: {body:?}"))
}

async fn confirm_identity(
    ctx: &support::Ctx,
    issue_id: i32,
    provider: &str,
    external_id: &str,
    cover_url: Option<&str>,
) {
    let metadata = match cover_url {
        Some(url) => json!({"image": {"original_url": url}}),
        None => json!({"issue_number": "1", "image": {"original_url": ""}}),
    };
    let connection = ctx.state.pool.get().await.unwrap();
    let identity: i32 = connection
        .query_one(
            "INSERT INTO external_identities (provider, entity_type, external_id, metadata_json,
                                              created_at, updated_at)
             VALUES ($1, 'issue', $2, $3, NOW(), NOW()) RETURNING id",
            &[&provider, &comicvine_fixture_id(external_id), &metadata],
        )
        .await
        .unwrap()
        .get(0);
    connection
        .execute(
            "INSERT INTO issue_external_identity_mappings
                (issue_id, external_identity_id, status, created_at, updated_at, evidence_json)
             VALUES ($1, $2, 'confirmed', NOW(), NOW(), '{}'::json)",
            &[&issue_id, &identity],
        )
        .await
        .unwrap();
}

#[tokio::test]
async fn mixed_volume_thread_with_all_covers_has_zero_missing_cover_count() {
    let ctx = support::setup_mapping(
        "mixedvol",
        "Mixed Volume Covers",
        &["1", "2", "3", "4", "5"],
    )
    .await;
    for (index, issue_id) in ctx.issue_ids.iter().enumerate() {
        confirm_identity(
            &ctx,
            *issue_id,
            "comicvine",
            &format!("mixed-volume-{}", index + 1),
            Some(&format!(
                "https://cv.example/mixed-volume-{}.jpg",
                index + 1
            )),
        )
        .await;
    }
    // Frontier, progress and rating must survive the browse read unchanged.
    {
        let connection = ctx.state.pool.get().await.unwrap();
        connection
            .execute(
                "UPDATE threads
                 SET total_issues = $2, next_unread_issue_id = $3,
                     reading_progress = 'in_progress', last_rating = 4.5
                 WHERE id = $1",
                &[
                    &ctx.thread_id,
                    &(ctx.issue_ids.len() as i32),
                    &ctx.issue_ids[2],
                ],
            )
            .await
            .unwrap();
    }
    let before = ctx
        .state
        .pool
        .get()
        .await
        .unwrap()
        .query_one(
            "SELECT title, queue_position, reading_progress, last_rating
             FROM threads WHERE id = $1",
            &[&ctx.thread_id],
        )
        .await
        .unwrap();
    let before_issues = ctx
        .state
        .pool
        .get()
        .await
        .unwrap()
        .query(
            "SELECT id, status, position FROM issues WHERE thread_id = $1 ORDER BY position",
            &[&ctx.thread_id],
        )
        .await
        .unwrap();

    let (status, missing) = get_json(&ctx, "/api/v2/threads?browse=missing_cover").await;
    assert_eq!(status, StatusCode::OK, "{missing}");
    assert!(!titles(&missing)
        .iter()
        .any(|title| title == "Mixed Volume Covers"));

    let (status, all) = get_json(&ctx, "/api/v2/threads").await;
    assert_eq!(status, StatusCode::OK, "{all}");
    let mixed = row(&all, "Mixed Volume Covers");
    assert_eq!(
        mixed["maintenance"]["missing_cover_issue_count"].as_i64(),
        Some(0)
    );
    assert_eq!(
        mixed["maintenance"]["mapped_missing_cover_count"].as_i64(),
        Some(0)
    );
    assert_eq!(
        mixed["maintenance"]["unmapped_issue_count"].as_i64(),
        Some(0)
    );
    // The health projection counts every persisted confirmed mapping, exactly
    // like the maintenance summary above it.
    let health = &mixed["comicvine_mapping"];
    assert_eq!(health["tracked_issue_count"].as_i64(), Some(5), "{health}");
    assert_eq!(
        health["confirmed_issue_count"].as_i64(),
        Some(5),
        "{health}"
    );
    assert_eq!(health["needs_mapping_count"].as_i64(), Some(0), "{health}");
    // Each issue keeps its own provider volume cover; the series cover is the
    // next-unread issue's, not a single thread-level volume.
    assert_eq!(
        mixed["series_cover_image_url"].as_str(),
        Some("https://cv.example/mixed-volume-3.jpg")
    );

    let after = ctx
        .state
        .pool
        .get()
        .await
        .unwrap()
        .query_one(
            "SELECT title, queue_position, reading_progress, last_rating
             FROM threads WHERE id = $1",
            &[&ctx.thread_id],
        )
        .await
        .unwrap();
    assert_eq!(after.get::<_, String>(0), before.get::<_, String>(0));
    assert_eq!(after.get::<_, i32>(1), before.get::<_, i32>(1));
    assert_eq!(
        after.get::<_, Option<String>>(2),
        before.get::<_, Option<String>>(2)
    );
    assert_eq!(
        after.get::<_, Option<f64>>(3),
        before.get::<_, Option<f64>>(3)
    );
    let after_issues = ctx
        .state
        .pool
        .get()
        .await
        .unwrap()
        .query(
            "SELECT id, status, position FROM issues WHERE thread_id = $1 ORDER BY position",
            &[&ctx.thread_id],
        )
        .await
        .unwrap();
    let read = |rows: &[tokio_postgres::Row]| -> Vec<(i32, String, i32)> {
        rows.iter()
            .map(|row| (row.get(0), row.get(1), row.get(2)))
            .collect()
    };
    assert_eq!(read(&after_issues), read(&before_issues));
}

#[tokio::test]
async fn non_comicvine_confirmed_mapping_is_mapped_but_still_needs_a_cover() {
    let ctx = support::setup_mapping("otherprovider", "Other Provider Mapped", &["1"]).await;
    confirm_identity(&ctx, ctx.issue_ids[0], "metron", "metron-1", None).await;
    {
        let connection = ctx.state.pool.get().await.unwrap();
        connection
            .execute(
                "UPDATE threads SET total_issues = 1 WHERE id = $1",
                &[&ctx.thread_id],
            )
            .await
            .unwrap();
    }

    let (status, unmapped) = get_json(&ctx, "/api/v2/threads?browse=unmapped").await;
    assert_eq!(status, StatusCode::OK, "{unmapped}");
    assert!(!titles(&unmapped)
        .iter()
        .any(|title| title == "Other Provider Mapped"));

    let (status, missing) = get_json(&ctx, "/api/v2/threads?browse=missing_cover").await;
    assert_eq!(status, StatusCode::OK, "{missing}");
    let maintenance = &row(&missing, "Other Provider Mapped")["maintenance"];
    assert_eq!(maintenance["unmapped_issue_count"].as_i64(), Some(0));
    assert_eq!(maintenance["mapped_missing_cover_count"].as_i64(), Some(1));
    assert_eq!(maintenance["missing_cover_issue_count"].as_i64(), Some(1));
    assert_eq!(
        maintenance["affected_issues"][0]["has_confirmed_identity"].as_bool(),
        Some(true)
    );

    // The health projection must agree with the maintenance list: a confirmed
    // non-ComicVine mapping is mapped, not "needs mapping" (#6346).
    let (status, all) = get_json(&ctx, "/api/v2/threads").await;
    assert_eq!(status, StatusCode::OK, "{all}");
    let health = &row(&all, "Other Provider Mapped")["comicvine_mapping"];
    assert_eq!(health["tracked_issue_count"].as_i64(), Some(1), "{health}");
    assert_eq!(
        health["confirmed_issue_count"].as_i64(),
        Some(1),
        "health must count every confirmed mapping, not only ComicVine ones: {health}"
    );
    assert_eq!(
        health["needs_mapping_count"].as_i64(),
        Some(0),
        "health must agree with maintenance.unmapped_issue_count: {health}"
    );
}

#[tokio::test]
async fn retired_annual_and_misplaced_mapped_issue_are_not_counted() {
    // Production thread 102 retained a merged annual; thread 305 retained
    // confirmed duplicates with incomplete metadata from an older volume.
    let ctx = support::setup_mapping("retiredhealth", "Retired Health", &["1", "2", "3"]).await;
    confirm_identity(&ctx, ctx.issue_ids[0], "comicvine", "active-health-1", None).await;
    confirm_identity(
        &ctx,
        ctx.issue_ids[2],
        "comicvine",
        "retired-health-3",
        Some("https://cv.example/retired.jpg"),
    )
    .await;
    {
        let connection = ctx.state.pool.get().await.unwrap();
        connection
            .execute(
                "UPDATE external_identities SET metadata_json = $2
                 WHERE provider = 'comicvine' AND external_id = $1",
                &[
                    &comicvine_fixture_id("active-health-1"),
                    // Complete roster fields, as a ComicVine import stores
                    // them: the typed row needs the volume id (#7878).
                    &json!({"issue_number":"1","volume":{"id":4050,"name":"Retired Health"}}),
                ],
            )
            .await
            .unwrap();
        connection
            .execute(
                "UPDATE issues SET merged_into_issue_id = $1, merged_at = now()
                 WHERE id = ANY($2::int[])",
                &[&ctx.issue_ids[0], &&ctx.issue_ids[1..]],
            )
            .await
            .unwrap();
        connection
            .execute(
                "UPDATE threads SET total_issues = 1, issues_remaining = 1,
                     next_unread_issue_id = $2 WHERE id = $1",
                &[&ctx.thread_id, &ctx.issue_ids[0]],
            )
            .await
            .unwrap();
    }

    let (status, all) = get_json(&ctx, "/api/v2/threads").await;
    assert_eq!(status, StatusCode::OK, "{all}");
    let thread = row(&all, "Retired Health");
    let health = &thread["comicvine_mapping"];
    assert_eq!(health["tracked_issue_count"].as_i64(), Some(1), "{health}");
    assert_eq!(
        health["confirmed_issue_count"].as_i64(),
        Some(1),
        "{health}"
    );
    assert_eq!(health["needs_mapping_count"].as_i64(), Some(0), "{health}");
    assert_eq!(
        health["metadata_missing_count"].as_i64(),
        Some(0),
        "{health}"
    );
    assert_eq!(
        thread["maintenance"]["unmapped_issue_count"].as_i64(),
        Some(0)
    );
    assert_eq!(
        thread["maintenance"]["missing_cover_issue_count"].as_i64(),
        Some(1)
    );
    assert!(thread["series_cover_image_url"].is_null(), "{thread}");
    let (status, unmapped) = get_json(&ctx, "/api/v2/threads?browse=unmapped").await;
    assert_eq!(status, StatusCode::OK, "{unmapped}");
    assert!(!titles(&unmapped)
        .iter()
        .any(|title| title == "Retired Health"));
}
