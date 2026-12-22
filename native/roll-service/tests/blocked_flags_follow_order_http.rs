#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #7811: the stored `threads.is_blocked` flag follows every Reading List
//! change in the same request. Each step first sets every flag wrong, so a
//! writer that forgets the refresh cannot pass.

#[allow(dead_code)]
mod global_cbl_common;
#[path = "stop_reading_series/support.rs"]
#[allow(dead_code)]
mod support;

use axum::http::StatusCode;
use serde_json::{json, Value};
use support::*;

const FIRST: i32 = 781101;
const SECOND: i32 = 781102;

async fn seeded(prefix: &str) -> Ctx {
    let ctx = setup(
        prefix,
        comicpile_roll_service::test_support::database_url().await,
    )
    .await;
    let user = ctx.user_id;
    exec(
        &ctx.state,
        &format!(
            "INSERT INTO threads (id, user_id, title, issues_remaining, total_issues, queue_position, status, created_at) VALUES \
             ({FIRST},{user},'Alpha Flight',1,1,1,'active',NOW()),\
             ({SECOND},{user},'Marvel Team-Up',1,1,2,'active',NOW());\
             INSERT INTO issues (id, thread_id, issue_number, status, position, created_at) VALUES \
             ({FIRST},{FIRST},'1','unread',1,NOW()),({SECOND},{SECOND},'1','unread',1,NOW());"
        ),
    )
    .await;
    ctx
}

/// Run one write with every flag wrong beforehand, then require `blocked`.
async fn write_leaves(
    ctx: &Ctx,
    method: &str,
    uri: &str,
    body: Option<Value>,
    blocked: &[i32],
) -> Value {
    let wrong = blocked.iter().map(i32::to_string).collect::<Vec<_>>();
    exec(
        &ctx.state,
        &format!(
            "UPDATE threads SET is_blocked = NOT (id = ANY('{{{}}}'::int[]))",
            wrong.join(",")
        ),
    )
    .await;
    let (status, response) =
        send(&ctx.state, authed(method, uri, &ctx.token, &ctx.csrf, body)).await;
    assert!(status.is_success(), "{method} {uri}: {status} {response}");
    assert_eq!(
        texts(
            &ctx.state,
            "SELECT id::text FROM threads WHERE is_blocked ORDER BY id"
        )
        .await,
        wrong,
        "{method} {uri}"
    );
    response
}

fn list(issue_ids: [i32; 2]) -> Value {
    json!({"name": "Order", "mode": "strict", "issue_ids": issue_ids})
}

