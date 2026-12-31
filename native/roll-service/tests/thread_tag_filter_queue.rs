#![allow(clippy::unwrap_used, clippy::expect_used)]
//! DB-backed regression for the Queue effective-tag filter on
//! `GET /api/v2/threads` (#8277).
//!
//! A queued series matches when one selected tag is effective for its unread
//! queue content: a series-level assignment matches the series, while an
//! issue-level assignment (direct, or inherited through a reading-list entry)
//! matches only through an unread, unmerged issue. A tag attached only to a
//! previously read issue never matches unread queue content. Selected tags are
//! OR-ed with the library search inclusion semantics, only reader-visible tags
//! take part, the authoritative `filtered_count` describes every match before
//! page boundaries, and a read never writes queue, tag or Roll state.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{config::Config, router, test_support, AppState};
use serde_json::{json, Value};
use std::sync::Arc;
use tokio_postgres::Client;
use tower::ServiceExt;

fn unique_suffix() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos()
}

struct Ctx {
    state: Arc<AppState>,
    token: String,
    csrf: String,
    user_id: i32,
    _guard: tokio::sync::MutexGuard<'static, ()>,
}

async fn setup(prefix: &str) -> Ctx {
    let url = test_support::database_url().await;
    let state = Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some("synthetic-tag-filter-secret".into()),
            "RUST_ROLL_POOL_SIZE" => Some("2".into()),
            // Fixture-only budget (cf. #7068): register runs a debug-build
            // bcrypt hash inside the request budget, which can exceed the
            // production timeouts under CI parallel load.
            "RUST_ROLL_POOL_TIMEOUT_MS" => Some("10000".into()),
            "RUST_ROLL_REQUEST_TIMEOUT_MS" => Some("30000".into()),
            _ => None,
        })
        .unwrap(),
    ));
    let guard = test_support::reset_for_test(&state).await;
    let username = format!("{prefix}-{}-{}", std::process::id(), unique_suffix());
    let (token, csrf, user_id) =
        test_support::seeded_user::seed_user(&state, &username).await;
    Ctx {
        state,
        token,
        csrf,
        user_id,
        _guard: guard,
    }
}

async fn call(ctx: &Ctx, path: &str) -> (StatusCode, Value) {
    let request = Request::builder()
        .method("GET")
        .uri(path)
        .header(header::AUTHORIZATION, format!("Bearer {}", ctx.token))
        .header("x-csrf-token", &ctx.csrf)
        .header(header::COOKIE, format!("csrf_token={}", ctx.csrf))
        .body(Body::empty())
        .unwrap();
    let response = router(ctx.state.clone()).oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 256 * 1024).await.unwrap();
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

async fn conn(ctx: &Ctx) -> tokio_postgres::GenericClient {
    ctx.state.pool.get().await.unwrap()
}

async fn thread(conn: &Client, owner: i32, title: &str, queue_position: i32) -> i32 {
    conn.query_one(
        "INSERT INTO threads (user_id, title, format, issues_remaining, queue_position,
                              status, created_at, total_issues, reading_progress)
         VALUES ($1, $2, 'Comic', 1, $3, 'active', now(), 1, '0%') RETURNING id",
        &[&owner, &title, &queue_position],
    )
    .await
    .unwrap()
    .get(0)
}

async fn issue(conn: &Client, thread_id: i32, number: &str, status: &str, position: i32) -> i32 {
    let id: i32 = conn
        .query_one(
            "INSERT INTO issues (thread_id, issue_number, status, position, created_at)
             VALUES ($1, $2, $3, $4, now()) RETURNING id",
            &[&thread_id, &number, &status, &position],
        )
        .await
        .unwrap()
        .get(0);
    conn.execute(
        "UPDATE threads SET next_unread_issue_id = $2, reading_progress = 'in_progress'
         WHERE id = $1 AND $3 = 'unread'",
        &[&thread_id, &id, &status],
    )
    .await
    .unwrap();
    id
}

