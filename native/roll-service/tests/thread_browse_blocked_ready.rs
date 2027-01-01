#![allow(clippy::unwrap_used, clippy::expect_used)]
//! DB-backed regression for the Queue Blocked and Ready to read filters
//! (#7828). The filters use the evaluated reading-order candidates shared by
//! the Queue blocked mark and Roll, never the stored `is_blocked` column.

mod reading_abandonment_support;

use axum::http::StatusCode;
use reading_abandonment_support::*;
use serde_json::{json, Value};

async fn setup(prefix: &str) -> Ctx {
    let url = comicpile_roll_service::test_support::database_url().await;
    setup_with_url(prefix, url).await
}

async fn get(ctx: &Ctx, path: &str) -> (StatusCode, Value) {
    send(&ctx.state, authed("GET", path, &ctx.token, &ctx.csrf, None)).await
}

async fn set_next_unread(ctx: &Ctx, thread_id: i32, issue_id: i32) {
    ctx.state
        .pool
        .get()
        .await
        .unwrap()
        .execute(
            "UPDATE threads SET next_unread_issue_id = $2, issues_remaining = 1 WHERE id = $1",
            &[&thread_id, &issue_id],
        )
        .await
        .unwrap();
}

async fn set_created_day(ctx: &Ctx, thread_id: i32, day: i32) {
    ctx.state
        .pool
        .get()
        .await
        .unwrap()
        .execute(
            "UPDATE threads SET created_at = TIMESTAMPTZ '2026-01-01 00:00:00+00'
                 + make_interval(days => $2) WHERE id = $1",
            &[&thread_id, &day],
        )
        .await
        .unwrap();
}

async fn exclude_issue(ctx: &Ctx, issue_id: i32) {
    ctx.state
        .pool
        .get()
        .await
        .unwrap()
        .execute(
            "INSERT INTO collection_exclusions (user_id, issue_id, created_at) \
             VALUES ($1, $2, NOW())",
            &[&ctx.user_id, &issue_id],
        )
        .await
        .unwrap();
}

fn titles(body: &Value) -> Vec<String> {
    body["threads"]
        .as_array()
        .unwrap()
        .iter()
        .map(|thread| thread["title"].as_str().unwrap().to_owned())
        .collect()
}

