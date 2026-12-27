//! #7582: story arc groups answer from the typed arc links.

use super::reader_context_support::*;
use super::{call, confirm, identity};
use serde_json::{json, Value};

#[tokio::test]
async fn story_arc_groups_parity() {
    let (state, token, csrf, user_id, _guard) = setup_user("arc-7582").await;
    let conn = state.pool.get().await.unwrap();
    let (thread, ids) = series(
        &conn,
        user_id,
        "Local Title",
        1,
        "active",
        &[("L1", "read"), ("L2", "unread")],
    )
    .await;
    confirm(
        &conn,
        ids[0],
        "4000-101",
        json!({
            "story_arc_credits": [
                {"id": 20, "name": "Second Arc", "site_detail_url": "https://example.test/arc/20"},
                {"id": 10, "name": "First Arc"},
            ],
            "story_arc_number": 2,
            "issue_number": 7,
            "name": "Numbers",
            "cover_date": "2020-02-01",
            "site_detail_url": "https://example.test/issue/101",
            "volume": {"name": "Payload Volume"},
        }),
    )
    .await;
    // Missing values fall back to the reader's own series and issue number.
    confirm(
        &conn,
        ids[1],
        "4000-102",
        json!({"story_arcs": [{"id": 10, "name": "First Arc"}]}),
    )
    .await;
    // An unowned reference with empty and null values.
    identity(
        &conn,
        "issue",
        "4000-103",
        json!({
            "story_arc_credits": [{"id": 10, "name": "First Arc"}],
            "story_arc_number": "1",
            "issue_number": "3",
            "name": null,
            "cover_date": null,
            "volume": {},
        }),
    )
    .await;
    // No arcs at all, and an arc entry without an id, add nothing.
    identity(&conn, "issue", "4000-104", json!({"story_arc_credits": []})).await;
    identity(
        &conn,
        "issue",
        "4000-105",
        json!({"story_arc_credits": [{"name": "No Id"}]}),
    )
    .await;

    let body = call(&state, &token, &csrf, "GET", "/api/v2/storyArcGroups", None).await;
    let groups = body["groups"].as_array().unwrap();
    let summary: Vec<_> = groups
        .iter()
        .map(|group| {
            json!([
                group["comicvine_arc_id"],
                group["name"],
                group["comicvine_url"],
                group["total_reference_count"],
                group["owned_reference_count"],
            ])
        })
        .collect();
    assert_eq!(
        summary,
        vec![
            json!([10, "First Arc", null, 3, 2]),
            json!([20, "Second Arc", "https://example.test/arc/20", 1, 1]),
        ]
    );
    let full = json!({
        "comicvine_issue_id": "4000-101",
        "comicvine_url": "https://example.test/issue/101",
        "issue_id": ids[0], "thread_id": thread, "thread_title": "Local Title",
        "series_name": "Payload Volume", "issue_number": "7", "story_arc_number": "2",
        "name": "Numbers", "cover_date": "2020-02-01", "status": "read",
        "order_key": "a00000000000000000002",
    });
    assert_eq!(
        groups[0]["members"],
        json!([
            {
                "comicvine_issue_id": "4000-102", "comicvine_url": null,
                "issue_id": ids[1], "thread_id": thread, "thread_title": "Local Title",
                "series_name": "Local Title", "issue_number": "L2", "story_arc_number": null,
                "name": null, "cover_date": null, "status": "unread", "order_key": null,
            },
            {
                "comicvine_issue_id": "4000-103", "comicvine_url": null,
                "issue_id": null, "thread_id": null, "thread_title": null,
                "series_name": null, "issue_number": "3", "story_arc_number": "1",
                "name": null, "cover_date": null, "status": null,
                "order_key": "a00000000000000000001",
            },
            full,
        ])
    );
    assert_eq!(groups[1]["members"], json!([full]));

    // The arc keyset continues by arc id.
    let first = call(
        &state,
        &token,
        &csrf,
        "GET",
        "/api/v2/storyArcGroups?page_size=1",
        None,
    )
    .await;
    assert_eq!(first["groups"][0]["comicvine_arc_id"], 10);
    let next = first["next_page_token"].as_str().unwrap();
    let second = call(
        &state,
        &token,
        &csrf,
        "GET",
        &format!("/api/v2/storyArcGroups?page_size=1&page_token={next}"),
        None,
    )
    .await;
    assert_eq!(second["groups"][0]["comicvine_arc_id"], 20);
    assert_eq!(second["next_page_token"], Value::Null);
}
