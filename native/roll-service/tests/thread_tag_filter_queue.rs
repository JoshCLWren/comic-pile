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
//! page boundaries, and a read never writes queue or tag state.

use axum::http::StatusCode;
use comicpile_roll_service::test_support;
use tokio_postgres::Client;

#[path = "thread_tag_filter_queue/support.rs"]
mod support;

use support::{
    assign_issue, assign_list, assign_thread, call, call_as, entry, issue, reading_list, setup,
    tag, thread, titles, unique_suffix,
};

/// Series-level assignments match their queued series, several selected tags
/// are OR-ed, and the whole-queue `active_count` stays distinct (#8277).
#[tokio::test]
async fn series_tags_match_with_or_semantics_and_keep_queue_order() {
    let ctx = setup("tag-series").await;
    let conn = ctx.state.pool.get().await.unwrap();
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
    let (status, body) = call(&ctx, &format!("/api/v2/threads?tags={beta},{alpha}")).await;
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
    let conn = ctx.state.pool.get().await.unwrap();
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
    let conn = ctx.state.pool.get().await.unwrap();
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
    let conn = ctx.state.pool.get().await.unwrap();
    let secret = tag(&conn, "Secret", "private", Some(ctx.user_id)).await;
    let global = tag(&conn, "Universal", "global", None).await;
    let mine = thread(&conn, ctx.user_id, "Mine", 1).await;
    issue(&conn, mine, "1", "unread", 1).await;
    assign_thread(&conn, secret, mine).await;

    // A second reader on the same database cannot see the private tag.
    let (other_token, other_csrf, other_id) =
        test_support::seeded_user::seed_user(&ctx.state, &format!("other-{}", unique_suffix()))
            .await;

    let other_series = thread(&conn, other_id, "Theirs", 1).await;
    issue(&conn, other_series, "1", "unread", 1).await;
    let (status, body) =
        call_as(&ctx.state, &other_token, &other_csrf, &format!("/api/v2/threads?tags={secret}"))
            .await;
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
    let (status, body) = call_as(
        &ctx.state,
        &other_token,
        &other_csrf,
        &format!("/api/v2/threads?tags={global},{other_own}"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(titles(&body), vec!["Theirs"]);
}

/// Reading-list tags inherit through list entries, but only when the entry
/// issue is unread queue content (#8277).
#[tokio::test]
async fn reading_list_tags_inherit_only_through_unread_entries() {
    let ctx = setup("tag-list").await;
    let conn = ctx.state.pool.get().await.unwrap();
    let listy = tag(&conn, "Listy", "private", Some(ctx.user_id)).await;

    let inheriting = thread(&conn, ctx.user_id, "Inheriting", 1).await;
    let inheriting_issue = issue(&conn, inheriting, "1", "unread", 1).await;
    let list_a = reading_list(&conn, ctx.user_id, "List A").await;
    entry(&conn, list_a, inheriting_issue, 1).await;
    assign_list(&conn, listy, list_a).await;

    // The same list tag whose only entry is read: not unread queue content.
    let read_entry = thread(&conn, ctx.user_id, "Read Entry", 2).await;
    let read_entry_issue = issue(&conn, read_entry, "1", "read", 1).await;
    let list_b = reading_list(&conn, ctx.user_id, "List B").await;
    entry(&conn, list_b, read_entry_issue, 1).await;
    assign_list(&conn, listy, list_b).await;

    // A list with one read entry and one unread entry matches through the
    // unread entry only.
    let mixed_list = thread(&conn, ctx.user_id, "Mixed List", 3).await;
    let read_member = issue(&conn, mixed_list, "1", "read", 1).await;
    let unread_member = issue(&conn, mixed_list, "2", "unread", 2).await;
    let list_c = reading_list(&conn, ctx.user_id, "List C").await;
    entry(&conn, list_c, read_member, 1).await;
    entry(&conn, list_c, unread_member, 2).await;
    assign_list(&conn, listy, list_c).await;

    let (status, body) = call(&ctx, &format!("/api/v2/threads?tags={listy}")).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(titles(&body), vec!["Inheriting", "Mixed List"]);
    assert_eq!(body["filtered_count"].as_i64(), Some(2), "{body:?}");
    assert_eq!(body["active_count"].as_i64(), Some(3), "{body:?}");
}

/// Reading-list inheritance never crosses account boundaries: a tag attached
/// to another reader's list must not match through an entry pointing at this
/// reader's unread issue (#8277).
#[tokio::test]
async fn reading_list_tag_does_not_match_another_readers_list() {
    let ctx = setup("tag-list-owner").await;
    let conn = ctx.state.pool.get().await.unwrap();
    let physical = tag(&conn, "Physical", "private", Some(ctx.user_id)).await;

    // Viewer-owned series with an unread issue and no direct tag assignment.
    let mine = thread(&conn, ctx.user_id, "Viewer Series", 1).await;
    let my_issue = issue(&conn, mine, "1", "unread", 1).await;

    let (other_token, other_csrf, other_id) =
        test_support::seeded_user::seed_user(&ctx.state, &format!("other-{}", unique_suffix()))
            .await;

    // Another reader's reading list carries the tag and points at the viewer's
    // unread issue through a list entry.
    let foreign_list = reading_list(&conn, other_id, "Foreign List").await;
    entry(&conn, foreign_list, my_issue, 1).await;
    assign_list(&conn, physical, foreign_list).await;

    // The tag is visible and effective for the viewer when assigned directly,
    // so a zero match on "Viewer Series" isolates list ownership.
    let directly_tagged = thread(&conn, ctx.user_id, "Directly Tagged", 2).await;
    issue(&conn, directly_tagged, "1", "unread", 1).await;
    assign_thread(&conn, physical, directly_tagged).await;

    let (status, body) = call(&ctx, &format!("/api/v2/threads?tags={physical}")).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(titles(&body), vec!["Directly Tagged"], "{body:?}");
    assert_eq!(body["filtered_count"].as_i64(), Some(1), "{body:?}");

    // The private tag is also invisible to the other reader. Remove the
    // cross-owner entry first: the other reader's own reading snapshot rejects
    // entries pointing at issues they do not own as unresolved references.
    conn.execute("DELETE FROM custom_cbl_entries WHERE list_id = $1", &[&foreign_list])
        .await
        .unwrap();
    let (status, body) = call_as(
        &ctx.state,
        &other_token,
        &other_csrf,
        &format!("/api/v2/threads?tags={physical}"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert!(titles(&body).is_empty(), "private tag leaked: {body:?}");
}

/// The filter narrows the authoritative query before page boundaries: counts
/// describe every match, later pages still carry their matches, and the filter
/// composes with title search and server ordering (#8277).
#[tokio::test]
async fn filter_composes_with_search_sort_and_later_pages() {
    let ctx = setup("tag-pages").await;
    let conn = ctx.state.pool.get().await.unwrap();
    let alpha = tag(&conn, "Alpha", "private", Some(ctx.user_id)).await;
    // Position order and title order deliberately differ.
    let series_titles = ["Zeta", "Yankee", "Xray", "Whiskey", "Victor"];
    let mut ids = Vec::new();
    for (index, title) in series_titles.iter().enumerate() {
        let id = thread(&conn, ctx.user_id, title, (index + 1) as i32).await;
        issue(&conn, id, "1", "unread", 1).await;
        ids.push(id);
    }
    // Tag positions 1, 3 and 5 (Zeta, Xray, Victor): more matches than one
    // page, so the third match only exists on a later page.
    for id in [&ids[0], &ids[2], &ids[4]] {
        assign_thread(&conn, alpha, *id).await;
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
    let conn = ctx.state.pool.get().await.unwrap();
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

    let (status, body) = call(&ctx, &format!("/api/v2/threads?tags={alpha}&page_size=1")).await;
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
    let conn = ctx.state.pool.get().await.unwrap();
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
        assert_eq!(
            status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{collection} {body:?}"
        );
        assert_eq!(
            body["detail"].as_str(),
            Some("The tags filter applies to the active queue only")
        );
    }
}

/// Browsing the filtered Queue never writes queue or tag state: the read is
/// bounded, set-based and strictly read-only (#8277).
#[tokio::test]
async fn filtered_reads_never_write_queue_or_tag_state() {
    let ctx = setup("tag-readonly").await;
    let conn = ctx.state.pool.get().await.unwrap();
    let alpha = tag(&conn, "Alpha", "private", Some(ctx.user_id)).await;
    let series = thread(&conn, ctx.user_id, "ReadOnly", 1).await;
    let unread = issue(&conn, series, "1", "unread", 1).await;
    assign_thread(&conn, alpha, series).await;
    assign_issue(&conn, alpha, unread).await;

    async fn state_snapshot(conn: &Client) -> (i64, Vec<(i32, i32, String, i32)>) {
        let assignments: i64 = conn
            .query_one("SELECT count(*) FROM tag_assignments_arc", &[])
            .await
            .unwrap()
            .get(0);
        let threads = conn
            .query(
                "SELECT id, queue_position, status, issues_remaining
                 FROM threads ORDER BY id",
                &[],
            )
            .await
            .unwrap()
            .iter()
            .map(|row| (row.get(0), row.get(1), row.get(2), row.get(3)))
            .collect::<Vec<_>>();
        (assignments, threads)
    }
    let before = state_snapshot(&conn).await;

    for path in [
        format!("/api/v2/threads?tags={alpha}"),
        format!("/api/v2/threads?tags={alpha}&browse=ready"),
        "/api/v2/threads?tags=&search=readonly".to_string(),
    ] {
        let (status, body) = call(&ctx, &path).await;
        assert_eq!(status, StatusCode::OK, "{path} {body:?}");
    }

    let after = state_snapshot(&conn).await;
    assert_eq!(before, after, "a filtered read must not write any state");
}
