#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #5922 regression, reconciled with the #6346 cover contract: a series-mapping
//! commit persists the confirmed roster and may run only the bounded cover-only
//! provider batch — at most one `filter=id:...` request per 100 approved rows,
//! never one request per issue, and never deep metadata (deep fields stay
//! reserved for the exact-issue open or explicit Retry path). Lives in its own
//! test binary so `issue_identity.rs` stays within its file-size ratchet.
//! Hard-fails without `RUST_ROLL_TEST_DATABASE_URL`.

mod series_mapping_support;

use axum::http::StatusCode;
use comicpile_roll_service::outbound::RecordingFakeOutbound;
use serde_json::{json, Value};
use series_mapping_support as support;

const VOLUME_NAME: &str = "Batch Cover Roster";
const ISSUE_COUNT: i32 = 33;

#[tokio::test]
async fn series_mapping_commit_uses_one_batched_cover_request_for_a_large_roster() {
    let numbers: Vec<String> = (1..=ISSUE_COUNT).map(|number| number.to_string()).collect();
    let number_refs: Vec<&str> = numbers.iter().map(String::as_str).collect();
    let ctx = support::setup_mapping("batch5922", VOLUME_NAME, &number_refs).await;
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

    // Artless roster: every approved row is a hydration target, so the commit's
    // whole provider pass fits one 100-id chunk.
    let volume_id = format!("5922-batch-{}", support::unique_suffix());
    let roster: Vec<Value> = (0..ISSUE_COUNT as usize)
        .map(|index| {
            let number = (index + 1).to_string();
            let provider_id = 600_000 + index + 1;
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
        support::volume_fixture(&volume_id, VOLUME_NAME, 1992, ISSUE_COUNT),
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

    // The reset guard held by setup() serializes the process-wide API key, and
    // this restore puts back any pre-existing value even if an assert fails.
    let previous_key = std::env::var("COMICVINE_API_KEY").ok();
    std::env::set_var("COMICVINE_API_KEY", "TESTKEY123");
    let fake = ctx
        .state
        .outbound
        .as_any()
        .downcast_ref::<RecordingFakeOutbound>()
        .expect("test state installs the recording fake");
    let calls_before = fake.calls().len();
    assert_eq!(
        calls_before, 0,
        "the fixture-backed preview must not call the provider"
    );

    let (status, committed) = support::post_json(
        &ctx.state,
        &ctx.token,
        &ctx.csrf,
        "/api/v2/series-mapping-commits",
        json!({
            "preview_token": preview["preview_token"],
            "idempotency_key": "qa-5922-no-fanout",
            "approved_row_ids": approved,
        }),
    )
    .await;
    match previous_key {
        Some(value) => std::env::set_var("COMICVINE_API_KEY", value),
        None => std::env::remove_var("COMICVINE_API_KEY"),
    }
    assert_eq!(status, StatusCode::OK, "{committed}");
    assert_eq!(
        support::confirmed_ids(&committed).len(),
        ISSUE_COUNT as usize,
        "{committed}"
    );

    // #5922 contract: the commit's only provider pass is the bounded cover-only
    // batch. 33 ids fit one 100-id chunk, so there is at most one request, it
    // must carry every approved id in a single filter=id list, and it must ask
    // only for id+image (never deep metadata).
    let calls = fake.calls();
    assert!(
        calls.len() <= 1,
        "committing 33 issues must use at most one batched cover request, never one per issue: {calls:?}"
    );
    if let Some(call) = calls.first() {
        assert!(
            call.path.contains("filter=id:"),
            "the single commit request must be the batched id filter: {}",
            call.path
        );
        assert!(
            call.path.contains("field_list=id,image"),
            "the commit batch is cover-only, never deep metadata: {}",
            call.path
        );
        for number in 1..=ISSUE_COUNT {
            let id = (600_000 + number).to_string();
            assert!(
                call.path.contains(&id),
                "the batch must cover every approved id (missing {id}): {}",
                call.path
            );
        }
    }

    // Every confirmed identity stores only the lightweight roster metadata.
    let conn = ctx.state.pool.get().await.unwrap();
    let has_deep_metadata: bool = conn
        .query_one(
            "SELECT EXISTS (
                SELECT 1 FROM issue_external_identity_mappings m
                JOIN external_identities e ON e.id = m.external_identity_id
                WHERE m.issue_id = ANY($1::integer[])
                  AND (jsonb_array_length(
                           COALESCE(e.metadata_json::jsonb->'creator_credits', '[]'::jsonb)) > 0
                       OR e.metadata_json::jsonb ? 'deep_metadata_refreshed_at'))",
            &[&ctx.issue_ids],
        )
        .await
        .unwrap()
        .get(0);
    assert!(
        !has_deep_metadata,
        "bulk import must not store hydrated credits or a deep-fetch timestamp"
    );

    support::clear_roster(&volume_id);
}
