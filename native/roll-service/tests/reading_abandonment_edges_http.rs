#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Edge regressions for Reading List abandonment (#6745): branch selection,
//! loose-list gates, cycle containment, rollback and reader isolation.

mod reading_abandonment_support;

use axum::http::StatusCode;
use reading_abandonment_support::*;
use serde_json::json;

async fn setup(prefix: &str) -> Ctx {
    let url = comicpile_roll_service::test_support::database_url().await;
    setup_with_url(prefix, url).await
}

fn series_for(preview: &serde_json::Value, thread_id: i32) -> Option<&serde_json::Value> {
    preview["series"]
        .as_array()
        .unwrap()
        .iter()
        .find(|series| series["thread_id"].as_i64() == Some(thread_id as i64))
}

async fn set_list_mode(ctx: &Ctx, list_id: i32, mode: &str) {
    ctx.state
        .pool
        .get()
        .await
        .unwrap()
        .execute(
            "UPDATE custom_cbl_lists SET mode = $2 WHERE id = $1",
            &[&list_id, &mode],
        )
        .await
        .unwrap();
}

async fn set_entry_gate(ctx: &Ctx, issue_id: i32, gate: &str) {
    ctx.state
        .pool
        .get()
        .await
        .unwrap()
        .execute(
            "UPDATE custom_cbl_entries SET gate = $2 WHERE issue_id = $1",
            &[&issue_id, &gate],
        )
        .await
        .unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn branch_preview_follows_strict_order_and_loose_gates() {
    let ctx = setup("rabbranch").await;
    let fx = seed_authority(&ctx).await;
    let preview_path = format!("/api/v2/reading-lists/{}/abandonment-previews", fx.list_id);
    let anchor = 23;

    let (status, strict) = send(
        &ctx.state,
        authed(
            "POST",
            &preview_path,
            &ctx.token,
            &ctx.csrf,
            Some(json!({"mode": "branch", "anchor_issue_id": anchor})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{strict:?}");
    assert!(strict["affected_series_count"].as_i64().unwrap() > 1);
    assert!(
        series_for(&strict, fx.authority_thread).unwrap()["issue_ids"]
            .as_array()
            .unwrap()
            .iter()
            .any(|id| id.as_i64() == Some(anchor as i64))
    );

    set_list_mode(&ctx, fx.list_id, "loose").await;
    let (status, loose) = send(
        &ctx.state,
        authed(
            "POST",
            &preview_path,
            &ctx.token,
            &ctx.csrf,
            Some(json!({"mode": "branch", "anchor_issue_id": anchor})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{loose:?}");
    assert_eq!(loose["affected_series_count"], 1, "{loose:?}");
    let authority = series_for(&loose, fx.authority_thread).unwrap();
    assert_eq!(authority["issue_ids"], json!([anchor]));

    // A stored after_previous gate is a real dependency; plain adjacency is not.
    set_entry_gate(&ctx, 24, "after_previous").await;
    let (status, gated) = send(
        &ctx.state,
        authed(
            "POST",
            &preview_path,
            &ctx.token,
            &ctx.csrf,
            Some(json!({"mode": "branch", "anchor_issue_id": anchor})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{gated:?}");
    assert_eq!(
        series_for(&gated, fx.authority_thread).unwrap()["issue_ids"],
        json!([anchor, 24])
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn cycles_are_contained_and_invalid_commits_roll_back() {
    let ctx = setup("rabcycle").await;
    let fx = seed_authority(&ctx).await;
    let authority_unread: i32 = ctx
        .state
        .pool
        .get()
        .await
        .unwrap()
        .query_one(
            "SELECT i.id FROM issues i WHERE i.thread_id = $1 AND i.status = 'unread' ORDER BY i.id LIMIT 1",
            &[&fx.authority_thread],
        )
        .await
        .unwrap()
        .get(0);
    let other_unread: i32 = ctx
        .state
        .pool
        .get()
        .await
        .unwrap()
        .query_one(
            "SELECT i.id FROM issues i WHERE i.thread_id <> $1 AND i.status = 'unread' ORDER BY i.id LIMIT 1",
            &[&fx.authority_thread],
        )
        .await
        .unwrap()
        .get(0);
    insert_prerequisite(&ctx, authority_unread, other_unread).await;
    insert_prerequisite(&ctx, other_unread, authority_unread).await;

    let preview_path = format!("/api/v2/reading-lists/{}/abandonment-previews", fx.list_id);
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
    assert_eq!(
        status,
        StatusCode::OK,
        "cycle must not hang or fail: {preview:?}"
    );
    assert_eq!(preview["unread_issue_count"], fx.unread_issue_count);

    let commit_path = format!("/api/v2/reading-lists/{}/abandonments", fx.list_id);
    let (status, body) = send(
        &ctx.state,
        authed(
            "POST",
            &commit_path,
            &ctx.token,
            &ctx.csrf,
            Some(json!({"mode": "branch", "anchor_issue_id": i32::MAX})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body:?}");
    for table in [
        "reading_abandonment_operations",
        "reading_abandonment_targets",
        "reading_abandonment_entries",
    ] {
        let sql = format!("SELECT count(*) FROM {table}");
        assert_eq!(scalar_i64(&ctx, &sql, &[]).await, 0, "{table}");
    }
    assert_eq!(
        scalar_i64(
            &ctx,
            "SELECT count(*) FROM custom_cbl_entries WHERE list_id = $1 AND skipped",
            &[&fx.list_id],
        )
        .await,
        0
    );
    let excluded: i64 = ctx
        .state
        .pool
        .get()
        .await
        .unwrap()
        .query_one(
            "SELECT count(*)::bigint FROM threads WHERE user_id = $1 AND status = 'excluded'",
            &[&ctx.user_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(excluded, 0);

    let (status, operation) = send(
        &ctx.state,
        authed(
            "POST",
            &commit_path,
            &ctx.token,
            &ctx.csrf,
            Some(json!({"mode": "branch", "anchor_issue_id": 23})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{operation:?}");
    assert!(operation["queue_exclusion_group_id"].is_i64());
    assert_eq!(
        scalar_i64(&ctx, "SELECT count(*) FROM dependencies", &[]).await,
        2
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn another_reader_cannot_preview_commit_or_restore() {
    let ctx = setup("rabuser").await;
    let fx = seed_authority(&ctx).await;
    let (foreign_token, foreign_csrf, _foreign_user) = foreign_user(&ctx).await;

    let preview_path = format!("/api/v2/reading-lists/{}/abandonment-previews", fx.list_id);
    let commit_path = format!("/api/v2/reading-lists/{}/abandonments", fx.list_id);
    for (method, path, body) in [
        (
            "POST",
            preview_path.as_str(),
            Some(json!({"mode": "whole_list"})),
        ),
        (
            "POST",
            commit_path.as_str(),
            Some(json!({"mode": "whole_list"})),
        ),
    ] {
        let (status, response) = send(
            &ctx.state,
            authed(method, path, &foreign_token, &foreign_csrf, body),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{response:?}");
    }

    let (status, operation) = send(
        &ctx.state,
        authed(
            "POST",
            &commit_path,
            &ctx.token,
            &ctx.csrf,
            Some(json!({"mode": "whole_list"})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{operation:?}");
    let operation_id = operation["id"].as_i64().unwrap();
    let restore_path = format!(
        "/api/v2/reading-lists/{}/abandonments/{operation_id}",
        fx.list_id
    );
    let (status, response) = send(
        &ctx.state,
        authed("DELETE", &restore_path, &foreign_token, &foreign_csrf, None),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{response:?}");
    let (status, response) = send(
        &ctx.state,
        authed("GET", &commit_path, &foreign_token, &foreign_csrf, None),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{response:?}");

    // The owner can still list and restore, and one operation is durable.
    let (status, listed) = send(
        &ctx.state,
        authed("GET", &commit_path, &ctx.token, &ctx.csrf, None),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{listed:?}");
    assert_eq!(listed["operations"].as_array().unwrap().len(), 1);
    let (status, restored) = send(
        &ctx.state,
        authed("DELETE", &restore_path, &ctx.token, &ctx.csrf, None),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{restored:?}");
    assert_eq!(restored["status"], "restored");
}

#[tokio::test(flavor = "multi_thread")]
async fn restore_abandonment_rejects_opposing_personal_order_atomically() {
    let ctx = setup("restore-cycle").await;
    let fx = seed_small(&ctx).await;
    let path = format!("/api/v2/reading-lists/{}/abandonments", fx.list_id);
    let (status, abandoned) = send(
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
    assert_eq!(status, StatusCode::OK, "{abandoned}");
    let operation_id = abandoned["id"].as_i64().unwrap() as i32;
    assert!(entry_skipped(&ctx, fx.entry_a).await);
    assert!(entry_skipped(&ctx, fx.entry_b).await);

    // While the first order is inactive, saving the reverse order is valid.
    let (status, opposite) = send(
        &ctx.state,
        authed(
            "POST",
            "/api/v2/reading-lists",
            &ctx.token,
            &ctx.csrf,
            Some(json!({
                "name":"Opposing order", "mode":"strict", "issue_ids":[fx.issue_b, fx.issue_a],
            })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{opposite}");
    let opposite_id = opposite["id"].as_i64().unwrap() as i32;

    async fn stored_state(ctx: &Ctx) -> String {
        ctx.state.pool.get().await.unwrap().query_one(
            "SELECT jsonb_build_array(
                 (SELECT jsonb_agg(to_jsonb(t) ORDER BY id) FROM threads t),
                 (SELECT jsonb_agg(to_jsonb(e) ORDER BY id) FROM custom_cbl_entries e),
                 (SELECT jsonb_agg(to_jsonb(x) ORDER BY id) FROM collection_exclusions x),
                 (SELECT jsonb_agg(to_jsonb(o) ORDER BY id) FROM reading_abandonment_operations o),
                 (SELECT jsonb_agg(to_jsonb(a) ORDER BY id) FROM reading_abandonment_targets a),
                 (SELECT jsonb_agg(to_jsonb(e) ORDER BY operation_id, entry_id) FROM reading_abandonment_entries e),
                 (SELECT jsonb_agg(to_jsonb(i) ORDER BY id) FROM issues i)
             )::text",
            &[],
        ).await.unwrap().get(0)
    }

    let restore_path = format!("{path}/{operation_id}");
    let before = stored_state(&ctx).await;
    let (status, rejected) = send(
        &ctx.state,
        authed("DELETE", &restore_path, &ctx.token, &ctx.csrf, None),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{rejected}");
    let detail = rejected["detail"].as_str().unwrap();
    for label in [
        "Small list",
        "Opposing order",
        "Small A #1",
        "Small B #1",
        "Nothing was changed",
    ] {
        assert!(detail.contains(label), "{detail}");
    }
    assert_eq!(
        stored_state(&ctx).await,
        before,
        "rejected restore changed persisted state"
    );

    // Explicitly removing the competing order allows the same restore.
    let (status, body) = send(
        &ctx.state,
        authed(
            "DELETE",
            &format!("/api/v2/reading-lists/{opposite_id}"),
            &ctx.token,
            &ctx.csrf,
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    let (status, restored) = send(
        &ctx.state,
        authed("DELETE", &restore_path, &ctx.token, &ctx.csrf, None),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{restored}");
    assert_eq!(restored["status"], "restored");
    assert!(!entry_skipped(&ctx, fx.entry_a).await);
    assert!(!entry_skipped(&ctx, fx.entry_b).await);
}

#[path = "reading_abandonment_support/graph_note_guard.rs"]
mod graph_note_guard;

#[tokio::test(flavor = "multi_thread")]
async fn concurrent_individually_valid_orders_cannot_both_commit() {
    let ctx = setup("graph-lock").await;
    let fx = seed_small(&ctx).await;
    let conn = ctx.state.pool.get().await.unwrap();
    // Remove the seed order; neither request is contradictory on its own.
    conn.execute("DELETE FROM custom_cbl_lists WHERE id=$1", &[&fx.list_id])
        .await
        .unwrap();
    drop(conn);
    let write = |name, issue_ids| {
        authed(
            "POST",
            "/api/v2/reading-lists",
            &ctx.token,
            &ctx.csrf,
            Some(json!({"name":name,"mode":"strict","issue_ids":issue_ids})),
        )
    };
    let (first, second) = tokio::join!(
        send(&ctx.state, write("Forward", [fx.issue_a, fx.issue_b])),
        send(&ctx.state, write("Reverse", [fx.issue_b, fx.issue_a])),
    );
    let (winner, refused) = if first.0 == StatusCode::CREATED {
        (first, second)
    } else {
        (second, first)
    };
    assert_eq!(winner.0, StatusCode::CREATED, "{:?}", winner.1);
    assert_eq!(
        refused.0,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{:?}",
        refused.1
    );
    assert_eq!(refused.1["detail"]["code"], "reading_list_cycle");
    assert_eq!(
        scalar_i64(
            &ctx,
            "SELECT count(*) FROM custom_cbl_lists WHERE user_id=$1",
            &[&ctx.user_id]
        )
        .await,
        1
    );
    let (status, graph) = send(
        &ctx.state,
        authed("GET", "/api/v2/reading-graph", &ctx.token, &ctx.csrf, None),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{graph}");
    assert_eq!(graph["status"], "ok", "{graph}");
}

#[path = "reading_abandonment_support/authoring_contract.rs"]
mod authoring_contract;
