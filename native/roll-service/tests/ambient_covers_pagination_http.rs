#![allow(clippy::unwrap_used, clippy::expect_used)]
//! PostgreSQL-backed HTTP regressions for ambient cover pagination (#6863):
//! more than 64 usable covers, repeated URLs, missing/invalid mappings, a
//! second reader, continuation advancement, stable exhaustion and the seeded
//! traversal order. Requires `RUST_ROLL_TEST_DATABASE_URL`.

#[allow(dead_code)]
mod ambient_covers_support;

use ambient_covers_support::*;
use axum::http::StatusCode;
use serde_json::Value;
use std::collections::HashSet;

const SHARED_COVER: &str = "https://img.test/shared.jpg";

type Page = (Vec<(i64, String)>, Option<String>);

fn references(body: &Value) -> Vec<(i64, String)> {
    body["references"]
        .as_array()
        .expect("references array")
        .iter()
        .map(|reference| {
            (
                reference["issue_id"].as_i64().expect("issue id"),
                reference["cover_url"]
                    .as_str()
                    .expect("cover url")
                    .to_owned(),
            )
        })
        .collect()
}

fn next_cursor(body: &Value) -> Option<String> {
    body["next_cursor"].as_str().map(str::to_owned)
}

async fn page(
    state: &std::sync::Arc<comicpile_roll_service::AppState>,
    token: &str,
    csrf: &str,
    limit: i64,
    seed: u64,
    cursor: Option<&str>,
) -> (StatusCode, Value) {
    let path = match cursor {
        Some(cursor) => format!("/api/v2/ambientCovers?limit={limit}&seed={seed}&cursor={cursor}"),
        None => format!("/api/v2/ambientCovers?limit={limit}&seed={seed}"),
    };
    send(state, get(&path, token, csrf)).await
}

async fn setup(prefix: &str) -> Session {
    let url = comicpile_roll_service::test_support::database_url().await;
    setup_user(prefix, &url).await
}

