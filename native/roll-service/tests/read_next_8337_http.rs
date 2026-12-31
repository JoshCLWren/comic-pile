#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #8337: `GET /api/v2/roll/read-next` resolves the Just Rated popup's
//! continuation through the canonical Reading List evaluator against real
//! rows: a strict cross-series prerequisite replaces the blocked next
//! issue, finishing it releases the same-series continuation, a stale
//! (unread) rated issue offers nothing, and another reader's issue is a
//! 404 rather than a leaked destination.

#[path = "stop_reading_series/support.rs"]
#[allow(dead_code)]
mod support;

use axum::http::StatusCode;
use serde_json::Value;
use support::*;

const SUPERGIRL: i32 = 833701;
const OTHER: i32 = 833702;
const RATED: i32 = 833710;
const NEXT: i32 = 833711;
const PREREQUISITE: i32 = 833720;
const LIST: i32 = 833790;

async fn read_next(ctx: &Ctx, token: &str, csrf: &str, rated_issue_id: i32) -> (StatusCode, Value) {
    send(
        &ctx.state,
        authed(
            "GET",
            &format!("/api/v2/roll/read-next?rated_issue_id={rated_issue_id}"),
            token,
            csrf,
            None,
        ),
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn read_next_follows_strict_order_then_same_series() {
    let ctx = setup(
        "readnext8337",
        comicpile_roll_service::test_support::database_url().await,
    )
    .await;
    let user = ctx.user_id;
    exec(
        &ctx.state,
        &format!(
            "INSERT INTO threads (id, user_id, title, issues_remaining, total_issues, queue_position, status, created_at) VALUES \
             ({SUPERGIRL},{user},'Supergirl: Woman of Tomorrow',1,2,1,'active',NOW()),\
             ({OTHER},{user},'Other Series',1,1,2,'active',NOW());\
             INSERT INTO issues (id, thread_id, issue_number, status, position, created_at) VALUES \
             ({RATED},{SUPERGIRL},'7','read',1,NOW()),\
             ({NEXT},{SUPERGIRL},'8','unread',2,NOW()),\
             ({PREREQUISITE},{OTHER},'1','unread',1,NOW());\
             INSERT INTO custom_cbl_lists (id, user_id, name, mode, created_at, updated_at) \
             VALUES ({LIST},{user},'Crossover','strict',NOW(),NOW());\
             INSERT INTO custom_cbl_entries (list_id, issue_id, position, gate, skipped, created_at) VALUES \
             ({LIST},{PREREQUISITE},1,'none',false,NOW()),\
             ({LIST},{NEXT},2,'none',false,NOW());"
        ),
    )
    .await;

    // #8 is blocked by the strict list, so the eligible prerequisite in
    // the other series is the actual destination.
    let (status, body) = read_next(&ctx, &ctx.token, &ctx.csrf, RATED).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["destination"]["issue_id"], PREREQUISITE, "{body}");
    assert_eq!(body["destination"]["thread_id"], OTHER, "{body}");
    assert_eq!(body["destination"]["thread_title"], "Other Series", "{body}");
    assert_eq!(body["destination"]["issue_number"], "1", "{body}");
    assert_eq!(body["destination"]["kind"], "prerequisite", "{body}");

    // Finishing the prerequisite releases the same-series continuation.
    exec(
        &ctx.state,
        &format!("UPDATE issues SET status = 'read' WHERE id = {PREREQUISITE}"),
    )
    .await;
    let (status, body) = read_next(&ctx, &ctx.token, &ctx.csrf, RATED).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["destination"]["issue_id"], NEXT, "{body}");
    assert_eq!(body["destination"]["issue_number"], "8", "{body}");
    assert_eq!(body["destination"]["kind"], "same_series", "{body}");

    // A rated issue that is no longer read (Undo) offers no stale
    // continuation.
    let (status, body) = read_next(&ctx, &ctx.token, &ctx.csrf, NEXT).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["destination"], Value::Null, "{body}");

    // Another reader cannot resolve this reader's rated issue.
    let (other_token, other_csrf, _other_id) = register_user(
        &ctx.state,
        &format!("readnext8337-other-{}", std::process::id()),
    )
    .await;
    let (status, body) = read_next(&ctx, &other_token, &other_csrf, RATED).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
}