async fn tag(conn: &Client, name: &str, scope: &str, owner: Option<i32>) -> i32 {
    conn.query_one(
        "INSERT INTO tags (name, normalized_name, scope, owner_user_id, color, created_at, updated_at)
         VALUES ($1, $2, $3, $4, '#DC2626', now(), now()) RETURNING id",
        &[&name.to_lowercase(), &name.to_lowercase(), &scope, &owner],
    )
    .await
    .unwrap()
    .get(0)
}

async fn assign_thread(conn: &Client, tag_id: i32, thread_id: i32) {
    conn.execute(
        "INSERT INTO tag_assignments_arc (tag_id, created_at, thread_id) VALUES ($1, now(), $2)",
        &[&tag_id, &thread_id],
    )
    .await
    .unwrap();
}

async fn assign_issue(conn: &Client, tag_id: i32, issue_id: i32) {
    conn.execute(
        "INSERT INTO tag_assignments_arc (tag_id, created_at, issue_id) VALUES ($1, now(), $2)",
        &[&tag_id, &issue_id],
    )
    .await
    .unwrap();
}

async fn reading_list(conn: &Client, owner: i32, name: &str) -> i32 {
    conn.query_one(
        "INSERT INTO custom_cbl_lists (user_id, name, mode, created_at, updated_at)
         VALUES ($1, $2, 'loose', now(), now()) RETURNING id",
        &[&owner, &name],
    )
    .await
    .unwrap()
    .get(0)
}