/// Every returned row must show the blocked mark exactly when its canonical
/// Reading Boundary says blocked.
async fn boundary_states(ctx: &Ctx, ids: &[i32]) -> Vec<String> {
    let (status, body) = send(
        &ctx.state,
        authed(
            "POST",
            "/api/v2/reading-boundaries",
            &ctx.token,
            &ctx.csrf,
            Some(json!({ "thread_ids": ids })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    ids.iter()
        .map(|id| {
            body["threads"][id.to_string()]["state"]
                .as_str()
                .unwrap_or_else(|| panic!("thread {id} missing from {body:?}"))
                .to_owned()
        })
        .collect()
}

/// Six queued series: two blocked by a live reader prerequisite, three ready,
/// and one active series whose only unread issue is excluded so it has no next
/// issue and belongs in neither reading-order filter.
async fn seed_fixture(ctx: &Ctx) -> (Vec<i32>, Vec<i32>) {
    let blocked_alpha = insert_thread(ctx, ctx.user_id, "Blocked Alpha", "active", 1).await;
    let blocked_needle = insert_thread(ctx, ctx.user_id, "Blocked Needle", "active", 2).await;
    let ready_alpha = insert_thread(ctx, ctx.user_id, "Ready Alpha", "active", 3).await;
    let ready_needle = insert_thread(ctx, ctx.user_id, "Ready Needle", "active", 4).await;
    let blocker = insert_thread(ctx, ctx.user_id, "Blocker Base", "active", 5).await;
    let stranded = insert_thread(ctx, ctx.user_id, "Stranded Series", "active", 6).await;
    let stranded_issue = insert_issue(ctx, stranded, 1, "unread").await;
    set_next_unread(ctx, stranded, stranded_issue).await;
    exclude_issue(ctx, stranded_issue).await;
    set_created_day(ctx, stranded, 6).await;

    let blocker_issue = insert_issue(ctx, blocker, 1, "unread").await;
    set_next_unread(ctx, blocker, blocker_issue).await;

    let blocked_ids = [blocked_alpha, blocked_needle];
    for (index, &thread_id) in blocked_ids.iter().enumerate() {
        let issue = insert_issue(ctx, thread_id, 1, "unread").await;
        set_next_unread(ctx, thread_id, issue).await;
        insert_prerequisite(ctx, blocker_issue, issue).await;
        set_created_day(ctx, thread_id, i32::try_from(index + 1).unwrap()).await;
    }

    let ready_ids = [ready_alpha, ready_needle, blocker];
    for (index, &thread_id) in ready_ids.iter().enumerate() {
        if thread_id != blocker {
            let issue = insert_issue(ctx, thread_id, 1, "unread").await;
            set_next_unread(ctx, thread_id, issue).await;
        }
        set_created_day(ctx, thread_id, i32::try_from(index + 3).unwrap()).await;
    }
    (blocked_ids.to_vec(), ready_ids.to_vec())
}

fn ids(body: &Value) -> Vec<i32> {
    body["threads"]
        .as_array()
        .unwrap()
        .iter()
        .map(|thread| i32::try_from(thread["id"].as_i64().unwrap()).unwrap())
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn blocked_rows_show_the_blocked_mark_and_ready_rows_do_not() {
    let ctx = setup("browse-blocked-ready-mark").await;
    let (blocked_ids, ready_ids) = seed_fixture(&ctx).await;

    let (status, blocked) = get(&ctx, "/api/v2/threads?browse=blocked&page_size=50").await;
    assert_eq!(status, StatusCode::OK, "{blocked:?}");
    assert_eq!(titles(&blocked), vec!["Blocked Alpha", "Blocked Needle"]);
    assert_eq!(blocked["filtered_count"].as_i64(), Some(2), "{blocked:?}");
    assert_eq!(blocked["active_count"].as_i64(), Some(6), "{blocked:?}");
    assert_eq!(blocked_ids, ids(&blocked));
    for row in blocked["threads"].as_array().unwrap() {
        assert_eq!(
            row["is_blocked"].as_bool(),
            Some(true),
            "blocked filter returned an unblocked row: {row:?}"
        );
    }
    assert_eq!(
        boundary_states(&ctx, &blocked_ids).await,
        vec!["blocked", "blocked"],
        "every Blocked row must render the blocked mark"
    );

    let (status, ready) = get(&ctx, "/api/v2/threads?browse=ready&page_size=50").await;
    assert_eq!(status, StatusCode::OK, "{ready:?}");
    assert_eq!(
        titles(&ready),
        vec!["Ready Alpha", "Ready Needle", "Blocker Base"]
    );
    assert_eq!(ready["filtered_count"].as_i64(), Some(3), "{ready:?}");
    assert_eq!(ready["active_count"].as_i64(), Some(6), "{ready:?}");
    assert_eq!(ready_ids, ids(&ready));
    for row in ready["threads"].as_array().unwrap() {
        assert_eq!(
            row["is_blocked"].as_bool(),
            Some(false),
            "ready filter returned a blocked row: {row:?}"
        );
    }
    assert_eq!(
        boundary_states(&ctx, &ready_ids).await,
        vec!["available", "available", "available"],
        "no Ready row may render the blocked mark"
    );

    // Roll shares the same evaluated candidates: blocked series are absent.
    let (status, roll) = get(&ctx, "/api/v2/roll/eligible-issue-ids").await;
    assert_eq!(status, StatusCode::OK, "{roll:?}");
    let roll_threads: Vec<i32> = roll["thread_ids"]
        .as_array()
        .unwrap()
        .iter()
        .map(|id| i32::try_from(id.as_i64().unwrap()).unwrap())
        .collect();
    for id in &blocked_ids {
        assert!(
            !roll_threads.contains(id),
            "blocked thread {id} must not be eligible to Roll"
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn series_without_a_next_issue_is_in_neither_filter() {
    let ctx = setup("browse-blocked-ready-stranded").await;
    seed_fixture(&ctx).await;

    let (status, all) = get(&ctx, "/api/v2/threads?browse=all&search=stranded").await;
    assert_eq!(status, StatusCode::OK, "{all:?}");
    assert_eq!(titles(&all), vec!["Stranded Series"]);
    let stranded_ids = ids(&all);
    assert_eq!(stranded_ids.len(), 1);
    assert_eq!(
        boundary_states(&ctx, &stranded_ids).await,
        vec!["complete"],
        "the excluded unread issue leaves the series without a next issue"
    );

    for browse in ["blocked", "ready"] {
        let (status, body) = get(
            &ctx,
            &format!("/api/v2/threads?browse={browse}&search=stranded"),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{browse}: {body:?}");
        assert!(
            titles(&body).is_empty(),
            "{browse} must not list a series with no next issue: {body:?}"
        );
        assert_eq!(
            body["filtered_count"].as_i64(),
            Some(0),
            "{browse}: {body:?}"
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn blocked_and_ready_combine_with_search_sort_and_paging() {
    let ctx = setup("browse-blocked-ready-combined").await;
    seed_fixture(&ctx).await;

    let cases: [(&str, &str, &str, &[&str]); 12] = [
        (
            "blocked",
            "",
            "position",
            &["Blocked Alpha", "Blocked Needle"],
        ),
        ("blocked", "", "title", &["Blocked Alpha", "Blocked Needle"]),
        (
            "blocked",
            "",
            "created",
            &["Blocked Needle", "Blocked Alpha"],
        ),
        ("blocked", "needle", "position", &["Blocked Needle"]),
        ("blocked", "needle", "title", &["Blocked Needle"]),
        ("blocked", "needle", "created", &["Blocked Needle"]),
        (
            "ready",
            "",
            "position",
            &["Ready Alpha", "Ready Needle", "Blocker Base"],
        ),
        (
            "ready",
            "",
            "title",
            &["Blocker Base", "Ready Alpha", "Ready Needle"],
        ),
        (
            "ready",
            "",
            "created",
            &["Blocker Base", "Ready Needle", "Ready Alpha"],
        ),
        ("ready", "needle", "position", &["Ready Needle"]),
        ("ready", "needle", "title", &["Ready Needle"]),
        ("ready", "needle", "created", &["Ready Needle"]),
    ];
    for (browse, search, sort, expected) in cases {
        let mut collected: Vec<String> = Vec::new();
        let mut token: Option<String> = None;
        loop {
            let cursor = token
                .as_deref()
                .map(|value| format!("&page_token={value}"))
                .unwrap_or_default();
            let search_param = if search.is_empty() {
                String::new()
            } else {
                format!("&search={search}")
            };
            let path = format!(
                "/api/v2/threads?browse={browse}{search_param}&sort={sort}&page_size=1{cursor}"
            );
            let (status, body) = get(&ctx, &path).await;
            assert_eq!(status, StatusCode::OK, "{sort}/{browse}: {body:?}");
            assert_eq!(
                body["filtered_count"].as_i64(),
                Some(i64::try_from(expected.len()).unwrap()),
                "{sort}/{browse}/{search}: count must match the filtered list"
            );
            for row in body["threads"].as_array().unwrap() {
                assert_eq!(row["is_blocked"].as_bool(), Some(browse == "blocked"));
            }
            collected.extend(titles(&body));
            token = body["next_page_token"].as_str().map(str::to_owned);
            if token.is_none() {
                break;
            }
        }
        assert_eq!(collected, expected, "{browse}/{search}/{sort}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn cursor_is_bound_to_blocked_or_ready() {
    let ctx = setup("browse-blocked-ready-cursor").await;
    seed_fixture(&ctx).await;

    let (status, first) = get(&ctx, "/api/v2/threads?browse=blocked&page_size=1").await;
    assert_eq!(status, StatusCode::OK, "{first:?}");
    let token = first["next_page_token"].as_str().expect("cursor token");

    let (status, crossed) = get(
        &ctx,
        &format!("/api/v2/threads?browse=ready&page_size=1&page_token={token}"),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{crossed:?}");
    assert_eq!(
        crossed["detail"].as_str(),
        Some("Queue page token does not match current search, sort, browse or tag filter")
    );
}
