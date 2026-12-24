#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #7811: the stored `threads.is_blocked` flag follows every Reading List
//! change in the same request. Each step first sets every flag wrong, so a
//! writer that forgets the refresh cannot pass. Each step also loads the
//! library at most once (#7781, #7782).

#[allow(dead_code)]
mod global_cbl_common;
#[path = "stop_reading_series/support.rs"]
#[allow(dead_code)]
mod support;

use axum::http::StatusCode;
use comicpile_roll_service::db::snapshot_cost;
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
    let request = authed(method, uri, &ctx.token, &ctx.csrf, body);
    let ((status, response), cost) = snapshot_cost::measure(send(&ctx.state, request)).await;
    assert!(status.is_success(), "{method} {uri}: {status} {response}");
    assert!(cost.queries <= 1, "{method} {uri}: {} loads", cost.queries);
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
async fn deleting_a_list_with_a_missing_issue_loads_the_library_once() {
    let ctx = seeded("flagsdangling").await;
    let mut uris = Vec::new();
    for issue_ids in [vec![FIRST, SECOND], vec![SECOND]] {
        let created = write_leaves(
            &ctx,
            "POST",
            "/api/v2/reading-lists",
            Some(json!({"name": format!("Order {}", issue_ids.len()), "mode": "strict", "issue_ids": issue_ids})),
            &[SECOND],
        )
        .await;
        uris.push(format!("/api/v2/reading-lists/{}", created["id"]));
    }
    // Merging an issue away leaves the first list with an entry nobody owns.
    exec(
        &ctx.state,
        &format!("UPDATE issues SET merged_into_issue_id = {SECOND} WHERE id = {FIRST}"),
    )
    .await;

    // The broken entry is in the first list, so deleting the second is refused.
    let (status, refused) = send(
        &ctx.state,
        authed("DELETE", &uris[1], &ctx.token, &ctx.csrf, None),
    )
    .await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR, "{refused}");
    write_leaves(&ctx, "DELETE", &uris[0], None, &[]).await;
    write_leaves(&ctx, "DELETE", &uris[1], None, &[]).await;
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
async fn adding_issues_to_a_blocked_series_updates_the_flags() {
    let ctx = setup(
        "flagsaddissues",
        comicpile_roll_service::test_support::database_url().await,
    )
    .await;
    let user = ctx.user_id;
    const SERIES: i32 = 781301;
    const BLOCKER: i32 = 781302;
    const ISSUE_ONE: i32 = 781311;
    const ISSUE_TWO: i32 = 781312;
    const BLOCKER_ISSUE: i32 = 781313;
    exec(
        &ctx.state,
        &format!(
            "INSERT INTO threads (id, user_id, title, issues_remaining, total_issues, queue_position, status, created_at) VALUES \
             ({SERIES},{user},'Series Being Edited',2,2,1,'active',NOW()),\
             ({BLOCKER},{user},'Blocking Series',1,1,2,'active',NOW());\
             INSERT INTO issues (id, thread_id, issue_number, status, position, created_at) VALUES \
             ({ISSUE_ONE},{SERIES},'1','unread',1,NOW()),\
             ({ISSUE_TWO},{SERIES},'2','unread',2,NOW()),\
             ({BLOCKER_ISSUE},{BLOCKER},'1','unread',1,NOW());\
             INSERT INTO dependencies (source_issue_id, target_issue_id, origin, created_at) VALUES \
             ({BLOCKER_ISSUE},{ISSUE_ONE},'reader',NOW());"
        ),
    )
    .await;
    // The prerequisite blocks the first unread issue, so the edited series
    // must end up blocked. write_leaves sets both flags wrong first.
    write_leaves(
        &ctx,
        "POST",
        &format!("/api/v2/threads/{SERIES}/issues"),
        Some(json!({"issue_range": "3"})),
        &[SERIES],
    )
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn reordering_issues_to_a_blocked_frontier_updates_the_flags() {
    let ctx = setup(
        "flagsreorderissues",
        comicpile_roll_service::test_support::database_url().await,
    )
    .await;
    let user = ctx.user_id;
    const SERIES: i32 = 781401;
    const BLOCKER: i32 = 781402;
    const ISSUE_ONE: i32 = 781411;
    const ISSUE_TWO: i32 = 781412;
    const BLOCKER_ISSUE: i32 = 781413;
    exec(
        &ctx.state,
        &format!(
            "INSERT INTO threads (id, user_id, title, issues_remaining, total_issues, queue_position, status, created_at) VALUES \
             ({SERIES},{user},'Series Being Reordered',2,2,1,'active',NOW()),\
             ({BLOCKER},{user},'Blocking Series',1,1,2,'active',NOW());\
             INSERT INTO issues (id, thread_id, issue_number, status, position, created_at) VALUES \
             ({ISSUE_ONE},{SERIES},'1','unread',1,NOW()),\
             ({ISSUE_TWO},{SERIES},'2','unread',2,NOW()),\
             ({BLOCKER_ISSUE},{BLOCKER},'1','unread',1,NOW());\
             INSERT INTO dependencies (source_issue_id, target_issue_id, origin, created_at) VALUES \
             ({BLOCKER_ISSUE},{ISSUE_TWO},'reader',NOW());"
        ),
    )
    .await;
    // Moving the prerequisite target to the front makes that series blocked.
    // write_leaves sets both flags wrong first.
    write_leaves(
        &ctx,
        "PUT",
        &format!("/api/v2/threads/{SERIES}/issue-order"),
        Some(json!({"issue_ids": [ISSUE_TWO, ISSUE_ONE]})),
        &[SERIES],
    )
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn deleting_the_only_overlap_decision_updates_the_flags() {
    let ctx = seeded("flagsdeleteoverlap").await;
    exec(
        &ctx.state,
        &format!(
            "INSERT INTO external_identities (id, provider, entity_type, external_id, metadata_json, created_at, updated_at) VALUES \
             ({FIRST},'comicvine','series','7815-1','{{}}'::json,NOW(),NOW()),\
             ({SECOND},'comicvine','series','7815-2','{{}}'::json,NOW(),NOW());\
             INSERT INTO thread_external_series_mappings (id, thread_id, external_identity_id, status, evidence_source, created_at, updated_at) VALUES \
             ({FIRST},{FIRST},{FIRST},'confirmed','fixture',NOW(),NOW()),\
             ({SECOND},{SECOND},{SECOND},'confirmed','fixture',NOW(),NOW());"
        ),
    )
    .await;
    // Strict order [FIRST, SECOND] blocks SECOND until the overlap decision
    // excuses SECOND's volume from waiting on FIRST's volume.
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
            "continuing_volume_id": "comicvine:7815-2",
            "waiting_volume_id": "comicvine:7815-1",
            "expected_updated_at": current["updated_at"],
        })),
        &[],
    )
    .await;
    // This is the list's only decision. Deleting it restores the strict-list
    // block on SECOND, so the stored flags must change.
    write_leaves(
        &ctx,
        "DELETE",
        &format!("{uri}/{}", decided["decisions"][0]["id"]),
        None,
        &[SECOND],
    )
    .await;
}