async fn entry(conn: &Client, list_id: i32, issue_id: i32) {
    conn.execute(
        "INSERT INTO custom_cbl_entries (list_id, issue_id, position, created_at)
         VALUES ($1, $2, 1, now())",
        &[&list_id, &issue_id],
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

/// Series-level assignments match their queued series, several selected tags
/// are OR-ed, and the whole-queue `active_count` stays distinct (#8277).
#[tokio::test]
async fn series_tags_match_with_or_semantics_and_keep_queue_order() {
    let ctx = setup("tag-series").await;
    let mut conn = conn(&ctx).await;
    let alpha = tag(&conn, "Physical", "private", Some(ctx.user_id)).await;
    let beta = tag(&conn, "Digital", "private", Some(ctx.user_id)).await;
    let (a, b, c, d) = (
        thread(&conn, ctx.user_id, "Alpha", 1).await,
        thread(&conn, ctx.user_id, "Bravo", 2).await,
        thread(&conn, ctx.user_id, "Charlie", 3).await,
        thread(&conn, ctx.user_id, "Delta", 4).await,
    );
    for id in [a, b, c, d] {
        issue(&conn, id, "1", "unread", 1).await;
    }
    assign_thread(&conn, alpha, a).await;
    assign_thread(&conn, beta, c).await;

    let (status, body) = call(&ctx, &format!("/api/v2/threads?tags={alpha}")).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(titles(&body), vec!["Alpha"]);
    assert_eq!(body["filtered_count"].as_i64(), Some(1), "{body:?}");
    assert_eq!(body["active_count"].as_i64(), Some(4), "{body:?}");

    // Multiple selected tags are OR-ed for inclusion, in any order.
    let (status, body) =
        call(&ctx, &format!("/api/v2/threads?tags={beta},{alpha}")).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(titles(&body), vec!["Alpha", "Charlie"]);
    assert_eq!(body["filtered_count"].as_i64(), Some(2), "{body:?}");

    // A selection no queued series carries settles as an honest zero match.
    let lonely = tag(&conn, "Lonely", "private", Some(ctx.user_id)).await;
    let (status, body) = call(&ctx, &format!("/api/v2/threads?tags={lonely}")).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert!(titles(&body).is_empty(), "{body:?}");
    assert_eq!(body["filtered_count"].as_i64(), Some(0), "{body:?}");
    assert_eq!(body["active_count"].as_i64(), Some(4), "{body:?}");

    // An empty selection is no filter at all.
    let (status, body) = call(&ctx, "/api/v2/threads?tags=").await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(titles(&body), vec!["Alpha", "Bravo", "Charlie", "Delta"]);
}

/// Issue-level tags match only through unread, unmerged issues: an unread
/// issue-only tag makes its series discoverable, while a tag attached only to
/// a previously read issue never matches unread queue content (#8277).
#[tokio::test]
async fn issue_tags_match_unread_content_only() {
    let ctx = setup("tag-issue").await;
    let mut conn = conn(&ctx).await;
    let physical = tag(&conn, "Physical", "private", Some(ctx.user_id)).await;

    // Direct issue-only tag on an unread issue: the series is discoverable.
    let unread_tagged = thread(&conn, ctx.user_id, "Unread Tagged", 1).await;
    let unread_issue = issue(&conn, unread_tagged, "1", "unread", 1).await;
    assign_issue(&conn, physical, unread_issue).await;

    // The same tag only on a read issue: no unread queue content matches.
    let read_only = thread(&conn, ctx.user_id, "Read Only", 2).await;
    let read_issue = issue(&conn, read_only, "1", "read", 1).await;
    assign_issue(&conn, physical, read_issue).await;

    // A read issue carrying the tag behind an untagged unread issue: the tag
    // is attached only to the read issue, so it is not a match.
    let mixed = thread(&conn, ctx.user_id, "Mixed", 3).await;
    let read_behind = issue(&conn, mixed, "1", "read", 1).await;
    issue(&conn, mixed, "2", "unread", 2).await;
    assign_issue(&conn, physical, read_behind).await;

    // An unread issue behind a read untagged issue still matches.
    let unread_behind = thread(&conn, ctx.user_id, "Unread Behind", 4).await;
    issue(&conn, unread_behind, "1", "read", 1).await;
    let next = issue(&conn, unread_behind, "2", "unread", 2).await;
    assign_issue(&conn, physical, next).await;

    let (status, body) = call(&ctx, &format!("/api/v2/threads?tags={physical}")).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(titles(&body), vec!["Unread Tagged", "Unread Behind"]);
    assert_eq!(body["filtered_count"].as_i64(), Some(2), "{body:?}");
    assert_eq!(body["active_count"].as_i64(), Some(4), "{body:?}");
}

/// A merged unread issue is not queue content, so its direct tag cannot make
/// the series discoverable (#8277).
#[tokio::test]
async fn merged_issue_tag_does_not_match() {
    let ctx = setup("tag-merged").await;
    let mut conn = conn(&ctx).await;
    let physical = tag(&conn, "Physical", "private", Some(ctx.user_id)).await;
    let series = thread(&conn, ctx.user_id, "Merged Carrier", 1).await;
    let keeper = issue(&conn, series, "1", "unread", 1).await;
    let merged = issue(&conn, series, "2", "unread", 2).await;
    conn.execute(
        "UPDATE issues SET merged_into_issue_id = $2 WHERE id = $1",
        &[&merged, &keeper],
    )
    .await
    .unwrap();
    assign_issue(&conn, physical, merged).await;

    let (status, body) = call(&ctx, &format!("/api/v2/threads?tags={physical}")).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert!(titles(&body).is_empty(), "{body:?}");
    assert_eq!(body["filtered_count"].as_i64(), Some(0), "{body:?}");
}

/// Tag visibility is owner-scoped: another reader's private tag never matches
/// for the requesting reader, while global tags are shared (#8277).
#[tokio::test]
async fn private_tag_visibility_is_owner_scoped() {
    let ctx = setup("tag-scope").await;
    let mut conn = conn(&ctx).await;
    let secret = tag(&conn, "Secret", "private", Some(ctx.user_id)).await;
    let global = tag(&conn, "Universal", "global", None).await;
    let mine = thread(&conn, ctx.user_id, "Mine", 1).await;
    issue(&conn, mine, "1", "unread", 1).await;
    assign_thread(&conn, secret, mine).await;

    // A second reader on the same database cannot see the private tag.
    let (other_token, other_csrf, other_id) =
        test_support::seeded_user::seed_user(&ctx.state, &format!("other-{}", unique_suffix()))
            .await;
    let other_call = |path: &str| {
        let state = ctx.state.clone();
        let token = other_token.clone();
        let csrf = other_csrf.clone();
        async move {
            let request = Request::builder()
                .method("GET")
                .uri(path)
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .header("x-csrf-token", &csrf)
                .header(header::COOKIE, format!("csrf_token={csrf}"))
                .body(Body::empty())
                .unwrap();
            let response = router(state).oneshot(request).await.unwrap();
            let status = response.status();
            let bytes = to_bytes(response.into_body(), 256 * 1024).await.unwrap();
            (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
        }
    };

    let other_series = thread(&conn, other_id, "Theirs", 1).await;
    issue(&conn, other_series, "1", "unread", 1).await;
    let (status, body) =
        other_call(&format!("/api/v2/threads?tags={secret}")).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert!(titles(&body).is_empty(), "private tag leaked: {body:?}");
    assert_eq!(body["filtered_count"].as_i64(), Some(0), "{body:?}");
    assert_eq!(body["active_count"].as_i64(), Some(1), "{body:?}");

    // The global tag is visible to both readers: it matches the owner's
    // series and can be selected by the other reader too.
    assign_thread(&conn, global, mine).await;
    let (status, body) = call(&ctx, &format!("/api/v2/threads?tags={global}")).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(titles(&body), vec!["Mine"]);
    let other_own = tag(&conn, "Theirs Own", "private", Some(other_id)).await;
    assign_thread(&conn, other_own, other_series).await;
    let (status, body) =
        other_call(&format!("/api/v2/threads?tags={global},{other_own}")).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(titles(&body), vec!["Theirs"]);
}

/// Reading-list tags inherit through list entries, but only when the entry
/// issue is unread queue content (#8277).
#[tokio::test]
async fn reading_list_tags_inherit_only_through_unread_entries() {
    let ctx = setup("tag-list").await;
    let mut conn = conn(&ctx).await;
    let listy = tag(&conn, "Listy", "private", Some(ctx.user_id)).await;

    let inheriting = thread(&conn, ctx.user_id, "Inheriting", 1).await;
    let inheriting_issue = issue(&conn, inheriting, "1", "unread", 1).await;
    let list_a = reading_list(&conn, ctx.user_id, "List A").await;
    entry(&conn, list_a, inheriting_issue).await;
    conn.execute(
        "INSERT INTO tag_assignments_arc (tag_id, created_at, custom_cbl_list_id)
         VALUES ($1, now(), $2)",
        &[&listy, &list_a],
    )
    .await
    .unwrap();

    // The same list tag whose only entry is read: not unread queue content.
    let read_entry = thread(&conn, ctx.user_id, "Read Entry", 2).await;
    let read_entry_issue = issue(&conn, read_entry, "1", "read", 1).await;
    let list_b = reading_list(&conn, ctx.user_id, "List B").await;
    entry(&conn, list_b, read_entry_issue).await;
    conn.execute(
        "INSERT INTO tag_assignments_arc (tag_id, created_at, custom_cbl_list_id)
         VALUES ($1, now(), $2)",
        &[&listy, &list_b],
    )
    .await
    .unwrap();

    // A list with one read entry and one unread entry matches through the
    // unread entry only.
    let mixed_list = thread(&conn, ctx.user_id, "Mixed List", 3).await;
    let read_member = issue(&conn, mixed_list, "1", "read", 1).await;
    let unread_member = issue(&conn, mixed_list, "2", "unread", 2).await;
    let list_c = reading_list(&conn, ctx.user_id, "List C").await;
    entry(&conn, list_c, read_member).await;
    entry(&conn, list_c, unread_member).await;
    conn.execute(
        "INSERT INTO tag_assignments_arc (tag_id, created_at, custom_cbl_list_id)
         VALUES ($1, now(), $2)",
        &[&listy, &list_c],
    )
    .await
    .unwrap();

    let (status, body) = call(&ctx, &format!("/api/v2/threads?tags={listy}")).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(titles(&body), vec!["Inheriting", "Mixed List"]);
    assert_eq!(body["filtered_count"].as_i64(), Some(2), "{body:?}");
    assert_eq!(body["active_count"].as_i64(), Some(3), "{body:?}");
}

/// The filter narrows the authoritative query before page boundaries: counts
/// describe every match, later pages still carry their matches, and the filter
/// composes with title search and server ordering (#8277).
#[tokio::test]
async fn filter_composes_with_search_sort_and_later_pages() {
    let ctx = setup("tag-pages").await;
    let mut conn = conn(&ctx).await;
    let alpha = tag(&conn, "Alpha", "private", Some(ctx.user_id)).await;
    // Position order and title order deliberately differ.
    let titles = ["Zeta", "Yankee", "Xray", "Whiskey", "Victor"];
    let mut ids = Vec::new();
    for (index, title) in titles.iter().enumerate() {
        let id = thread(&conn, ctx.user_id, title, (index + 1) as i32).await;
        issue(&conn, id, "1", "unread", 1).await;
        ids.push(id);
    }
    // Tag positions 1, 3 and 5 (Zeta, Xray, Victor): more matches than one
    // page, so the third match only exists on a later page.
    for id in [&ids[0], &ids[2], &ids[4]] {
        assign_thread(&conn, alpha, **id).await;
    }

    let (status, body) = call(
        &ctx,
        &format!("/api/v2/threads?tags={alpha}&sort=title&page_size=2"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(titles(&body), vec!["Victor", "Xray"]);
    // The count describes every matching queue entry, not the loaded page.
    assert_eq!(body["filtered_count"].as_i64(), Some(3), "{body:?}");
    assert_eq!(body["active_count"].as_i64(), Some(5), "{body:?}");
    let token = body["next_page_token"].as_str().expect("later page").to_string();

    let (status, body) = call(
        &ctx,
        &format!("/api/v2/threads?tags={alpha}&sort=title&page_size=2&page_token={token}"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(titles(&body), vec!["Zeta"]);
    assert_eq!(body["filtered_count"].as_i64(), Some(3), "{body:?}");
    assert!(body["next_page_token"].is_null(), "{body:?}");

    // Search composes with the tag filter on the same authoritative query.
    let (status, body) = call(
        &ctx,
        &format!("/api/v2/threads?tags={alpha}&sort=title&search=zet"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(titles(&body), vec!["Zeta"]);
    assert_eq!(body["filtered_count"].as_i64(), Some(1), "{body:?}");

    // Position ordering keeps the server's queue order under the filter.
    let (status, body) = call(&ctx, &format!("/api/v2/threads?tags={alpha}")).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(titles(&body), vec!["Zeta", "Xray", "Victor"]);
}

/// A page cursor cannot cross tag-filter contexts (#8277).
#[tokio::test]
async fn page_token_cannot_cross_tag_filter_contexts() {
    let ctx = setup("tag-cursor").await;
    let mut conn = conn(&ctx).await;
    let alpha = tag(&conn, "Alpha", "private", Some(ctx.user_id)).await;
    let beta = tag(&conn, "Beta", "private", Some(ctx.user_id)).await;
    for (index, (title, tag_id)) in
        [("First", alpha), ("Second", alpha), ("Third", beta)]
            .iter()
            .enumerate()
    {
        let id = thread(&conn, ctx.user_id, title, (index + 1) as i32).await;
        issue(&conn, id, "1", "unread", 1).await;
        assign_thread(&conn, *tag_id, id).await;
    }

    let (status, body) =
        call(&ctx, &format!("/api/v2/threads?tags={alpha}&page_size=1")).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(titles(&body), vec!["First"]);
    let token = body["next_page_token"].as_str().expect("later page").to_string();

    // Same selection: the chain continues.
    let (status, body) = call(
        &ctx,
        &format!("/api/v2/threads?tags={alpha}&page_size=1&page_token={token}"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(titles(&body), vec!["Second"]);

    // A different selection: the stale cursor is rejected, not silently
    // continued under the new filter.
    let (status, body) = call(
        &ctx,
        &format!("/api/v2/threads?tags={beta}&page_size=1&page_token={token}"),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body:?}");
    assert_eq!(
        body["detail"].as_str(),
        Some("Queue page token does not match current search, sort, browse or tag filter")
    );
}

/// Malformed, oversized and out-of-scope tag selections are rejected before
/// any queue row is read (#8277).
#[tokio::test]
async fn malformed_oversized_and_out_of_scope_tag_filters_are_rejected() {
    let ctx = setup("tag-validation").await;
    let mut conn = conn(&ctx).await;
    let alpha = tag(&conn, "Alpha", "private", Some(ctx.user_id)).await;
    let series = thread(&conn, ctx.user_id, "Validated", 1).await;
    issue(&conn, series, "1", "unread", 1).await;
    assign_thread(&conn, alpha, series).await;

    let (status, body) = call(&ctx, "/api/v2/threads?tags=abc").await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body:?}");
    assert_eq!(body["detail"].as_str(), Some("Invalid tag id 'abc'"));

    let (status, body) = call(&ctx, "/api/v2/threads?tags=-1").await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body:?}");

    let oversized = (1..=21).map(|id| id.to_string()).collect::<Vec<_>>().join(",");
    let (status, body) = call(&ctx, &format!("/api/v2/threads?tags={oversized}")).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body:?}");
    assert_eq!(
        body["detail"].as_str(),
        Some("At most 20 tag filters are allowed")
    );

    // The filter belongs to the active queue only; the other collections
    // reject it instead of silently changing their meaning.
    for collection in ["completed", "excluded"] {
        let (status, body) = call(
            &ctx,
            &format!("/api/v2/threads?collection={collection}&tags={alpha}"),
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{collection} {body:?}");
        assert_eq!(
            body["detail"].as_str(),
            Some("The tags filter applies to the active queue only")
        );
    }
}

/// Browsing the filtered Queue never writes queue, tag or reading state: the
/// read is bounded, set-based and strictly read-only (#8277).
#[tokio::test]
async fn filtered_reads_never_write_queue_or_tag_state() {
    let ctx = setup("tag-readonly").await;
    let mut conn = conn(&ctx).await;
    let alpha = tag(&conn, "Alpha", "private", Some(ctx.user_id)).await;
    let series = thread(&conn, ctx.user_id, "ReadOnly", 1).await;
    let unread = issue(&conn, series, "1", "unread", 1).await;
    assign_thread(&conn, alpha, series).await;
    assign_issue(&conn, alpha, unread).await;

    let snapshot = |conn: &Client| {
        let conn = conn;
        async move {
            let assignments: i64 = conn
                .query_one("SELECT count(*) FROM tag_assignments_arc", &[])
                .await
                .unwrap()
                .get(0);
            let threads: Vec<(i32, i32, String, i32)> = conn
                .query(
                    "SELECT id, queue_position, status, issues_remaining
                     FROM threads ORDER BY id",
                    &[],
                )
                .await
                .unwrap()
                .iter()
                .map(|row| row.get(0), )
                .collect();
            (assignments, threads)
        }
    };
    let before = snapshot(&conn).await;

    for path in [
        format!("/api/v2/threads?tags={alpha}"),
        format!("/api/v2/threads?tags={alpha}&browse=ready"),
        "/api/v2/threads?tags=&search=readonly".to_string(),
    ] {
        let (status, body) = call(&ctx, &path).await;
        assert_eq!(status, StatusCode::OK, "{path} {body:?}");
    }

    let after = snapshot(&conn).await;
    assert_eq!(before, after, "a filtered read must not write any state");
}
