#![allow(clippy::unwrap_used, clippy::expect_used)]
//! DB-backed HTTP regression for #7240: whole-list End discards an unstarted
//! personal CBL adoption instead of creating a reversible stop. Started
//! adoptions keep the reversible-stop path. Synthetic only.

mod reading_abandonment_support;

use reading_abandonment_support::adoption_seed::{
    seed_personal_adoption, seed_personal_adoption_for, CtxRef,
};
use reading_abandonment_support::*;
use serde_json::json;

async fn setup(prefix: &str) -> Ctx {
    let url = comicpile_roll_service::test_support::database_url().await;
    setup_with_url(prefix, url).await
}

#[tokio::test(flavor = "multi_thread")]
async fn unstarted_personal_adoption_discards_and_started_adoption_keeps_reversible_stop() {
    let ctx = setup("rab7240").await;
    let unstarted = seed_personal_adoption(&ctx, "unstarted", "unread").await;
    let started = seed_personal_adoption(&ctx, "started", "read").await;
    let other = foreign_user(&ctx).await;
    let other_ctx = CtxRef {
        state: &ctx.state,
        user_id: other.2,
    };
    let other_seed = seed_personal_adoption_for(&other_ctx, "other").await;
    // A bystander series whose blocked flag is wrong before the discard. The
    // discard must refresh every series' flag, not only the removed adoption.
    let bystander = insert_thread(&ctx, ctx.user_id, "bystander", "active", 2).await;
    insert_issue(&ctx, bystander, 1, "unread").await;
    ctx.state
        .pool
        .get()
        .await
        .unwrap()
        .execute(
            "UPDATE threads SET is_blocked = true WHERE user_id = $1",
            &[&ctx.user_id],
        )
        .await
        .unwrap();

    // (i) unstarted adoption: preview reports discard, commit discards.
    let preview_path = format!(
        "/api/v2/reading-lists/{}/abandonment-previews",
        unstarted.list_id
    );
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
    assert_eq!(status, axum::http::StatusCode::OK, "{preview:?}");
    assert_eq!(preview["discards_unstarted_adoption"], true, "{preview:?}");
    let scope_hash = preview["scope_hash"].as_str().unwrap().to_string();

    let commit_path = format!("/api/v2/reading-lists/{}/abandonments", unstarted.list_id);
    let (status, body) = send(
        &ctx.state,
        authed(
            "POST",
            &commit_path,
            &ctx.token,
            &ctx.csrf,
            Some(json!({"mode": "whole_list", "expected_scope_hash": scope_hash})),
        ),
    )
    .await;
    assert_eq!(status, axum::http::StatusCode::NO_CONTENT, "{body:?}");
    // The discard refreshed every remaining series' blocked flag.
    assert_eq!(
        scalar_i64(
            &ctx,
            "SELECT count(*) FROM threads WHERE user_id = $1",
            &[&ctx.user_id]
        )
        .await,
        2,
        "the bystander and started series remain"
    );
    assert_eq!(
        scalar_i64(
            &ctx,
            "SELECT count(*) FROM threads WHERE user_id = $1 AND is_blocked",
            &[&ctx.user_id]
        )
        .await,
        0,
        "discard left a stale blocked flag"
    );

    // Adoption/list removed from Following/list.
    assert_eq!(
        scalar_i64(
            &ctx,
            "SELECT count(*) FROM custom_cbl_lists WHERE id = $1",
            &[&unstarted.list_id]
        )
        .await,
        0
    );
    assert_eq!(
        scalar_i64(
            &ctx,
            "SELECT count(*) FROM custom_cbl_entries WHERE list_id = $1",
            &[&unstarted.list_id]
        )
        .await,
        0
    );
    assert_eq!(
        scalar_i64(
            &ctx,
            "SELECT count(*) FROM global_cbl_definition_adoptions WHERE id = $1",
            &[&unstarted.adoption_id]
        )
        .await,
        0
    );
    assert_eq!(
        scalar_i64(
            &ctx,
            "SELECT count(*) FROM custom_cbl_source_links WHERE user_id = $1 AND custom_cbl_list_id = $2 AND cbl_source_list_id = $3",
            &[&ctx.user_id, &unstarted.list_id, &unstarted.source_list_id]
        )
        .await,
        0
    );
    assert_eq!(
        scalar_i64(
            &ctx,
            "SELECT count(*) FROM cbl_adoption_receipts WHERE user_id = $1 AND cbl_source_list_id = $2",
            &[&ctx.user_id, &unstarted.source_list_id]
        )
        .await,
        0
    );
    // Old abandonment payload and list-owned queue group cleaned.
    assert_eq!(
        scalar_i64(
            &ctx,
            "SELECT count(*) FROM reading_abandonment_operations WHERE user_id = $1 AND list_id = $2",
            &[&ctx.user_id, &unstarted.list_id]
        )
        .await,
        0
    );
    assert_eq!(
        scalar_i64(
            &ctx,
            "SELECT count(*) FROM reading_abandonment_entries WHERE operation_id IN (SELECT id FROM reading_abandonment_operations WHERE list_id = $1)",
            &[&unstarted.list_id]
        )
        .await,
        0
    );
    assert_eq!(
        scalar_i64(
            &ctx,
            "SELECT count(*) FROM reading_abandonment_targets WHERE operation_id IN (SELECT id FROM reading_abandonment_operations WHERE list_id = $1)",
            &[&unstarted.list_id]
        )
        .await,
        0
    );
    assert_eq!(
        scalar_i64(
            &ctx,
            "SELECT count(*) FROM queue_exclusion_groups WHERE user_id = $1 AND source_kind = 'reading_list' AND source_id = $2",
            &[&ctx.user_id, &unstarted.list_id]
        )
        .await,
        0
    );
    // Created unread issue/thread removed (proven by receipt, no other refs).
    assert_eq!(
        scalar_i64(
            &ctx,
            "SELECT count(*) FROM issues WHERE id = $1",
            &[&unstarted.issue_id]
        )
        .await,
        0
    );
    assert_eq!(
        scalar_i64(
            &ctx,
            "SELECT count(*) FROM threads WHERE id = $1",
            &[&unstarted.thread_id]
        )
        .await,
        0
    );

    // Retry after successful discard: list is gone => 404 (production
    // semantics; load_list returns NotFound). This pins the observed behavior.
    let (status, body) = send(
        &ctx.state,
        authed(
            "POST",
            &commit_path,
            &ctx.token,
            &ctx.csrf,
            Some(json!({"mode": "whole_list", "expected_scope_hash": preview["scope_hash"]})),
        ),
    )
    .await;
    assert_eq!(status, axum::http::StatusCode::NOT_FOUND, "{body:?}");

    // (ii) started/in-progress adoption: NOT discarded. Preview reports no
    // discard (started = issue status 'read' makes load_unstarted_adoption_discard
    // return None). Commit takes reversible-stop path and returns 200 with an
    // operation; adoption/list remain.
    let started_preview_path = format!(
        "/api/v2/reading-lists/{}/abandonment-previews",
        started.list_id
    );
    let (status, started_preview) = send(
        &ctx.state,
        authed(
            "POST",
            &started_preview_path,
            &ctx.token,
            &ctx.csrf,
            Some(json!({"mode": "whole_list"})),
        ),
    )
    .await;
    assert_eq!(status, axum::http::StatusCode::OK, "{started_preview:?}");
    assert_eq!(
        started_preview["discards_unstarted_adoption"], false,
        "{started_preview:?}"
    );
    let started_commit_path = format!("/api/v2/reading-lists/{}/abandonments", started.list_id);
    let (status, started_body) = send(
        &ctx.state,
        authed(
            "POST",
            &started_commit_path,
            &ctx.token,
            &ctx.csrf,
            Some(
                json!({"mode": "whole_list", "expected_scope_hash": started_preview["scope_hash"]}),
            ),
        ),
    )
    .await;
    assert_eq!(status, axum::http::StatusCode::OK, "{started_body:?}");
    assert!(started_body["id"].as_i64().is_some(), "{started_body:?}");
    assert_eq!(started_body["status"], "committed", "{started_body:?}");
    // Started adoption/list untouched by discard (still present).
    assert_eq!(
        scalar_i64(
            &ctx,
            "SELECT count(*) FROM custom_cbl_lists WHERE id = $1",
            &[&started.list_id]
        )
        .await,
        1
    );
    assert_eq!(
        scalar_i64(
            &ctx,
            "SELECT count(*) FROM global_cbl_definition_adoptions WHERE id = $1",
            &[&started.adoption_id]
        )
        .await,
        1
    );
    assert_eq!(
        scalar_i64(
            &ctx,
            "SELECT count(*) FROM custom_cbl_source_links WHERE user_id = $1 AND custom_cbl_list_id = $2",
            &[&ctx.user_id, &started.list_id]
        )
        .await,
        1
    );
    assert_eq!(
        scalar_i64(
            &ctx,
            "SELECT count(*) FROM cbl_adoption_receipts WHERE user_id = $1 AND cbl_source_list_id = $2",
            &[&ctx.user_id, &started.source_list_id]
        )
        .await,
        1
    );

    // Other reader's adoption unaffected.
    assert_eq!(
        scalar_i64(
            &ctx,
            "SELECT count(*) FROM custom_cbl_lists WHERE id = $1",
            &[&other_seed.list_id]
        )
        .await,
        1
    );
    assert_eq!(
        scalar_i64(
            &ctx,
            "SELECT count(*) FROM global_cbl_definition_adoptions WHERE id = $1",
            &[&other_seed.adoption_id]
        )
        .await,
        1
    );
}
