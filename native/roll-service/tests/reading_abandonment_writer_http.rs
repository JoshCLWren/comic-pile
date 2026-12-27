#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Mounted writer regressions for shelving and durable abandonment (#7230).

mod reading_abandonment_support;

use axum::http::StatusCode;
use reading_abandonment_support::*;
use serde_json::{json, Value};

async fn setup(prefix: &str) -> Ctx {
    let url = comicpile_roll_service::test_support::database_url().await;
    setup_with_url(prefix, url).await
}

async fn request(
    ctx: &Ctx,
    method: &str,
    path: &str,
    payload: Option<Value>,
) -> (StatusCode, Value) {
    send(
        &ctx.state,
        authed(method, path, &ctx.token, &ctx.csrf, payload),
    )
    .await
}

async fn graph_is_acyclic(ctx: &Ctx) {
    let (status, graph) = request(ctx, "GET", "/api/v2/reading-graph", None).await;
    assert_eq!(status, StatusCode::OK, "{graph}");
    assert_eq!(graph["status"], "ok", "{graph}");
}

async fn projected_state(ctx: &Ctx) -> String {
    ctx.state
        .pool
        .get()
        .await
        .unwrap()
        .query_one(
            "SELECT jsonb_build_array(
              (SELECT jsonb_agg(to_jsonb(t) ORDER BY id) FROM threads t),
              (SELECT jsonb_agg(to_jsonb(i) ORDER BY id) FROM issues i),
              (SELECT jsonb_agg(to_jsonb(l) ORDER BY id) FROM custom_cbl_lists l),
              (SELECT jsonb_agg(to_jsonb(e) ORDER BY id) FROM custom_cbl_entries e),
              (SELECT jsonb_agg(to_jsonb(d) ORDER BY id) FROM dependencies d),
              (SELECT jsonb_agg(to_jsonb(q) ORDER BY id) FROM queue_exclusion_groups q),
              (SELECT jsonb_agg(to_jsonb(x) ORDER BY id) FROM collection_exclusions x),
              (SELECT jsonb_agg(to_jsonb(o) ORDER BY id) FROM reading_abandonment_operations o),
              (SELECT jsonb_agg(to_jsonb(a) ORDER BY id) FROM reading_abandonment_targets a),
              (SELECT jsonb_agg(to_jsonb(e) ORDER BY operation_id, entry_id)
                 FROM reading_abandonment_entries e),
              (SELECT jsonb_agg(to_jsonb(e) ORDER BY id) FROM events e)
             )::text",
            &[],
        )
        .await
        .unwrap()
        .get(0)
}

