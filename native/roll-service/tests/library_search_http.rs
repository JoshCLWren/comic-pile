#![allow(clippy::unwrap_used, clippy::expect_used)]
//! PostgreSQL-backed HTTP regressions for #5959: owner-scoped ComicVine
//! metadata facets and bounded library/Queue search. Every request travels
//! through the mounted native router against the canonical disposable schema;
//! no provider socket is opened. Requires `RUST_ROLL_TEST_DATABASE_URL`.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{config::Config, router, test_support, AppState};
use serde_json::{json, Value};
use std::sync::Arc;
use tokio_postgres::Client;
use tower::ServiceExt;
#[path = "support/comicvine_fixture_id.rs"]
mod comicvine_fixture_id;
use comicvine_fixture_id::comicvine_fixture_id;

fn unique_suffix() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos()
}

type Session = (
    Arc<AppState>,
    String,
    i32,
    tokio::sync::MutexGuard<'static, ()>,
);

async fn setup_user(prefix: &str) -> Session {
    let url = test_support::database_url().await;
    let state = Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some(test_support::TEST_JWT_SECRET.into()),
            "RUST_ROLL_POOL_SIZE" => Some("3".into()),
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
    let (token, _csrf, owner) =
        comicpile_roll_service::test_support::seeded_user::seed_user(&state, &username).await;

    (state, token, owner, guard)
}

async fn stranger(conn: &Client, prefix: &str) -> i32 {
    conn.query_one(
        "INSERT INTO users (username, email, password_hash) VALUES ($1, $2, 'hash') RETURNING id",
        &[
            &format!("{prefix}-stranger-{}", unique_suffix()),
            &format!("{prefix}-{}@example.com", unique_suffix()),
        ],
    )
    .await
    .unwrap()
    .get(0)
}

async fn get(state: &Arc<AppState>, token: &str, path: &str) -> (StatusCode, Value) {
    let response = router(state.clone())
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(path)
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 4 * 1024 * 1024)
        .await
        .unwrap();
    (
        status,
        serde_json::from_slice(&bytes)
            .unwrap_or_else(|_| json!({ "raw": String::from_utf8_lossy(&bytes).to_string() })),
    )
}

async fn thread(conn: &Client, owner: i32, title: &str, queue_position: i32) -> i32 {
    conn.query_one(
        "INSERT INTO threads (user_id, title, format, issues_remaining, queue_position, status, created_at, total_issues, reading_progress)
         VALUES ($1, $2, 'Comic', 3, $3, 'active', now(), 3, '0%') RETURNING id",
        &[&owner, &title, &queue_position],
    )
    .await
    .unwrap()
    .get(0)
}

async fn issue(conn: &Client, thread_id: i32, number: &str, status: &str, position: i32) -> i32 {
    conn.query_one(
        "INSERT INTO issues (thread_id, issue_number, status, created_at, position)
         VALUES ($1, $2, $3, now(), $4) RETURNING id",
        &[&thread_id, &number, &status, &position],
    )
    .await
    .unwrap()
    .get(0)
}

async fn identity(conn: &Client, label: &str, metadata: Value) -> i32 {
    // Numeric ids, as in production, so the import fills the typed row (#7879).
    let external_id = comicvine_fixture_id(label);
    conn.query_one(
        "INSERT INTO external_identities (provider, entity_type, external_id, metadata_json, created_at, updated_at)
         VALUES ('comicvine', 'issue', $1, $2, now(), now()) RETURNING id",
        &[&external_id, &metadata],
    )
    .await
    .unwrap()
    .get(0)
}

async fn mapping(conn: &Client, issue_id: i32, identity_id: i32, status: &str) {
    conn.execute(
        "INSERT INTO issue_external_identity_mappings
            (issue_id, external_identity_id, status, confidence, created_at, updated_at)
         VALUES ($1, $2, $3, 0.9, now(), now())",
        &[&issue_id, &identity_id, &status],
    )
    .await
    .unwrap();
}

