#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #8337: `GET /api/v2/roll/read-next` resolves the Just Rated popup's
//! continuation through the canonical Reading List evaluator against real
//! rows: a strict cross-series prerequisite replaces the blocked next
//! issue, finishing it releases the same-series continuation, a stale
//! (unread) rated issue offers nothing, and another reader's issue is a
//! 404 rather than a leaked destination. #8383: the same request stays
//! within the database wire budget on the shared 1,000-series library.

#[path = "stop_reading_series/support.rs"]
#[allow(dead_code)]
mod support;

#[path = "support/snapshot_loads.rs"]
mod snapshot_loads;

use axum::http::StatusCode;
use comicpile_roll_service::db;
use serde_json::Value;
use snapshot_loads::{Library, Measured, SERIES};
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

/// The first issue of one fixture series, which the fixture's Reading List
/// holds, after marking the series read up to `through`.
async fn read_through(library: &Library, series: i32, through: i32) -> i32 {
    let connection = db::checkout(library.state()).await.unwrap();
    connection
        .execute(
            "UPDATE issues i SET status = 'read' FROM threads t
             WHERE t.id = i.thread_id AND t.user_id = $1 AND t.queue_position = $2
               AND i.position <= $3",
            &[&library.user_id(), &series, &through],
        )
        .await
        .unwrap();
    connection
        .query_one(
            "SELECT i.id FROM issues i JOIN threads t ON t.id = i.thread_id
             WHERE t.user_id = $1 AND t.queue_position = $2 AND i.position = 1",
            &[&library.user_id(), &series],
        )
        .await
        .unwrap()
        .get(0)
}

async fn measured_read_next(library: &Library, rated: i32, scenario: &str) -> Measured {
    let measured = library
        .get(&format!("/api/v2/roll/read-next?rated_issue_id={rated}"))
        .await;
    assert_eq!(
        measured.status,
        StatusCode::OK,
        "{scenario}: {}",
        measured.body
    );
    measured.assert_wire_budget(scenario);
    measured
}

/// #8383: every series of the fixture shares one Reading List, the largest
/// connected graph it can hold, and both ways of continuing stay within
/// budget. Series outside that graph add no bytes.
#[tokio::test(flavor = "multi_thread")]
async fn read_next_stays_within_the_wire_budget_on_the_1000_series_fixture() {
    let library = Library::start_counted().await;
    let same_series = read_through(&library, 1, 1).await;
    let finished = read_through(&library, 2, 10).await;

    let cold = measured_read_next(&library, same_series, "cold same series").await;
    let warm = measured_read_next(&library, same_series, "warm same series").await;
    assert_eq!(
        warm.body["destination"]["kind"], "same_series",
        "{}",
        warm.body
    );
    assert_eq!(
        warm.body["destination"]["thread_title"],
        "Snapshot Series 1"
    );
    assert_eq!(warm.body["destination"]["issue_number"], "2");
    let list = measured_read_next(&library, finished, "warm reading list").await;
    assert_eq!(
        list.body["destination"]["kind"], "reading_list",
        "{}",
        list.body
    );
    assert_eq!(
        list.body["destination"]["thread_title"],
        "Snapshot Series 3"
    );

    // 2,000 series no list or prerequisite touches: same answer, same bytes.
    library.grow_unrelated_series(SERIES + 1, 2_000).await;
    measured_read_next(&library, same_series, "warm-up after growth").await;
    let grown = measured_read_next(&library, same_series, "same series after growth").await;
    assert_eq!(grown.body, warm.body);
    // Each request closes its statements, and the few bytes of that answer
    // are read by whichever request next uses the connection. The unrelated
    // series would add tens of thousands of bytes if they were read.
    assert!(
        grown.wire_bytes <= warm.wire_bytes + 100,
        "unrelated growth increased Read Next wire bytes: {} -> {}",
        warm.wire_bytes,
        grown.wire_bytes
    );
    eprintln!(
        "#8383 read-next wire bytes on {SERIES} series: cold={} warm same_series={} \
         warm reading_list={} after 2,000 unrelated series={}",
        cold.wire_bytes, warm.wire_bytes, list.wire_bytes, grown.wire_bytes
    );
}

/// #8383: the rated issue of a series no list or prerequisite touches is still
/// found once read, and the finished series offers nothing.
#[tokio::test(flavor = "multi_thread")]
async fn read_next_continues_a_series_no_reading_order_touches() {
    let ctx = setup(
        "readnext8383",
        comicpile_roll_service::test_support::database_url().await,
    )
    .await;
    let user = ctx.user_id;
    exec(
        &ctx.state,
        &format!(
            "INSERT INTO threads (id, user_id, title, issues_remaining, total_issues, queue_position, status, created_at) VALUES \
             ({SUPERGIRL},{user},'Standalone',1,2,1,'active',NOW());\
             INSERT INTO issues (id, thread_id, issue_number, status, position, created_at) VALUES \
             ({RATED},{SUPERGIRL},'1','read',1,NOW()),\
             ({NEXT},{SUPERGIRL},'2','unread',2,NOW());"
        ),
    )
    .await;

    let (status, body) = read_next(&ctx, &ctx.token, &ctx.csrf, RATED).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["destination"]["issue_id"], NEXT, "{body}");
    assert_eq!(body["destination"]["thread_title"], "Standalone", "{body}");
    assert_eq!(body["destination"]["issue_number"], "2", "{body}");

    exec(
        &ctx.state,
        &format!("UPDATE issues SET status = 'read' WHERE id = {NEXT}"),
    )
    .await;
    let (status, body) = read_next(&ctx, &ctx.token, &ctx.csrf, NEXT).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["destination"], Value::Null, "{body}");
}
