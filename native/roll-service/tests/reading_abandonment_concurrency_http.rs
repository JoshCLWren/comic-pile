#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Concurrent-writer regression for Reading List abandonment (#6745):
//! an abandonment commit racing the sibling queue-exclusion writer.

mod reading_abandonment_support;

use axum::http::StatusCode;
use reading_abandonment_support::*;
use serde_json::json;

async fn setup(prefix: &str) -> Ctx {
    let url = comicpile_roll_service::test_support::database_url().await;
    setup_with_url(prefix, url).await
}

#[tokio::test(flavor = "multi_thread")]
async fn concurrent_abandonment_and_queue_exclusion_serialize_consistently() {
    let ctx = setup("rabrace").await;
    let fx = seed_small(&ctx).await;
    let preview_path = format!("/api/v2/reading-lists/{}/abandonment-previews", fx.list_id);
    let commit_path = format!("/api/v2/reading-lists/{}/abandonments", fx.list_id);
    let (status, preview) = send(
        &ctx.state,
        authed(
            "POST",
            &preview_path,
            &ctx.token,
            &ctx.csrf,
            Some(json!({"mode": "whole_list"})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{preview:?}");
    let hash = preview["scope_hash"].as_str().unwrap().to_owned();

    // Race the abandonment commit against the sibling queue-exclusion
    // writer on an overlapping thread. Both take the per-reader queue
    // advisory lock before row locks, so they serialize in either order.
    let abandonment = {
        let state = ctx.state.clone();
        let token = ctx.token.clone();
        let csrf = ctx.csrf.clone();
        let commit_path = commit_path.clone();
        let hash = hash.clone();
        tokio::spawn(async move {
            send(
                &state,
                authed(
                    "POST",
                    &commit_path,
                    &token,
                    &csrf,
                    Some(json!({"mode": "whole_list", "expected_scope_hash": hash})),
                ),
            )
            .await
        })
    };
    let sibling = {
        let state = ctx.state.clone();
        let token = ctx.token.clone();
        let csrf = ctx.csrf.clone();
        tokio::spawn(async move {
            send(
                &state,
                authed(
                    "POST",
                    "/api/v2/queue-exclusions",
                    &token,
                    &csrf,
                    Some(json!({
                        "thread_ids": [fx.thread_a],
                        "source": {"kind": "reading_list", "id": fx.list_id, "name": "Small list"}
                    })),
                ),
            )
            .await
        })
    };
    let (r1, r2) = tokio::time::timeout(
        comicpile_roll_service::test_support::HANG_GUARD_TIMEOUT,
        async move { tokio::join!(abandonment, sibling) },
    )
    .await
    .expect("concurrent abandonment and queue exclusion deadlocked");
    let (s1, b1) = r1.unwrap();
    let (s2, b2) = r2.unwrap();
    assert_eq!(s1, StatusCode::OK, "{b1:?}");
    assert_eq!(s2, StatusCode::OK, "{b2:?}");

    // Consistent final state under either serialization order: exactly one
    // committed abandonment, both series excluded with durable thread
    // exclusions intact, and both list entries skipped.
    assert_eq!(
        scalar_i64(
            &ctx,
            "SELECT count(*) FROM reading_abandonment_operations WHERE status = 'committed'",
            &[],
        )
        .await,
        1
    );
    assert_eq!(
        scalar_i64(
            &ctx,
            "SELECT count(*) FROM threads WHERE user_id = $1 AND status = 'excluded' AND id = ANY($2::int[])",
            &[&ctx.user_id, &vec![fx.thread_a, fx.thread_b]],
        )
        .await,
        2
    );
    assert_eq!(
        scalar_i64(
            &ctx,
            "SELECT count(*) FROM collection_exclusions WHERE user_id = $1 AND issue_id IS NULL AND thread_id = ANY($2::int[])",
            &[&ctx.user_id, &vec![fx.thread_a, fx.thread_b]],
        )
        .await,
        2
    );
    assert_eq!(
        scalar_i64(
            &ctx,
            "SELECT count(*) FROM custom_cbl_entries WHERE list_id = $1 AND skipped",
            &[&fx.list_id],
        )
        .await,
        2
    );

    // Replay of the same commit intent stays idempotent after the race.
    let (status, replay) = send(
        &ctx.state,
        authed(
            "POST",
            &commit_path,
            &ctx.token,
            &ctx.csrf,
            Some(json!({"mode": "whole_list", "expected_scope_hash": hash})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{replay:?}");
    assert_eq!(replay["idempotent"], true, "{replay:?}");
    assert_eq!(
        scalar_i64(
            &ctx,
            "SELECT count(*) FROM reading_abandonment_operations WHERE status = 'committed'",
            &[],
        )
        .await,
        1
    );
}