#[tokio::test]
async fn seeded_traversal_is_distinct_paged_stable_and_owner_scoped() {
    let (state, outbound, token, csrf, owner_id, _guard) = setup("ambient-owner").await;
    let (other_token, other_csrf, other_id) = register_extra_user(&state, "ambient-other").await;
    let conn = state.pool.get().await.unwrap();

    let owner_thread = thread(&conn, owner_id, "Owner Series").await;
    let mut owner_issue_ids: Vec<i32> = Vec::new();
    // 65 distinct covers: half are merely read, half are rated but unread.
    for n in 1..=65i32 {
        let status = if n % 2 == 0 { "read" } else { "unread" };
        let issue_id = issue(&conn, owner_thread, &n.to_string(), n, status).await;
        cover_identity(
            &conn,
            issue_id,
            &format!("owner-{n}"),
            &format!("https://img.test/owner-{n}.jpg"),
        )
        .await;
        if n % 2 == 1 {
            rate(&conn, owner_id, owner_thread, issue_id, 4.0).await;
        }
        owner_issue_ids.push(issue_id);
    }
    // Five issues share one URL: the canonical traversal keeps exactly one.
    let mut shared_issue_ids = Vec::new();
    for n in 1..=5i32 {
        let issue_id = issue(&conn, owner_thread, &format!("shared-{n}"), 100 + n, "read").await;
        cover_identity(&conn, issue_id, &format!("shared-{n}"), SHARED_COVER).await;
        shared_issue_ids.push(issue_id);
    }
    // One rated-only issue with its own art.
    let rated_only = issue(&conn, owner_thread, "rated-only", 200, "unread").await;
    cover_identity(
        &conn,
        rated_only,
        "rated-only",
        "https://img.test/rated-only.jpg",
    )
    .await;
    rate(&conn, owner_id, owner_thread, rated_only, 5.0).await;

    // None of these are usable references for the owner.
    let _missing_mapping = issue(&conn, owner_thread, "no-mapping", 201, "read").await;
    let blank = issue(&conn, owner_thread, "blank-cover", 202, "read").await;
    cover_identity(&conn, blank, "blank-cover", "   ").await;
    let null_cover = issue(&conn, owner_thread, "null-cover", 203, "read").await;
    identity(
        &conn,
        null_cover,
        "null-cover",
        "comicvine",
        "confirmed",
        serde_json::json!({}),
    )
    .await;
    let other_provider = issue(&conn, owner_thread, "other-provider", 204, "read").await;
    identity(
        &conn,
        other_provider,
        "other-provider",
        "marvel",
        "confirmed",
        serde_json::json!({"cover_image_url": "https://img.test/marvel.jpg"}),
    )
    .await;
    let candidate = issue(&conn, owner_thread, "candidate", 205, "read").await;
    identity(
        &conn,
        candidate,
        "candidate",
        "comicvine",
        "candidate",
        serde_json::json!({"cover_image_url": "https://img.test/candidate.jpg"}),
    )
    .await;
    let unread_unrated = issue(&conn, owner_thread, "unread-unrated", 206, "unread").await;
    cover_identity(
        &conn,
        unread_unrated,
        "unread-unrated",
        "https://img.test/unread.jpg",
    )
    .await;

    // A second reader's own covers, including the same shared URL.
    let other_thread = thread(&conn, other_id, "Other Series").await;
    let mut other_issue_ids = Vec::new();
    let mut other_urls = HashSet::new();
    for n in 1..=4i32 {
        let issue_id = issue(&conn, other_thread, &n.to_string(), n, "read").await;
        let cover = if n == 1 {
            SHARED_COVER.to_owned()
        } else {
            format!("https://img.test/other-{n}.jpg")
        };
        cover_identity(&conn, issue_id, &format!("other-{n}"), &cover).await;
        other_issue_ids.push(issue_id);
        other_urls.insert(cover);
    }
    drop(conn);

    // Registration may have used outbound mail; the projection itself never
    // performs any outbound request (and never downloads cover bytes).
    outbound.clear();

    // Full traversal, 16 at a time, over 65 owned + 1 shared + 1 rated-only.
    let expected_total = 67usize;
    let mut seen_ids: HashSet<i64> = HashSet::new();
    let mut seen_urls: HashSet<String> = HashSet::new();
    let mut sequence: Vec<i64> = Vec::new();
    let mut pages: Vec<Page> = Vec::new();
    let mut cursor: Option<String> = None;
    loop {
        let (status, body) = page(&state, &token, &csrf, 16, 7, cursor.as_deref()).await;
        assert_eq!(status, StatusCode::OK, "{body:?}");
        let refs = references(&body);
        for (issue_id, cover_url) in &refs {
            assert!(seen_ids.insert(*issue_id), "repeated issue id {issue_id}");
            assert!(
                seen_urls.insert(cover_url.clone()),
                "repeated url {cover_url}"
            );
            sequence.push(*issue_id);
        }
        let next = next_cursor(&body);
        if let Some(next) = &next {
            assert_ne!(Some(next), cursor.as_ref(), "continuation must advance");
        }
        pages.push((refs, next.clone()));
        match next {
            Some(next) => cursor = Some(next),
            None => break,
        }
    }
    assert_eq!(sequence.len(), expected_total);
    assert_eq!(seen_ids.len(), expected_total);
    assert_eq!(seen_urls.len(), expected_total);
    assert_eq!(
        pages.iter().map(|(refs, _)| refs.len()).collect::<Vec<_>>(),
        vec![16, 16, 16, 16, 3],
        "bounded pages with a short final page"
    );
    assert_eq!(
        shared_issue_ids
            .iter()
            .filter(|id| seen_ids.contains(&i64::from(**id)))
            .count(),
        1,
        "one canonical reference for a repeated URL"
    );

    // Replaying the cursor that produced the final page is idempotent.
    let final_cursor = pages[pages.len() - 2]
        .1
        .clone()
        .expect("penultimate cursor");
    let (status, replay) = page(&state, &token, &csrf, 16, 7, Some(&final_cursor)).await;
    assert_eq!(status, StatusCode::OK, "{replay:?}");
    assert_eq!(references(&replay), pages.last().unwrap().0);
    assert!(next_cursor(&replay).is_none(), "{replay:?}");

    // The same seed restarts the exact same sequence.
    let mut restarted: Vec<i64> = Vec::new();
    let mut cursor: Option<String> = None;
    loop {
        let (status, body) = page(&state, &token, &csrf, 16, 7, cursor.as_deref()).await;
        assert_eq!(status, StatusCode::OK, "{body:?}");
        restarted.extend(references(&body).into_iter().map(|(id, _)| id));
        match next_cursor(&body) {
            Some(next) => cursor = Some(next),
            None => break,
        }
    }
    assert_eq!(restarted, sequence);

    // Default page is the 64-reference maximum, then the remainder.
    let (status, first) = send(&state, get("/api/v2/ambientCovers?seed=7", &token, &csrf)).await;
    assert_eq!(status, StatusCode::OK, "{first:?}");
    assert_eq!(references(&first).len(), 64);
    let cursor = next_cursor(&first).expect("more than one page");
    let (status, second) = send(
        &state,
        get(
            &format!("/api/v2/ambientCovers?seed=7&cursor={cursor}"),
            &token,
            &csrf,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{second:?}");
    assert_eq!(references(&second).len(), 3);
    assert!(next_cursor(&second).is_none(), "{second:?}");

    // A different seed for an existing cursor is rejected, not silently mixed.
    let (status, mixed) = page(&state, &token, &csrf, 16, 99, Some(&final_cursor)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{mixed:?}");

    // The second reader only ever sees its own four references.
    let (status, other) = send(
        &state,
        get("/api/v2/ambientCovers", &other_token, &other_csrf),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{other:?}");
    let other_refs = references(&other);
    assert_eq!(other_refs.len(), 4, "{other:?}");
    let other_ids: HashSet<i64> = other_issue_ids.iter().copied().map(i64::from).collect();
    for (issue_id, cover_url) in other_refs {
        assert!(other_ids.contains(&issue_id), "foreign issue {issue_id}");
        assert!(other_urls.contains(&cover_url), "foreign cover {cover_url}");
        assert!(
            !owner_issue_ids.iter().any(|id| i64::from(*id) == issue_id),
            "owner issue leaked to the second reader"
        );
    }

    assert!(
        outbound.calls().is_empty(),
        "the ambient projection must not make outbound calls"
    );
}

#[tokio::test]
async fn compact_art_is_distinct_before_page_limit() {
    let (state, outbound, token, csrf, owner_id, _guard) = setup("ambient-art").await;
    let conn = state.pool.get().await.unwrap();
    let owner_thread = thread(&conn, owner_id, "Cover variants").await;
    const COMPACT: &str = "https://comicvine.gamespot.com/a/uploads/scale_small/2/25/123.jpg?q=1";
    const CROP: &str = "https://comicvine.gamespot.com/a/uploads/square_small/2/25/123.jpg?q=1";
    const OTHER: &str = "https://img.test/a/uploads/original/2/25/123.jpg?q=1";
    let mut ids = Vec::new();
    for (index, url) in [
        " https://comicvine.gamespot.com/a/uploads/original/2/25/123.jpg?q=1 ",
        "https://comicvine.gamespot.com/a/uploads/scale_large/2/25/123.jpg?q=1",
        "https://comicvine.gamespot.com/a/uploads/scale_medium/2/25/123.jpg?q=1",
        COMPACT,
        CROP,
        OTHER,
        "not a cover URL",
    ]
    .into_iter()
    .enumerate()
    {
        let number = (index + 1).to_string();
        let id = issue(&conn, owner_thread, &number, index as i32 + 1, "read").await;
        cover_identity(&conn, id, &number, url).await;
        ids.push(i64::from(id));
    }
    drop(conn);
    outbound.clear();

    let (status, first) = page(&state, &token, &csrf, 2, 17, None).await;
    assert_eq!(status, StatusCode::OK, "{first:?}");
    let cursor = next_cursor(&first).expect("three compact assets");
    let (status, last) = page(&state, &token, &csrf, 2, 17, Some(&cursor)).await;
    assert_eq!(status, StatusCode::OK, "{last:?}");
    assert!(next_cursor(&last).is_none(), "{last:?}");
    let mut actual = references(&first);
    assert_eq!(actual.len(), 2);
    actual.extend(references(&last));
    actual.sort();
    assert_eq!(
        actual,
        vec![
            (ids[0], COMPACT.to_owned()),
            (ids[4], CROP.to_owned()),
            (ids[5], OTHER.to_owned()),
        ]
    );
    assert!(outbound.calls().is_empty());
}
