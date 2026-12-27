#![allow(clippy::unwrap_used, clippy::expect_used)]
//! DB-backed regression for #7729: library search pages through a large
//! library with dense tags and credits. Every page keeps owner isolation,
//! returns each owned issue once in id order, keeps filter semantics and
//! fills tags, credits, publisher and cover year for the returned rows.
//! The search turns JIT off for its own read only, so the pooled
//! connection keeps its setting. Helpers mirror `library_search_http.rs`.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{config::Config, router, test_support, AppState};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};
use tokio_postgres::Client;
use tower::ServiceExt;

static NEXT_TEST_CLIENT: AtomicUsize = AtomicUsize::new(1);

/// 60 series of 20 issues give 1,200 owned issues.
const SERIES: i32 = 60;
const ISSUES_PER_SERIES: i32 = 20;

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

/// One pooled connection, so the JIT check reads the same session that
/// served every search request.
async fn setup_user(prefix: &str) -> Session {
    let url = test_support::database_url().await;
    let state = Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some(test_support::TEST_JWT_SECRET.into()),
            "RUST_ROLL_POOL_SIZE" => Some("1".into()),
            _ => None,
        })
        .unwrap(),
    ));
    let guard = test_support::reset_for_test(&state).await;
    let username = format!("{prefix}-{}-{}", std::process::id(), unique_suffix());
    let response = router(state.clone())
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v2/auth/register")
                .header(
                    "x-forwarded-for",
                    format!(
                        "2001:db8::77{:x}",
                        NEXT_TEST_CLIENT.fetch_add(1, Ordering::Relaxed)
                    ),
                )
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "username": username,
                        "email": format!("{username}@example.com"),
                        "password": "correct-horse-battery"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let bytes = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap();
    let token = body["access_token"].as_str().unwrap().to_owned();
    let conn = state.pool.get().await.unwrap();
    let owner: i32 = conn
        .query_one("SELECT id FROM users WHERE username = $1", &[&username])
        .await
        .unwrap()
        .get(0);
    (state, token, owner, guard)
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