#[tokio::test(flavor = "multi_thread")]
async fn abandon_rejects_reactivated_natural_order_and_rolls_back_the_whole_write() {
    let ctx = setup("abandon-new-cycle").await;
    let thread = insert_thread(&ctx, ctx.user_id, "Retained series", "active", 1).await;
    let other = insert_thread(&ctx, ctx.user_id, "Other series", "active", 2).await;
    let first = insert_issue(&ctx, thread, 1, "unread").await;
    let second = insert_issue(&ctx, thread, 2, "unread").await;
    let third = insert_issue(&ctx, thread, 3, "unread").await;
    let other_issue = insert_issue(&ctx, other, 1, "unread").await;
    let list = insert_list(&ctx, ctx.user_id, "Ending list", "strict").await;
    insert_entry(&ctx, list, third, 1, false, "none").await;
    insert_entry(&ctx, list, other_issue, 2, false, "none").await;

    // With a strict member, the natural 1 -> 2 fallback yields to the reader's 2 -> 1.
    let (status, dependency) = request(
        &ctx,
        "POST",
        "/api/v2/dependencies/",
        Some(json!({
            "source_type": "issue", "source_id": second,
            "target_type": "issue", "target_id": first,
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{dependency}");
    graph_is_acyclic(&ctx).await;

    let (status, preview) = request(
        &ctx,
        "POST",
        &format!("/api/v2/reading-lists/{list}/abandonment-previews"),
        Some(json!({"mode": "whole_list"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{preview}");
    let scopes = preview["series"].as_array().unwrap();
    let partial = scopes.iter().find(|s| s["thread_id"] == thread).unwrap();
    assert_eq!(partial["scope"], "issue", "{preview}");
    assert_eq!(partial["excluded_issue_ids"], json!([third]), "{preview}");
    assert!(scopes
        .iter()
        .any(|s| s["thread_id"] == other && s["scope"] == "series"));

    let before = projected_state(&ctx).await;
    let (status, rejected) = request(
        &ctx,
        "POST",
        &format!("/api/v2/reading-lists/{list}/abandonments"),
        Some(json!({
            "mode": "whole_list",
            "expected_scope_hash": preview["scope_hash"],
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{rejected}");
    let detail = rejected["detail"].as_str().unwrap();
    assert!(detail.contains("Retained series #1"), "{detail}");
    assert!(detail.contains("Retained series #2"), "{detail}");
    assert!(detail.contains("Nothing was changed"), "{detail}");
    assert_eq!(projected_state(&ctx).await, before);
    graph_is_acyclic(&ctx).await;
}

async fn assert_frontiers(
    ctx: &Ctx,
    survivor_list: i32,
    downstream_issue: i32,
    blocking_issue: i32,
    roll_issue: i32,
) {
    let (status, reader) = request(
        ctx,
        "GET",
        &format!("/api/v2/reading-lists/{survivor_list}/reader"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{reader}");
    let entry = reader["entries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["issue_id"] == downstream_issue)
        .unwrap();
    assert_eq!(entry["availability"], "blocked", "{entry}");
    let blockers = entry["explanation"]["blocking_dependencies"]
        .as_array()
        .unwrap();
    assert_eq!(blockers.len(), 1, "{entry}");
    assert_eq!(blockers[0]["issue_id"], blocking_issue, "{entry}");

    let thread_id = entry["thread_id"].as_i64().unwrap();
    let path = format!("/api/v2/threads/{thread_id}/eligibility");
    let (status, queue) = request(ctx, "GET", &path, None).await;
    assert_eq!(status, StatusCode::OK, "{queue}");
    assert_eq!(queue["is_blocked"], true, "{queue}");
    let queue_blockers = queue["blocking_dependencies"].as_array().unwrap();
    assert_eq!(queue_blockers.len(), 1, "{queue}");
    assert_eq!(queue_blockers[0]["issue_id"], blocking_issue, "{queue}");

    let (status, roll) = request(ctx, "GET", "/api/v2/roll/eligible-issue-ids", None).await;
    assert_eq!(status, StatusCode::OK, "{roll}");
    assert_eq!(roll["issue_ids"], json!([roll_issue]), "{roll}");
    graph_is_acyclic(ctx).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn shelving_and_abandonment_both_bypass_to_the_upstream_comic() {
    let ctx = setup("abandon-bypass").await;
    let upstream = insert_thread(&ctx, ctx.user_id, "Upstream", "active", 1).await;
    let middle = insert_thread(&ctx, ctx.user_id, "Middle", "active", 2).await;
    let downstream = insert_thread(&ctx, ctx.user_id, "Downstream", "active", 3).await;
    let a = insert_issue(&ctx, upstream, 1, "unread").await;
    let x = insert_issue(&ctx, middle, 1, "unread").await;
    let b = insert_issue(&ctx, downstream, 1, "unread").await;
    let ending_list = insert_list(&ctx, ctx.user_id, "Drop middle", "strict").await;
    let retained = insert_list(&ctx, ctx.user_id, "Kept order", "loose").await;
    insert_entry(&ctx, ending_list, x, 1, false, "none").await;
    insert_entry(&ctx, retained, a, 1, false, "none").await;
    insert_entry(&ctx, retained, b, 2, false, "none").await;
    insert_prerequisite(&ctx, a, x).await;
    insert_prerequisite(&ctx, x, b).await;
    assert_frontiers(&ctx, retained, b, x, a).await;

    let (status, shelved) = request(
        &ctx,
        "POST",
        "/api/v2/queue-exclusions",
        Some(json!({"thread_ids": [middle]})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{shelved}");
    assert_eq!(shelved["excluded_thread_ids"], json!([middle]));
    assert_eq!(
        scalar_i64(&ctx, "SELECT count(*) FROM collection_exclusions", &[]).await,
        0
    );
    // Removing the middle series from the queue contracts X while keeping the
    // A-before-B order, exactly like a durable abandonment does (#7755).
    assert_frontiers(&ctx, retained, b, a, a).await;

    // Put the middle series back so the abandonment below still has an unread
    // issue to exclude; its own bypass is the same contraction.
    let (status, restored) = request(
        &ctx,
        "POST",
        "/api/v2/queue-exclusions/restore",
        Some(json!({"thread_ids": [middle]})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{restored}");
    assert_frontiers(&ctx, retained, b, x, a).await;

    let (status, abandoned) = request(
        &ctx,
        "POST",
        &format!("/api/v2/reading-lists/{ending_list}/abandonments"),
        Some(json!({"mode": "whole_list"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{abandoned}");
    assert_eq!(abandoned["excluded_issue_ids"], json!([x]));
    assert_eq!(issue_status(&ctx, x).await, "unread");
    assert_eq!(
        scalar_i64(&ctx, "SELECT count(*) FROM dependencies", &[]).await,
        2
    );
    assert_frontiers(&ctx, retained, b, a, a).await;
}