#[tokio::test(flavor = "multi_thread")]
async fn creating_reordering_and_deleting_a_list_updates_the_flags() {
    let ctx = seeded("flagslist").await;
    let created = write_leaves(
        &ctx,
        "POST",
        "/api/v2/reading-lists",
        Some(list([FIRST, SECOND])),
        &[SECOND],
    )
    .await;
    let uri = format!("/api/v2/reading-lists/{}", created["id"]);

    // The first save reports the changed predecessors; saving again confirms them.
    let mut reordered = list([SECOND, FIRST]);
    let (status, conflict) = send(
        &ctx.state,
        authed("PUT", &uri, &ctx.token, &ctx.csrf, Some(reordered.clone())),
    )
    .await;
    if status == StatusCode::CONFLICT {
        reordered["confirmed_predecessor_changes"] =
            conflict["detail"]["predecessor_changes"].clone();
    }
    write_leaves(&ctx, "PUT", &uri, Some(reordered), &[FIRST]).await;
    write_leaves(&ctx, "DELETE", &uri, None, &[]).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn repairing_the_reading_graph_updates_the_flags() {
    let ctx = seeded("flagsrepair").await;
    write_leaves(
        &ctx,
        "POST",
        "/api/v2/reading-lists",
        Some(list([FIRST, SECOND])),
        &[SECOND],
    )
    .await;
    // An opposite list can only predate the cycle check, so write it directly.
    exec(
        &ctx.state,
        &format!(
            "INSERT INTO custom_cbl_lists (id, user_id, name, mode, created_at, updated_at) VALUES ({FIRST},{},'Opposite','strict',NOW(),NOW());\
             INSERT INTO custom_cbl_entries (list_id, issue_id, position, created_at) VALUES ({FIRST},{SECOND},1,NOW()),({FIRST},{FIRST},2,NOW());",
            ctx.user_id
        ),
    )
    .await;
    write_leaves(
        &ctx,
        "POST",
        "/api/v2/reading-graph/repairs",
        Some(json!({"action": "delete_list", "list_id": FIRST, "confirm": true})),
        &[SECOND],
    )
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn overlap_choices_update_the_flags() {
    let ctx = seeded("flagsoverlap").await;
    exec(
        &ctx.state,
        &format!(
            "INSERT INTO external_identities (id, provider, entity_type, external_id, metadata_json, created_at, updated_at) VALUES \
             ({FIRST},'comicvine','series','7811-1','{{}}'::json,NOW(),NOW()),\
             ({SECOND},'comicvine','series','7811-2','{{}}'::json,NOW(),NOW());\
             INSERT INTO thread_external_series_mappings (id, thread_id, external_identity_id, status, evidence_source, created_at, updated_at) VALUES \
             ({FIRST},{FIRST},{FIRST},'confirmed','fixture',NOW(),NOW()),\
             ({SECOND},{SECOND},{SECOND},'confirmed','fixture',NOW(),NOW());"
        ),
    )
    .await;
    let created = write_leaves(
        &ctx,
        "POST",
        "/api/v2/reading-lists",
        Some(list([FIRST, SECOND])),
        &[SECOND],
    )
    .await;
    let uri = format!("/api/v2/reading-lists/{}/overlap-decisions", created["id"]);
    let (status, current) =
        send(&ctx.state, authed("GET", &uri, &ctx.token, &ctx.csrf, None)).await;
    assert_eq!(status, StatusCode::OK, "{current}");
    let decided = write_leaves(
        &ctx,
        "PUT",
        &uri,
        Some(json!({
            "continuing_volume_id": "comicvine:7811-1",
            "waiting_volume_id": "comicvine:7811-2",
            "expected_updated_at": current["updated_at"],
        })),
        &[SECOND],
    )
    .await;
    write_leaves(
        &ctx,
        "DELETE",
        &format!("{uri}/{}", decided["decisions"][0]["id"]),
        None,
        &[SECOND],
    )
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn adopting_a_shared_list_updates_the_flags() {
    let (state, _guard) = global_cbl_common::setup().await;
    let authority = global_cbl_common::register(&state, "flags-authority").await;
    let reader = global_cbl_common::register(&state, "flags-reader").await;
    let other = global_cbl_common::register(&state, "flags-other").await;
    global_cbl_common::seed_world(&state, authority.id, reader.id, other.id).await;
    exec(&state, "UPDATE threads SET is_blocked = true").await;

    let (status, adopted) = global_cbl_common::authed(
        &state,
        "POST",
        &format!(
            "/api/v2/globalCblDefinitions/{}/adoptions",
            global_cbl_common::CUSTOM_DEF
        ),
        &reader,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{adopted}");
    assert_eq!(
        texts(
            &state,
            &format!(
                "SELECT bool_and(is_blocked)::text FROM threads WHERE user_id = {}",
                reader.id
            )
        )
        .await,
        vec!["false".to_string()],
        "the first series in the list is readable"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn reordering_and_adding_issues_updates_the_flags() {
    let ctx = setup(
        "flagsissues",
        comicpile_roll_service::test_support::database_url().await,
    )
    .await;
    let user = ctx.user_id;
    const ORDER_THREAD: i32 = 781201;
    const OTHER_THREAD: i32 = 781202;
    const ISSUE_A: i32 = 781211;
    const ISSUE_B: i32 = 781212;
    const OTHER_ISSUE: i32 = 781213;
    exec(
        &ctx.state,
        &format!(
            "INSERT INTO threads (id, user_id, title, issues_remaining, total_issues, queue_position, status, created_at) VALUES \
             ({ORDER_THREAD},{user},'Ordered Series',2,2,1,'active',NOW()),\
             ({OTHER_THREAD},{user},'Blocking Series',1,1,2,'active',NOW());\
             INSERT INTO issues (id, thread_id, issue_number, status, position, created_at) VALUES \
             ({ISSUE_A},{ORDER_THREAD},'1','unread',1,NOW()),\
             ({ISSUE_B},{ORDER_THREAD},'2','unread',2,NOW()),\
             ({OTHER_ISSUE},{OTHER_THREAD},'1','unread',1,NOW());\
             INSERT INTO dependencies (source_issue_id, target_issue_id, origin, created_at) VALUES \
             ({OTHER_ISSUE},{ISSUE_B},'reader',NOW());"
        ),
    )
    .await;
    // Before the reorder the frontier is ISSUE_A (unblocked). Moving ISSUE_B
    // first blocks ORDER_THREAD. Both flags start wrong.
    write_leaves(
        &ctx,
        "PUT",
        &format!("/api/v2/threads/{ORDER_THREAD}/issue-order"),
        Some(json!({"issue_ids": [ISSUE_B, ISSUE_A]})),
        &[ORDER_THREAD],
    )
    .await;

    // Adding an issue keeps ISSUE_B as the blocked frontier and refreshes the
    // flags with the same edit transaction.
    write_leaves(
        &ctx,
        "POST",
        &format!("/api/v2/threads/{ORDER_THREAD}/issues"),
        Some(json!({"issue_range": "3"})),
        &[ORDER_THREAD],
    )
    .await;
}