async fn tag(conn: &Client, name: &str, scope: &str, owner: Option<i32>) -> i32 {
    conn.query_one(
        "INSERT INTO tags (name, normalized_name, scope, owner_user_id, color, created_at, updated_at)
         VALUES ($1, $2, $3, $4, 'red', now(), now()) RETURNING id",
        &[&name, &name.to_lowercase(), &scope, &owner],
    )
    .await
    .unwrap()
    .get(0)
}

fn metadata(character_id: &str, character_name: &str, image: &str) -> Value {
    json!({
        "characters": [{"id": character_id, "name": character_name}],
        "teams": [{"id": "7", "name": "Team A"}],
        "image": {"original_url": image},
        "raw_provider_payload": {"id": 1}
    })
}

fn group<'a>(body: &'a Value, kind: &str) -> &'a Value {
    body["groups"]
        .as_array()
        .unwrap()
        .iter()
        .find(|group| group["kind"] == kind)
        .unwrap_or_else(|| panic!("missing {kind} group"))
}

#[tokio::test]
async fn facets_are_distinct_owner_scoped_and_ignore_unconfirmed_metadata() {
    let (state, token, owner, _guard) = setup_user("facets-owner").await;
    let conn = state.pool.get().await.unwrap();
    let stranger = stranger(&conn, "facets").await;

    let owned_thread = thread(&conn, owner, "Batman", 1).await;
    let owned_issue_a = issue(&conn, owned_thread, "1", "unread", 1).await;
    let owned_issue_b = issue(&conn, owned_thread, "2", "unread", 2).await;
    let no_metadata = issue(&conn, owned_thread, "3", "unread", 3).await;
    let foreign_thread = thread(&conn, stranger, "Foreign Batman", 1).await;
    let foreign_issue = issue(&conn, foreign_thread, "1", "unread", 1).await;

    // Two distinct identities that share a display name must stay distinct.
    let batman_1 = identity(
        &conn,
        "1001",
        metadata("11", "Batman", "https://cdn.test/a.jpg"),
    )
    .await;
    let batman_2 = identity(
        &conn,
        "1002",
        metadata("12", "Batman", "https://cdn.test/b.jpg"),
    )
    .await;
    let foreign = identity(
        &conn,
        "1003",
        metadata("99", "Foreign Only", "https://cdn.test/f.jpg"),
    )
    .await;
    mapping(&conn, owned_issue_a, batman_1, "confirmed").await;
    mapping(&conn, owned_issue_b, batman_2, "confirmed").await;
    mapping(&conn, foreign_issue, foreign, "confirmed").await;
    // A candidate mapping is deliberately richer; it must never contribute.
    let candidate = identity(
        &conn,
        "1004",
        metadata("13", "Candidate Only", "https://cdn.test/c.jpg"),
    )
    .await;
    mapping(&conn, no_metadata, candidate, "candidate").await;

    let (status, body) = get(&state, &token, "/api/v2/library/facets?limit=50").await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let characters = group(&body, "character")["values"].as_array().unwrap();
    assert_eq!(characters.len(), 2, "{characters:?}");
    assert!(characters.iter().all(|value| value["name"] == "Batman"));
    assert_eq!(
        characters
            .iter()
            .map(|value| value["value"].as_str().unwrap())
            .collect::<Vec<_>>(),
        vec!["11", "12"]
    );
    assert!(characters.iter().all(|value| value["count"] == 1));
    assert!(!characters
        .iter()
        .any(|value| value["name"] == "Candidate Only"));
    assert!(!characters
        .iter()
        .any(|value| value["name"] == "Foreign Only"));
    assert_eq!(group(&body, "team")["values"].as_array().unwrap().len(), 1);
    assert_eq!(
        group(&body, "story_arc")["values"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
    // Tags are a distinct group, never mixed into provider metadata facets.
    assert_eq!(group(&body, "tag")["values"].as_array().unwrap().len(), 0);
}

#[tokio::test]
async fn search_filters_multiple_facets_and_paginates_without_duplicates() {
    let (state, token, owner, _guard) = setup_user("search").await;
    let conn = state.pool.get().await.unwrap();
    let stranger = stranger(&conn, "search").await;
    let thread_id = thread(&conn, owner, "Multi Facet Series", 1).await;
    let foreign_thread = thread(&conn, stranger, "Foreign Series", 1).await;

    let mut ids = Vec::new();
    for number in 1..=5 {
        let issue_id = issue(&conn, thread_id, &number.to_string(), "unread", number).await;
        ids.push(issue_id);
        let character = if number <= 2 { "21" } else { "22" };
        let team = if number % 2 == 0 { "31" } else { "32" };
        let meta = json!({
            "characters": [{"id": character, "name": format!("Hero {character}")}],
            "teams": [{"id": team, "name": format!("Team {team}")}],
            "image": {"original_url": format!("https://cdn.test/{number}.jpg")}
        });
        let identity_id = identity(&conn, &format!("meta-{number}"), meta).await;
        mapping(&conn, issue_id, identity_id, "confirmed").await;
    }
    let foreign_issue = issue(&conn, foreign_thread, "1", "unread", 1).await;
    let foreign_identity = identity(&conn, "foreign-meta", metadata("21", "Hero 21", "x")).await;
    mapping(&conn, foreign_issue, foreign_identity, "confirmed").await;

    // Private tags stay with their owner and combine with metadata facets.
    let tag_id = tag(&conn, "Favourite", "private", Some(owner)).await;
    conn.execute(
        "INSERT INTO tag_assignments_arc (tag_id, created_at, issue_id, thread_id, custom_cbl_list_id)
         VALUES ($1, now(), $2, NULL, NULL)",
        &[&tag_id, &ids[0]],
    )
    .await
    .unwrap();
    let foreign_tag_id = tag(&conn, "Favourite", "private", Some(stranger)).await;
    conn.execute(
        "INSERT INTO tag_assignments_arc (tag_id, created_at, issue_id, thread_id, custom_cbl_list_id)
         VALUES ($1, now(), $2, NULL, NULL)",
        &[&foreign_tag_id, &foreign_issue],
    )
    .await
    .unwrap();
    let (status, body) = get(
        &state,
        &token,
        &format!("/api/v2/library/issueMatches?tag={tag_id}&character=21"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let items = body["items"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["issue_id"].as_i64(), Some(ids[0] as i64));
    assert_eq!(items[0]["effective_tags"][0]["scope"], "private");
    let (status, body) = get(
        &state,
        &token,
        &format!("/api/v2/library/issueMatches?tag={foreign_tag_id}"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert!(body["items"].as_array().unwrap().is_empty());

    // A global tag is visible to every reader and still combines with facets.
    let global_tag_id = tag(&conn, "Classic", "global", None).await;
    conn.execute(
        "INSERT INTO tag_assignments_arc (tag_id, created_at, issue_id, thread_id, custom_cbl_list_id)
         VALUES ($1, now(), $2, NULL, NULL)",
        &[&global_tag_id, &ids[1]],
    )
    .await
    .unwrap();
    let (status, body) = get(
        &state,
        &token,
        &format!("/api/v2/library/issueMatches?tag={global_tag_id}"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let items = body["items"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["effective_tags"][0]["scope"], "global");

    // Same-kind values OR, different kinds AND; foreign rows never appear.
    let (status, body) = get(
        &state,
        &token,
        "/api/v2/library/issueMatches?character=21,22&team=31&limit=100",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let items = body["items"].as_array().unwrap();
    assert_eq!(items.len(), 2, "{body:?}");
    assert!(items
        .iter()
        .all(|item| item["issue_id"].as_i64().unwrap() != foreign_issue as i64));
    assert!(items
        .iter()
        .all(|item| item["thread_title"] == "Multi Facet Series"));

    // Walk every page with a tiny limit; no issue repeats and the cursor ends.
    let mut seen = Vec::new();
    let mut token_param: Option<String> = None;
    let deadline = std::time::Instant::now() + test_support::HANG_GUARD_TIMEOUT;
    loop {
        let mut path = "/api/v2/library/issueMatches?scope=library&limit=2".to_owned();
        if let Some(ref page_token) = token_param {
            path.push_str(&format!("&page_token={page_token}"));
        }
        let (status, body) = get(&state, &token, &path).await;
        assert_eq!(status, StatusCode::OK, "{body:?}");
        let page = body["items"].as_array().unwrap();
        assert!(page.len() <= 2);
        for item in page {
            let id = item["issue_id"].as_i64().unwrap();
            assert!(!seen.contains(&id), "duplicate issue {id}");
            assert_eq!(item["thread_title"], "Multi Facet Series");
            seen.push(id);
        }
        token_param = body["next_page_token"].as_str().map(str::to_owned);
        if token_param.is_none() || std::time::Instant::now() >= deadline {
            break;
        }
    }
    assert_eq!(seen.len(), ids.len());
    assert!(token_param.is_none(), "pagination did not terminate");

    // Bad cursors and unknown scopes fail before any database work.
    let (status, _) = get(
        &state,
        &token,
        "/api/v2/library/issueMatches?page_token=broken",
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = get(&state, &token, "/api/v2/library/issueMatches?scope=secret").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn search_preserves_cdn_urls_and_queue_scope_is_server_side() {
    let (state, token, owner, _guard) = setup_user("scope").await;
    let conn = state.pool.get().await.unwrap();
    let queued = thread(&conn, owner, "Queued", 1).await;
    let parked = thread(&conn, owner, "Parked", 0).await;
    // A stale completed thread that still carries a queue position is library
    // content, never Queue content (#5959).
    let completed = thread(&conn, owner, "Completed", 1).await;
    conn.execute(
        "UPDATE threads SET status = 'completed' WHERE id = $1",
        &[&completed],
    )
    .await
    .unwrap();
    let queued_issue = issue(&conn, queued, "4", "unread", 1).await;
    let parked_issue = issue(&conn, parked, "5", "unread", 1).await;
    let completed_issue = issue(&conn, completed, "6", "unread", 1).await;
    let cdn = "https://comicvine.gamespot.com/a/uploads/original/9/9/9/42_original.png?token=x";
    let identity_id = identity(&conn, "cdn-1", metadata("41", "Hero", cdn)).await;
    mapping(&conn, queued_issue, identity_id, "confirmed").await;

    let (status, body) = get(&state, &token, "/api/v2/library/issueMatches?scope=library").await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let items = body["items"].as_array().unwrap();
    assert_eq!(items.len(), 3);
    let hit = items
        .iter()
        .find(|item| item["issue_id"].as_i64() == Some(queued_issue as i64))
        .unwrap();
    assert_eq!(
        hit["image_url"].as_str(),
        Some(cdn),
        "CDN URL must be verbatim"
    );
    assert_eq!(hit["facets"][0]["kind"], "character");
    assert_eq!(hit["facets"][1]["kind"], "team");
    // An owned issue with no confirmed metadata is still searchable and simply
    // contributes no facets or cover.
    let parked_hit = items
        .iter()
        .find(|item| item["issue_id"].as_i64() == Some(parked_issue as i64))
        .unwrap();
    assert!(parked_hit["facets"].as_array().unwrap().is_empty());
    assert!(parked_hit["image_url"].is_null());

    let (status, body) = get(&state, &token, "/api/v2/library/issueMatches?scope=queue").await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let items = body["items"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["issue_id"].as_i64(), Some(queued_issue as i64));
    assert_ne!(items[0]["issue_id"].as_i64(), Some(parked_issue as i64));
    assert_ne!(items[0]["issue_id"].as_i64(), Some(completed_issue as i64));

    // Suggestions narrow each group without a second request.
    let (status, body) = get(&state, &token, "/api/v2/library/facets?q=Hero&limit=50").await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["query"], "Hero");
    assert_eq!(
        group(&body, "character")["values"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(group(&body, "team")["values"].as_array().unwrap().len(), 0);
}

#[tokio::test]
async fn routes_require_authentication_before_database_access() {
    let url = test_support::database_url().await;
    let state = Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some(test_support::TEST_JWT_SECRET.into()),
            _ => None,
        })
        .unwrap(),
    ));
    for path in ["/api/v2/library/facets", "/api/v2/library/issueMatches"] {
        let response = router(state.clone())
            .oneshot(Request::builder().uri(path).body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED, "{path}");
    }
}

/// #8261: library search title matching ignores case, spacing, hyphens and
/// punctuation on both sides, treats the query's wildcard characters as
/// literal, preserves issue-number matching, and stays owner-scoped.
#[tokio::test]
async fn issue_search_matches_titles_punctuation_insensitively() {
    let (state, token, owner, _guard) = setup_user("libsearch-punct").await;
    let conn = state.pool.get().await.unwrap();
    let stranger = stranger(&conn, "libsearch-punct").await;
    let star = thread(&conn, owner, "Star-Lord", 1).await;
    let star_issue = issue(&conn, star, "1", "unread", 1).await;
    let spider = thread(&conn, owner, "Spider-Man", 2).await;
    let spider_issue = issue(&conn, spider, "2", "unread", 1).await;
    let batman = thread(&conn, owner, "Batman", 3).await;
    let batman_issue = issue(&conn, batman, "3", "unread", 1).await;
    let foreign = thread(&conn, stranger, "Star-Lord of Another", 1).await;
    let foreign_issue = issue(&conn, foreign, "9", "unread", 1).await;

    for query in ["starlord", "Star-Lord", "STAR-LORD"] {
        let (status, body) = get(
            &state,
            &token,
            &format!("/api/v2/library/issueMatches?scope=library&q={query}"),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{query}: {body:?}");
        let items = body["items"].as_array().unwrap();
        assert_eq!(
            items
                .iter()
                .map(|item| item["issue_id"].as_i64().unwrap())
                .collect::<Vec<_>>(),
            vec![star_issue as i64],
            "query {query} must find only the Star-Lord series"
        );
    }

    for query in ["spiderman", "Spider-Man"] {
        let (status, body) = get(
            &state,
            &token,
            &format!("/api/v2/library/issueMatches?scope=library&q={query}"),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{query}: {body:?}");
        let items = body["items"].as_array().unwrap();
        assert_eq!(
            items
                .iter()
                .map(|item| item["issue_id"].as_i64().unwrap())
                .collect::<Vec<_>>(),
            vec![spider_issue as i64],
            "query {query} must find only the Spider-Man series"
        );
    }

    // A query with a space must normalize like the hyphenated form.
    let (status, body) = get(
        &state,
        &token,
        "/api/v2/library/issueMatches?scope=library&q=star%20lord",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let items = body["items"].as_array().unwrap();
    assert_eq!(
        items
            .iter()
            .map(|item| item["issue_id"].as_i64().unwrap())
            .collect::<Vec<_>>(),
        vec![star_issue as i64],
        "a spaced query must find the Star-Lord series"
    );

    for query in ["nope", "!!!", "-"] {
        let (status, body) = get(
            &state,
            &token,
            &format!("/api/v2/library/issueMatches?scope=library&q={query}"),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{query}: {body:?}");
        assert_eq!(
            body["items"],
            json!([]),
            "query {query} must match nothing"
        );
    }

    // The issue-number match is preserved.
    let (status, body) =
        get(&state, &token, "/api/v2/library/issueMatches?scope=library&q=3").await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let items = body["items"].as_array().unwrap();
    assert_eq!(
        items
            .iter()
            .map(|item| item["issue_id"].as_i64().unwrap())
            .collect::<Vec<_>>(),
        vec![batman_issue as i64]
    );
    assert!(
        !items
            .iter()
            .any(|item| item["issue_id"].as_i64() == Some(foreign_issue as i64)),
        "another reader's rows must never match: {items:?}"
    );
}