/// A strict list that makes SECOND wait for FIRST.
async fn ordered(prefix: &str) -> Ctx {
    let ctx = seeded(prefix).await;
    let order = Some(list([FIRST, SECOND]));
    write_leaves(&ctx, "POST", "/api/v2/reading-lists", order, &[SECOND]).await;
    ctx
}

#[tokio::test(flavor = "multi_thread")]
async fn completing_and_requeueing_an_untracked_series_updates_the_flags() {
    let ctx = ordered("flagsupdate").await;
    // Only a series without tracked issues changes status through this route.
    exec(&ctx.state, "UPDATE threads SET total_issues = NULL").await;
    let uri = format!("/api/v2/threads/{SECOND}");
    for (remaining, status, blocked) in [(0, "completed", vec![]), (1, "active", vec![SECOND])] {
        let body = Some(json!({"issues_remaining": remaining}));
        let updated = write_leaves(&ctx, "PATCH", &uri, body, &blocked).await;
        assert_eq!(updated["status"], status);
        assert_eq!(updated["is_blocked"], !blocked.is_empty(), "{updated}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn reactivating_a_series_updates_the_flags() {
    let ctx = ordered("flagsreactivate").await;
    exec(
        &ctx.state,
        &format!("UPDATE threads SET status = 'completed', queue_position = 0 WHERE id = {SECOND}"),
    )
    .await;
    let uri = format!("/api/v2/threads/{SECOND}:reactivate");
    let body = Some(json!({"issues_to_add": 1}));
    let reactivated = write_leaves(&ctx, "POST", &uri, body, &[SECOND]).await;
    assert_eq!(reactivated["is_blocked"], true, "{reactivated}");
}

#[tokio::test(flavor = "multi_thread")]
async fn undoing_a_rating_updates_the_flags() {
    let ctx = ordered("flagsundo").await;
    // Reading the first issue completes its series and unblocks the second.
    let body = json!({"status": "read", "rating": 4.0, "idempotency_key": "flags-undo-1"});
    let uri = format!("/api/v2/issues/{FIRST}");
    let (status, rated) = send(
        &ctx.state,
        authed("PATCH", &uri, &ctx.token, &ctx.csrf, Some(body)),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{rated}");
    let snapshots = "SELECT max(id)::text FROM snapshots WHERE snapshot_kind = 'delta'";
    let snapshot = texts(&ctx.state, snapshots).await.remove(0);
    // The order changed after the rating, so the flags saved with it are stale.
    exec(&ctx.state, "DELETE FROM custom_cbl_entries").await;
    let uri = format!("/api/v2/undo/snapshots/{snapshot}/restore");
    write_leaves(&ctx, "POST", &uri, None, &[]).await;
}
