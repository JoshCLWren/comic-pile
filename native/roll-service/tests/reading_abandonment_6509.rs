#![allow(clippy::unwrap_used, clippy::expect_used)]
//! DB-backed regression for #6509: Reading List abandonment protection comes
//! from canonical Reading Lists only; legacy Plan membership never protects.

mod reading_abandonment_support;

use reading_abandonment_support::*;
use serde_json::{json, Value};

fn series_for(preview: &Value, thread_id: i32) -> Option<&Value> {
    preview["series"]
        .as_array()
        .unwrap()
        .iter()
        .find(|series| series["thread_id"].as_i64() == Some(thread_id as i64))
}

async fn setup(prefix: &str) -> Ctx {
    let url = comicpile_roll_service::test_support::database_url().await;
    setup_with_url(prefix, url).await
}

/// #6509: abandonment protection comes from canonical Reading Lists only;
/// no retired Plan commitment can protect a series scope.
#[tokio::test(flavor = "multi_thread")]
async fn legacy_plan_membership_does_not_protect_abandonment_scope_6509() {
    let ctx = setup("rab6509").await;
    let list_id = insert_list(&ctx, ctx.user_id, "Abandon target", "strict").await;
    let shared_thread = insert_thread(&ctx, ctx.user_id, "Shared series", "active", 1).await;
    let shared_issue = insert_issue(&ctx, shared_thread, 1, "unread").await;
    insert_entry(&ctx, list_id, shared_issue, 1, false, "none").await;
    let (status, preview) = send(
        &ctx.state,
        authed(
            "POST",
            &format!("/api/v2/reading-lists/{list_id}/abandonment-previews"),
            &ctx.token,
            &ctx.csrf,
            Some(json!({"mode": "whole_list"})),
        ),
    )
    .await;
    assert_eq!(status, axum::http::StatusCode::OK, "{preview:?}");
    let series = series_for(&preview, shared_thread).expect("series scope");
    assert_eq!(series["scope"], "series", "{preview:?}");
    assert!(
        !series["protected"].as_bool().unwrap_or(false),
        "legacy plan must not protect: {series:?}"
    );
    let shared_kinds: Vec<&str> = series["shared_commitments"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|entry| entry["kind"].as_str())
        .collect();
    assert!(
        !shared_kinds.contains(&"reading_plan"),
        "legacy plan commitment must be absent: {series:?}"
    );
}
