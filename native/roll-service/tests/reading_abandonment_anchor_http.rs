#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Contract regressions for Reading List abandonment (#6745): the
//! whole_list/anchor shape and restore-vs-later-operation ordering.

mod reading_abandonment_support;

use axum::http::StatusCode;
use reading_abandonment_support::*;
use serde_json::json;

async fn setup(prefix: &str) -> Ctx {
    let url = comicpile_roll_service::test_support::database_url().await;
    setup_with_url(prefix, url).await
}

#[tokio::test(flavor = "multi_thread")]
async fn whole_list_anchor_is_rejected_with_400_not_500() {
    let ctx = setup("rabanchor").await;
    let fx = seed_small(&ctx).await;
    let preview_path = format!("/api/v2/reading-lists/{}/abandonment-previews", fx.list_id);
    let commit_path = format!("/api/v2/reading-lists/{}/abandonments", fx.list_id);

    // whole_list takes no anchor: preview and commit both reject with the
    // exact 400 contract (never the durable CHECK's 500).
    for path in [&preview_path, &commit_path] {
        let (status, body) = send(
            &ctx.state,
            authed(
                "POST",
                path,
                &ctx.token,
                &ctx.csrf,
                Some(json!({"mode": "whole_list", "anchor_issue_id": fx.issue_a})),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body:?}");
        assert!(
            body["detail"]
                .as_str()
                .unwrap_or("")
                .contains("anchor_issue_id must be omitted"),
            "{body:?}"
        );
    }
    assert_eq!(
        scalar_i64(
            &ctx,
            "SELECT count(*) FROM reading_abandonment_operations",
            &[],
        )
        .await,
        0
    );

    // Branch mode with the same anchor is unchanged and valid.
    let (status, branch) = send(
        &ctx.state,
        authed(
            "POST",
            &preview_path,
            &ctx.token,
            &ctx.csrf,
            Some(json!({"mode": "branch", "anchor_issue_id": fx.issue_a})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{branch:?}");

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
    assert!(preview["anchor_issue_id"].is_null(), "{preview:?}");
    let hash = preview["scope_hash"].as_str().unwrap().to_owned();

    let (status, operation) = send(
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
    assert_eq!(status, StatusCode::OK, "{operation:?}");
    assert_eq!(operation["idempotent"], false, "{operation:?}");
    assert!(operation["anchor_issue_id"].is_null(), "{operation:?}");

    // A mismatched (mode, anchor) carrying the whole_list hash must not
    // replay that operation: whole_list+anchor revalidates to 400, and the
    // now-inactive branch anchor revalidates to 400 instead of a replay.
    for payload in [
        json!({"mode": "whole_list", "anchor_issue_id": fx.issue_a, "expected_scope_hash": hash}),
        json!({"mode": "branch", "anchor_issue_id": fx.issue_a, "expected_scope_hash": hash}),
    ] {
        let (status, body) = send(
            &ctx.state,
            authed("POST", &commit_path, &ctx.token, &ctx.csrf, Some(payload)),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body:?}");
        assert_ne!(body["idempotent"], true, "{body:?}");
    }
    assert_eq!(
        scalar_i64(
            &ctx,
            "SELECT count(*) FROM reading_abandonment_operations WHERE status = 'committed'",
            &[],
        )
        .await,
        1
    );

    // A faithful retry with the same mode/anchor still replays idempotently.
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
}

#[tokio::test(flavor = "multi_thread")]
async fn restore_keeps_entry_skipped_by_later_operation() {
    let ctx = setup("rabrestore").await;
    let fx = seed_small(&ctx).await;
    // A second list also commits to issue A, so series A is protected:
    // abandoning list 1 is issue-scoped for A and writes no durable
    // exclusion on issue A itself. That is what lets the owner manually
    // unskip the entry and a later abandonment record it again.
    let shared_list_id = insert_list(&ctx, ctx.user_id, "Shared small", "loose").await;
    insert_entry(&ctx, shared_list_id, fx.issue_a, 1, false, "none").await;

    let preview_path = format!("/api/v2/reading-lists/{}/abandonment-previews", fx.list_id);
    let commit_path = format!("/api/v2/reading-lists/{}/abandonments", fx.list_id);

    async fn commit_whole_list(ctx: &Ctx, preview_path: &str, commit_path: &str) -> i64 {
        let (status, preview) = send(
            &ctx.state,
            authed(
                "POST",
                preview_path,
                &ctx.token,
                &ctx.csrf,
                Some(json!({"mode": "whole_list"})),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{preview:?}");
        let hash = preview["scope_hash"].as_str().unwrap().to_owned();
        let (status, operation) = send(
            &ctx.state,
            authed(
                "POST",
                commit_path,
                &ctx.token,
                &ctx.csrf,
                Some(json!({"mode": "whole_list", "expected_scope_hash": hash})),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{operation:?}");
        operation["id"].as_i64().unwrap()
    }

    let first = commit_whole_list(&ctx, &preview_path, &commit_path).await;
    assert!(entry_skipped(&ctx, fx.entry_a).await);
    // The protected issue itself carries no durable collection exclusion.
    assert_eq!(
        scalar_i64(
            &ctx,
            "SELECT count(*) FROM collection_exclusions WHERE user_id = $1 AND issue_id = $2",
            &[&ctx.user_id, &fx.issue_a],
        )
        .await,
        0
    );

    // The owner manually brings the entry back, then a later abandonment
    // skips it again and records that newer intent.
    ctx.state
        .pool
        .get()
        .await
        .unwrap()
        .execute(
            "UPDATE custom_cbl_entries SET skipped = false WHERE id = $1",
            &[&fx.entry_a],
        )
        .await
        .unwrap();
    let second = commit_whole_list(&ctx, &preview_path, &commit_path).await;
    assert_ne!(first, second);
    assert!(entry_skipped(&ctx, fx.entry_a).await);

    // Restoring the older operation must not undo the later skip...
    let (status, restored) = send(
        &ctx.state,
        authed(
            "DELETE",
            &format!("{commit_path}/{first}"),
            &ctx.token,
            &ctx.csrf,
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{restored:?}");
    assert!(entry_skipped(&ctx, fx.entry_a).await);
    // ...while the entry only the older operation skipped is returned.
    assert!(!entry_skipped(&ctx, fx.entry_b).await);

    // Restoring the later operation returns its entry.
    let (status, restored) = send(
        &ctx.state,
        authed(
            "DELETE",
            &format!("{commit_path}/{second}"),
            &ctx.token,
            &ctx.csrf,
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{restored:?}");
    assert!(!entry_skipped(&ctx, fx.entry_a).await);
}

#[tokio::test]
async fn end_token_cannot_target_a_different_list_with_the_same_comics() {
    let ctx = setup("rabgeneration").await;
    let fx = seed_small(&ctx).await;
    let second = insert_list(&ctx, ctx.user_id, "Same comics", "strict").await;
    insert_entry(&ctx, second, fx.issue_a, 1, false, "none").await;
    insert_entry(&ctx, second, fx.issue_b, 2, false, "none").await;
    let before = source_entry_rows(&ctx, second).await;
    let mut previews = Vec::new();
    for id in [fx.list_id, second] {
        let path = format!("/api/v2/reading-lists/{id}/abandonment-previews");
        let (status, preview) = send(
            &ctx.state,
            authed(
                "POST",
                &path,
                &ctx.token,
                &ctx.csrf,
                Some(json!({"mode": "whole_list"})),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{preview}");
        previews.push(preview);
    }
    let stale = previews[0]["scope_hash"].as_str().unwrap();
    assert_ne!(stale, previews[1]["scope_hash"].as_str().unwrap());
    let path = format!("/api/v2/reading-lists/{second}/abandonments");
    let (status, body) = send(
        &ctx.state,
        authed(
            "POST",
            &path,
            &ctx.token,
            &ctx.csrf,
            Some(json!({"mode":"whole_list","expected_scope_hash":stale})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(source_entry_rows(&ctx, second).await, before);
    assert_eq!(
        scalar_i64(
            &ctx,
            "SELECT count(*) FROM reading_abandonment_operations",
            &[],
        )
        .await,
        0
    );
}