/// Seeds the owner library and a stranger library in one batch.
///
/// - Thread `queue_position` is its series number, 1 to 60.
/// - Even issue positions get a confirmed ComicVine identity that credits
///   creator 7001, plus a per-series creator. Positions that divide by 10
///   also credit character 8001. All identities point at volume 555.
/// - Positions that divide by 3 are read, so the Queue scope differs.
/// - Tag "Dense" is on every fourth issue. Tag "Inherited" is on every
///   seventh series, so its issues inherit it.
/// - The stranger has 50 issues with the same credits and tag.
async fn seed(conn: &Client, owner: i32, stranger: i32) -> (i32, i32) {
    let sql = format!(
        r#"
INSERT INTO threads (user_id, title, format, issues_remaining, queue_position, status, created_at, total_issues, reading_progress)
SELECT {owner}, 'Large Series ' || n, 'Comic', {per}, n, 'active', now(), {per}, '0%'
FROM generate_series(1, {series}) AS n;
INSERT INTO issues (thread_id, issue_number, status, created_at, position)
SELECT t.id, p::text, CASE WHEN p % 3 = 0 THEN 'read' ELSE 'unread' END, now(), p
FROM threads t CROSS JOIN generate_series(1, {per}) AS p
WHERE t.user_id = {owner};
INSERT INTO threads (user_id, title, format, issues_remaining, queue_position, status, created_at, total_issues, reading_progress)
VALUES ({stranger}, 'Large Series stranger', 'Comic', 50, 1, 'active', now(), 50, '0%');
INSERT INTO issues (thread_id, issue_number, status, created_at, position)
SELECT t.id, p::text, 'unread', now(), p
FROM threads t CROSS JOIN generate_series(1, 50) AS p
WHERE t.user_id = {stranger};
INSERT INTO external_identities (provider, entity_type, external_id, metadata_json, created_at, updated_at)
VALUES ('comicvine', 'series', '555', '{{"publisher": {{"name": "Large Pub"}}}}'::json, now(), now());
INSERT INTO external_identities (provider, entity_type, external_id, metadata_json, created_at, updated_at)
-- Numeric ids, as in production, so the import fills the typed rows (#7879).
SELECT 'comicvine', 'issue', (772900000000 + i.id)::text,
       json_build_object(
         'person_credits', json_build_array(
             json_build_object('id', '7001', 'name', 'Shared Writer'),
             json_build_object('id', (9000 + COALESCE(t.queue_position, 0))::text, 'name', 'Series Artist')),
         'character_credits', CASE WHEN i.position % 10 = 0
             THEN json_build_array(json_build_object('id', '8001', 'name', 'Rare Hero'))
             ELSE '[]'::json END,
         'image', json_build_object('original_url', 'https://cdn.test/' || i.id || '.jpg'),
         'cover_date', '2001-02-03',
         'volume', json_build_object('id', '555')),
       now(), now()
FROM issues i JOIN threads t ON t.id = i.thread_id
WHERE t.user_id IN ({owner}, {stranger}) AND i.position % 2 = 0;
INSERT INTO issue_external_identity_mappings
    (issue_id, external_identity_id, status, confidence, created_at, updated_at)
SELECT i.id, e.id, 'confirmed', 0.9, now(), now()
FROM issues i JOIN external_identities e ON e.external_id = (772900000000 + i.id)::text;
"#,
        owner = owner,
        stranger = stranger,
        series = SERIES,
        per = ISSUES_PER_SERIES,
    );
    conn.batch_execute(&sql).await.unwrap();
    let dense = tag(conn, "Dense", owner).await;
    let inherited = tag(conn, "Inherited", owner).await;
    conn.execute(
        "INSERT INTO tag_assignments_arc (tag_id, created_at, issue_id, thread_id, custom_cbl_list_id)
         SELECT $1, now(), i.id, NULL, NULL
         FROM issues i JOIN threads t ON t.id = i.thread_id
         WHERE t.user_id IN ($2, $3) AND i.position % 4 = 0",
        &[&dense, &owner, &stranger],
    )
    .await
    .unwrap();
    conn.execute(
        "INSERT INTO tag_assignments_arc (tag_id, created_at, issue_id, thread_id, custom_cbl_list_id)
         SELECT $1, now(), NULL, t.id, NULL
         FROM threads t WHERE t.user_id = $2 AND t.queue_position % 7 = 0",
        &[&inherited, &owner],
    )
    .await
    .unwrap();
    (dense, inherited)
}

async fn tag(conn: &Client, name: &str, owner: i32) -> i32 {
    conn.query_one(
        "INSERT INTO tags (name, normalized_name, scope, owner_user_id, color, created_at, updated_at)
         VALUES ($1, $2, 'private', $3, 'red', now(), now()) RETURNING id",
        &[&name, &name.to_lowercase(), &owner],
    )
    .await
    .unwrap()
    .get(0)
}

async fn stranger(conn: &Client) -> i32 {
    conn.query_one(
        "INSERT INTO users (username, email, password_hash) VALUES ($1, $2, 'hash') RETURNING id",
        &[
            &format!("large-stranger-{}", unique_suffix()),
            &format!("large-{}@example.com", unique_suffix()),
        ],
    )
    .await
    .unwrap()
    .get(0)
}

/// Owned issue ids that match `condition`, in id order.
async fn expected(conn: &Client, owner: i32, condition: &str) -> Vec<i64> {
    conn.query(
        &format!(
            "SELECT i.id::bigint FROM issues i JOIN threads t ON t.id = i.thread_id
             WHERE t.user_id = $1 AND ({condition}) ORDER BY i.id"
        ),
        &[&owner],
    )
    .await
    .unwrap()
    .iter()
    .map(|row| row.get(0))
    .collect()
}

/// Follows `next_page_token` to the end. Checks that each page is in id
/// order, holds at most `limit` rows, and never repeats an id.
async fn walk(
    state: &Arc<AppState>,
    token: &str,
    query: &str,
    limit: usize,
) -> (Vec<i64>, Vec<Value>) {
    let mut ids = Vec::new();
    let mut items = Vec::new();
    let mut page_token: Option<String> = None;
    loop {
        let mut path = format!("/api/v2/library/issueMatches?limit={limit}{query}");
        if let Some(ref value) = page_token {
            path.push_str(&format!("&page_token={value}"));
        }
        let (status, body) = get(state, token, &path).await;
        assert_eq!(status, StatusCode::OK, "{path}: {body:?}");
        let page = body["items"].as_array().unwrap();
        assert!(page.len() <= limit, "{path} returned {}", page.len());
        for item in page {
            let id = item["issue_id"].as_i64().unwrap();
            assert!(ids.last().is_none_or(|last| *last < id), "{path}: {id}");
            ids.push(id);
            items.push(item.clone());
        }
        page_token = body["next_page_token"].as_str().map(str::to_owned);
        if page_token.is_none() {
            break;
        }
        assert_eq!(page.len(), limit, "{path}: a short page has no next page");
    }
    let unique: BTreeSet<_> = ids.iter().collect();
    assert_eq!(unique.len(), ids.len(), "{query}: repeated id");
    (ids, items)
}

fn tag_names(item: &Value) -> BTreeSet<String> {
    item["effective_tags"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tag| tag["name"].as_str().unwrap().to_owned())
        .collect()
}

fn has_facet(item: &Value, kind: &str, value: &str) -> bool {
    item["facets"]
        .as_array()
        .unwrap()
        .iter()
        .any(|facet| facet["kind"] == kind && facet["value"] == value)
}

#[tokio::test]
async fn large_library_pages_once_each_with_filters_and_enrichment_7729() {
    let (state, token, owner, _guard) = setup_user("large-7729").await;
    let conn = state.pool.get().await.unwrap();
    let stranger = stranger(&conn).await;
    let (dense, inherited) = seed(&conn, owner, stranger).await;
    let all = expected(&conn, owner, "true").await;
    let dense_ids = expected(&conn, owner, "i.position % 4 = 0").await;
    let creator_ids = expected(&conn, owner, "i.position % 2 = 0").await;
    let inherited_rare_ids = expected(
        &conn,
        owner,
        "t.queue_position % 7 = 0 AND i.position % 10 = 0",
    )
    .await;
    let queue_ids = expected(&conn, owner, "i.status = 'unread'").await;
    let jit_before: String = conn
        .query_one("SELECT current_setting('jit')", &[])
        .await
        .unwrap()
        .get(0);
    drop(conn);
    assert_eq!(all.len(), (SERIES * ISSUES_PER_SERIES) as usize);

    // Every owned issue comes back once, in id order, at both page sizes.
    for limit in [25, 100] {
        let (ids, _) = walk(&state, &token, "", limit).await;
        assert_eq!(ids, all, "limit {limit}");
    }
    let (ids, _) = walk(&state, &token, "&scope=queue", 100).await;
    assert_eq!(ids, queue_ids, "queue scope");

    // Tag and credit filters keep their meaning across every page.
    let (ids, items) = walk(&state, &token, &format!("&tag={dense}"), 25).await;
    assert_eq!(ids, dense_ids, "dense tag");
    assert!(items.iter().all(|item| tag_names(item).contains("Dense")));
    let (ids, _) = walk(&state, &token, "&creator=7001", 100).await;
    assert_eq!(ids, creator_ids, "shared creator");
    let (ids, items) = walk(
        &state,
        &token,
        &format!("&tag={inherited}&character=8001"),
        25,
    )
    .await;
    assert_eq!(ids, inherited_rare_ids, "inherited tag and rare character");
    assert!(!ids.is_empty());

    // Returned rows carry their own tags, credits and publishing fields.
    for item in &items {
        assert!(tag_names(item).contains("Inherited"), "{item}");
        let dense_issue = item["position"].as_i64().unwrap() % 4 == 0;
        assert_eq!(tag_names(item).contains("Dense"), dense_issue, "{item}");
        assert!(has_facet(item, "creator", "7001"), "{item}");
        assert!(has_facet(item, "character", "8001"), "{item}");
        assert_eq!(item["publisher"], "Large Pub", "{item}");
        assert_eq!(item["cover_year"], 2001, "{item}");
        let image = item["image_url"].as_str().unwrap();
        assert!(
            image.ends_with(&format!("{}.jpg", item["issue_id"])),
            "{item}"
        );
    }
    // An issue with no confirmed identity has no credits or publisher.
    let (_, items) = walk(&state, &token, "", 100).await;
    let odd = items
        .iter()
        .find(|item| item["position"].as_i64().unwrap() % 2 == 1)
        .unwrap();
    assert!(odd["facets"].as_array().unwrap().is_empty(), "{odd}");
    assert!(odd["publisher"].is_null(), "{odd}");

    // The search changes JIT only inside its own read transaction.
    let conn = state.pool.get().await.unwrap();
    let jit_after: String = conn
        .query_one("SELECT current_setting('jit')", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(jit_before, jit_after);
}
