#![allow(clippy::unwrap_used, clippy::expect_used)]
//! DB-backed regression for a partial series-mapping commit (#6346).
//!
//! 100 approved rows: 99 carry provider artwork, one does not. Every identity
//! must persist, all 99 covers must become readable through the Queue
//! maintenance projection (which therefore drops by exactly 99), and the one
//! artless issue must be reported with its own reason instead of failing the
//! commit. Hard-fails without `RUST_ROLL_TEST_DATABASE_URL`.

mod series_mapping_support;

use axum::{
    body::{to_bytes, Body},
    http::{header, HeaderMap, Request, StatusCode},
};
use bytes::Bytes;
use comicpile_roll_service::{outbound::RecordingFakeOutbound, router};
use serde_json::{json, Value};
use series_mapping_support as support;
use tower::ServiceExt;

const VOLUME_NAME: &str = "Cosmic Odyssey";
const ISSUE_COUNT: i32 = 100;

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
    let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

fn queue_thread(body: &Value) -> &Value {
    body["threads"]
        .as_array()
        .expect("queue rows")
        .iter()
        .find(|thread| thread["title"] == VOLUME_NAME)
        .unwrap_or_else(|| panic!("missing seeded thread: {body}"))
}

#[tokio::test]
async fn partial_commit_persists_every_identity_and_every_available_cover() {
    let numbers: Vec<String> = (1..=ISSUE_COUNT).map(|number| number.to_string()).collect();
    let number_refs: Vec<&str> = numbers.iter().map(String::as_str).collect();
    let ctx = support::setup_mapping("partialcover", VOLUME_NAME, &number_refs).await;
    {
        let connection = ctx.state.pool.get().await.unwrap();
        connection
            .execute(
                "UPDATE threads SET total_issues = $2, next_unread_issue_id = $3 WHERE id = $1",
                &[&ctx.thread_id, &ISSUE_COUNT, &ctx.issue_ids[0]],
            )
            .await
            .unwrap();
    }

    let volume_id = format!("6346-partial-{}", support::unique_suffix());
    let roster: Vec<Value> = (0..ISSUE_COUNT as usize)
        .map(|index| {
            let number = (index + 1).to_string();
            let provider_id = 10_000 + index + 1;
            let mut metadata = json!({
                "name": format!("Issue {number}"),
                "issue_number": number,
                "volume": {"id": volume_id},
            });
            // The last approved issue has no provider artwork at all.
            if index < 99 {
                metadata["image"] = json!({
                    "original_url": format!("https://cv.example/6346-{}.jpg", index + 1)
                });
            }
            json!({
                "issue_id": provider_id,
                "issue_number": number,
                "title": format!("Issue {number}"),
                "thread_id": null,
                "thread_title": null,
                "current_mapping_status": "unresolved",
                "provider": "comicvine",
                "external_id": provider_id.to_string(),
                "classification": "unresolved",
                "_roster_only": true,
                "_provider_metadata": metadata,
            })
        })
        .collect();
    comicpile_roll_service::test_support::install_test_volume_roster(
        &volume_id,
        support::volume_fixture(&volume_id, VOLUME_NAME, 1988, ISSUE_COUNT),
        roster,
    );

    let (status, preview) = support::post_json(
        &ctx.state,
        &ctx.token,
        &ctx.csrf,
        "/api/v2/seriesMappings:preview",
        json!({
            "origin_issue_id": ctx.issue_ids[0],
            "provider": "comicvine",
            "provider_series_external_id": volume_id,
            "scope_mode": "queue_thread_bootstrap",
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{preview}");
    assert_eq!(
        preview["counts"]["safe_exact_match"], ISSUE_COUNT,
        "{preview}"
    );
    let approved = support::default_selected_row_ids(&preview);
    assert_eq!(approved.len(), ISSUE_COUNT as usize, "{preview}");

    // Every issue starts artless. The 99 available covers must lower the
    // missing-cover count by exactly 99 and leave the artless issue alone.
    let (status, before_queue) = get_json(&ctx, "/api/v2/threads?browse=missing_cover").await;
    assert_eq!(status, StatusCode::OK, "{before_queue}");
    let before_missing = queue_thread(&before_queue)["maintenance"]["missing_cover_issue_count"]
        .as_i64()
        .unwrap();
    assert_eq!(before_missing, i64::from(ISSUE_COUNT), "{before_queue}");

    let previous_key = std::env::var("COMICVINE_API_KEY").ok();
    std::env::set_var("COMICVINE_API_KEY", "TESTKEY123");
    let fake = ctx
        .state
        .outbound
        .as_any()
        .downcast_ref::<RecordingFakeOutbound>()
        .expect("test state installs the recording fake");
    // The one missing cover gets one bounded exact-issue lookup; the provider
    // answers with no artwork, which is a row outcome rather than an error.
    fake.push_ok(
        StatusCode::OK,
        HeaderMap::new(),
        Bytes::from(json!({"status_code": 1, "results": []}).to_string()),
    );
    let (status, body) = support::post_json(
        &ctx.state,
        &ctx.token,
        &ctx.csrf,
        "/api/v2/series-mapping-commits",
        json!({
            "preview_token": preview["preview_token"],
            "idempotency_key": "partial-cover-key",
            "approved_row_ids": approved,
        }),
    )
    .await;
    match previous_key {
        Some(value) => std::env::set_var("COMICVINE_API_KEY", value),
        None => std::env::remove_var("COMICVINE_API_KEY"),
    }
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        support::confirmed_ids(&body).len(),
        ISSUE_COUNT as usize,
        "{body}"
    );
    assert!(
        body["refused_rows"].as_array().unwrap().is_empty(),
        "{body}"
    );
    let cover_outcomes = body["cover_outcomes"].as_array().unwrap();
    assert_eq!(cover_outcomes.len(), ISSUE_COUNT as usize, "{body}");
    assert_eq!(
        cover_outcomes
            .iter()
            .filter(|outcome| outcome["status"] == "saved")
            .count(),
        99,
        "{body}"
    );
    let unresolved: Vec<&Value> = cover_outcomes
        .iter()
        .filter(|outcome| outcome["status"] == "unresolved")
        .collect();
    assert_eq!(unresolved.len(), 1, "{body}");
    assert_eq!(unresolved[0]["reason_code"], "provider_has_no_artwork");
    assert_eq!(
        body["hydration_queued_issue_ids"],
        json!([unresolved[0]["issue_id"].clone()])
    );
    // Exactly one batched provider request for the one missing cover.
    assert_eq!(fake.calls().len(), 1);

    let connection = ctx.state.pool.get().await.unwrap();
    let mapping_count: i64 = connection
        .query_one(
            "SELECT count(*) FROM issue_external_identity_mappings m
             JOIN issues i ON i.id = m.issue_id
             WHERE i.thread_id = $1 AND m.status = 'confirmed'",
            &[&ctx.thread_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(mapping_count, i64::from(ISSUE_COUNT));
    let cover_count: i64 = connection
        .query_one(
            "SELECT count(*) FROM issue_external_identity_mappings m
             JOIN issues i ON i.id = m.issue_id
             JOIN external_identities e ON e.id = m.external_identity_id
             WHERE i.thread_id = $1 AND m.status = 'confirmed'
               AND COALESCE(e.metadata_json::jsonb->>'primary_image', '') <> ''",
            &[&ctx.thread_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(cover_count, 99);
    drop(connection);

    let (status, queue) = get_json(&ctx, "/api/v2/threads?browse=missing_cover").await;
    assert_eq!(status, StatusCode::OK, "{queue}");
    let thread = queue_thread(&queue);
    assert!(
        thread["series_cover_image_url"]
            .as_str()
            .is_some_and(|cover| cover.starts_with("https://cv.example/6346-")),
        "the committed cover is visible through the Queue row: {queue}"
    );
    assert_eq!(thread["maintenance"]["unmapped_issue_count"], 0, "{queue}");
    assert_eq!(
        thread["maintenance"]["mapped_missing_cover_count"], 1,
        "{queue}"
    );
    let after_missing = thread["maintenance"]["missing_cover_issue_count"]
        .as_i64()
        .unwrap();
    assert_eq!(after_missing, 1, "{queue}");
    assert_eq!(before_missing - after_missing, 99);

    support::clear_roster(&volume_id);
}

/// A provider that never answers must not become a lost commit (#6346): the
/// inline hydration budget caps the pre-write cover wait, so every approved
/// identity still persists and the artless rows report their own timeout
/// reason for the exact-issue retry path. 250 artless rows force three
/// 100-id cover chunks; without the budget they would outlast the request
/// deadline and the timeout middleware would cancel the handler before any
/// identity is written. Hard-fails without `RUST_ROLL_TEST_DATABASE_URL`.
#[tokio::test]
async fn slow_provider_never_loses_the_commit() {
    const COUNT: i32 = 250;
    let numbers: Vec<String> = (1..=COUNT).map(|number| number.to_string()).collect();
    let number_refs: Vec<&str> = numbers.iter().map(String::as_str).collect();
    let ctx = support::setup_mapping("slowprovider", VOLUME_NAME, &number_refs).await;
    {
        let connection = ctx.state.pool.get().await.unwrap();
        connection
            .execute(
                "UPDATE threads SET total_issues = $2, next_unread_issue_id = $3 WHERE id = $1",
                &[&ctx.thread_id, &COUNT, &ctx.issue_ids[0]],
            )
            .await
            .unwrap();
    }

    let volume_id = format!("6346-slow-{}", support::unique_suffix());
    let roster: Vec<Value> = (0..COUNT as usize)
        .map(|index| {
            let number = (index + 1).to_string();
            let provider_id = 30_000 + index + 1;
            json!({
                "issue_id": provider_id,
                "issue_number": number,
                "title": format!("Issue {number}"),
                "thread_id": null,
                "thread_title": null,
                "current_mapping_status": "unresolved",
                "provider": "comicvine",
                "external_id": provider_id.to_string(),
                "classification": "unresolved",
                "_roster_only": true,
                // No artwork anywhere: every row is a hydration target.
                "_provider_metadata": {
                    "name": format!("Issue {number}"),
                    "issue_number": number,
                    "volume": {"id": volume_id},
                },
            })
        })
        .collect();
    comicpile_roll_service::test_support::install_test_volume_roster(
        &volume_id,
        support::volume_fixture(&volume_id, VOLUME_NAME, 1988, COUNT),
        roster,
    );

    let (status, preview) = support::post_json(
        &ctx.state,
        &ctx.token,
        &ctx.csrf,
        "/api/v2/seriesMappings:preview",
        json!({
            "origin_issue_id": ctx.issue_ids[0],
            "provider": "comicvine",
            "provider_series_external_id": volume_id,
            "scope_mode": "queue_thread_bootstrap",
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{preview}");
    assert_eq!(preview["counts"]["safe_exact_match"], COUNT, "{preview}");
    let approved = support::default_selected_row_ids(&preview);
    assert_eq!(approved.len(), COUNT as usize, "{preview}");

    let previous_key = std::env::var("COMICVINE_API_KEY").ok();
    std::env::set_var("COMICVINE_API_KEY", "TESTKEY123");
    let fake = ctx
        .state
        .outbound
        .as_any()
        .downcast_ref::<RecordingFakeOutbound>()
        .expect("test state installs the recording fake");
    // Three chunks, three exchanges that never answer.
    fake.push_hang();
    fake.push_hang();
    fake.push_hang();
    let (status, body) = support::post_json(
        &ctx.state,
        &ctx.token,
        &ctx.csrf,
        "/api/v2/series-mapping-commits",
        json!({
            "preview_token": preview["preview_token"],
            "idempotency_key": "slow-provider-key",
            "approved_row_ids": approved,
        }),
    )
    .await;
    match previous_key {
        Some(value) => std::env::set_var("COMICVINE_API_KEY", value),
        None => std::env::remove_var("COMICVINE_API_KEY"),
    }
    // The commit is durable even though the provider hung: the request
    // deadline was never reached, so the handler answered instead of being
    // cancelled mid-hydration.
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        support::confirmed_ids(&body).len(),
        COUNT as usize,
        "every approved identity must persist despite the hanging provider: {body}"
    );
    let cover_outcomes = body["cover_outcomes"].as_array().unwrap();
    assert_eq!(cover_outcomes.len(), COUNT as usize, "{body}");
    assert!(
        cover_outcomes
            .iter()
            .all(|outcome| outcome["status"] == "unresolved"
                && outcome["reason_code"] == "hydration_timeout"),
        "each artless row reports its own timeout reason: {body}"
    );
    assert_eq!(
        body["hydration_queued_issue_ids"].as_array().unwrap().len(),
        COUNT as usize,
        "the timed-out rows queue for the bounded exact-issue retry path: {body}"
    );

    let connection = ctx.state.pool.get().await.unwrap();
    let mapping_count: i64 = connection
        .query_one(
            "SELECT count(*) FROM issue_external_identity_mappings m
              JOIN issues i ON i.id = m.issue_id
              WHERE i.thread_id = $1 AND m.status = 'confirmed'",
            &[&ctx.thread_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(mapping_count, i64::from(COUNT));

    support::clear_roster(&volume_id);
}
