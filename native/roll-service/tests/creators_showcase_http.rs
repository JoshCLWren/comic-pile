#![allow(clippy::unwrap_used, clippy::expect_used)]
//! DB-backed HTTP regressions for `GET /api/v2/creators/showcase` (#6513).
//! Seeds real rows (issues, threads, events, identities, mappings) so the
//! projection, its cover read and owner scoping run against the canonical
//! schema. Requires `RUST_ROLL_TEST_DATABASE_URL`.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{config::Config, router, test_support, AppState};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use tower::ServiceExt;

static NEXT_CLIENT: AtomicUsize = AtomicUsize::new(1);
type Conn = deadpool_postgres::Object;

struct Reader {
    token: String,
    csrf: String,
    user_id: i32,
}

struct Fixture {
    state: Arc<AppState>,
    reader: Reader,
    other: Reader,
}

async fn send_full(
    state: &Arc<AppState>,
    request: Request<Body>,
) -> (StatusCode, Option<String>, Value) {
    let response = router(state.clone()).oneshot(request).await.unwrap();
    let status = response.status();
    let csrf = response
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .find_map(|cookie| cookie.strip_prefix("csrf_token="))
        .map(|cookie| cookie.split(';').next().unwrap_or("").to_string());
    let bytes = to_bytes(response.into_body(), 1 << 20).await.unwrap();
    (
        status,
        csrf,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

async fn send(state: &Arc<AppState>, request: Request<Body>) -> (StatusCode, Value) {
    let (status, _, body) = send_full(state, request).await;
    (status, body)
}

fn get(path: &str, token: &str, csrf: &str) -> Request<Body> {
    Request::builder()
        .method("GET")
        .uri(path)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header("x-csrf-token", csrf)
        .header("cookie", format!("csrf_token={csrf}"))
        .body(Body::empty())
        .unwrap()
}

fn unauthenticated(path: &str) -> Request<Body> {
    Request::builder()
        .method("GET")
        .uri(path)
        .body(Body::empty())
        .unwrap()
}

async fn register_reader_on(state: &Arc<AppState>, prefix: &str) -> Reader {
    let suffix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let username = format!("{prefix}-{}-{suffix}", std::process::id());
    let (status, csrf, body) = send_full(
        state,
        Request::builder()
            .method("POST")
            .uri("/api/v2/auth/register")
            .header(
                "x-forwarded-for",
                format!("2001:db8::{:x}", NEXT_CLIENT.fetch_add(1, Ordering::Relaxed)),
            )
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                json!({"username": username, "email": format!("{username}@example.com"), "password": "correct-horse-battery"}).to_string(),
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let token = body["access_token"].as_str().unwrap().to_owned();
    let csrf = csrf.expect("csrf cookie from register response");
    let conn = state.pool.get().await.unwrap();
    let user_id: i32 = conn
        .query_one("SELECT id FROM users WHERE username = $1", &[&username])
        .await
        .unwrap()
        .get(0);
    Reader {
        token,
        csrf,
        user_id,
    }
}

async fn setup() -> Fixture {
    let url = test_support::database_url().await;
    let state = Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some(test_support::TEST_JWT_SECRET.into()),
            "RUST_ROLL_POOL_SIZE" => Some("2".into()),
            _ => None,
        })
        .unwrap(),
    ));
    let _guard = test_support::reset_for_test(&state).await;
    let reader = register_reader_on(&state, "showcase-owner").await;
    let other = register_reader_on(&state, "showcase-other").await;
    Fixture {
        state,
        reader,
        other,
    }
}

async fn thread(conn: &Conn, user_id: i32, title: &str) -> i32 {
    conn.query_one(
        "INSERT INTO threads (title, issues_remaining, queue_position, status, user_id, \
         manual_creator_credits) VALUES ($1, 0, 1, 'active', $2, '[]'::json) RETURNING id",
        &[&title, &user_id],
    )
    .await
    .unwrap()
    .get(0)
}

async fn issue(conn: &Conn, thread_id: i32, number: i32, position: i32, status: &str) -> i32 {
    conn.query_one(
        "INSERT INTO issues (thread_id, issue_number, status, created_at, position) \
         VALUES ($1, $2, $3, NOW(), $4) RETURNING id",
        &[&thread_id, &number.to_string(), &status, &position],
    )
    .await
    .unwrap()
    .get(0)
}

async fn credit(
    conn: &Conn,
    issue_id: i32,
    external_id: &str,
    creator_id: i64,
    role: &str,
    name: &str,
    cover: Option<&str>,
) {
    let credits = json!([{"id": creator_id, "name": name, "role": role}]);
    let metadata = match cover {
        Some(cover) => json!({"creator_credits": credits, "image": {"medium_url": cover}}),
        None => json!({"creator_credits": credits}),
    };
    let identity: i32 = conn
        .query_one(
            "INSERT INTO external_identities (provider, entity_type, external_id, metadata_json, \
             created_at, updated_at) VALUES ('comicvine', 'issue', $1, $2, NOW(), NOW()) RETURNING id",
            &[&external_id, &metadata],
        )
        .await
        .unwrap()
        .get(0);
    conn.execute(
        "INSERT INTO issue_external_identity_mappings (issue_id, external_identity_id, status, \
         created_at, updated_at, evidence_json) VALUES ($1, $2, 'confirmed', NOW(), NOW(), '{}'::json)",
        &[&issue_id, &identity],
    )
    .await
    .unwrap();
}

async fn rate(conn: &Conn, user_id: i32, thread_id: i32, issue_id: i32, rating: f64) {
    conn.execute(
        "INSERT INTO events (type, timestamp, thread_id, issue_id, rating, user_id) \
         VALUES ('rate', NOW(), $1, $2, $3, $4)",
        &[&thread_id, &issue_id, &rating, &user_id],
    )
    .await
    .unwrap();
}

async fn rated_creator(
    conn: &Conn,
    user_id: i32,
    creator_id: i64,
    name: &str,
    count: usize,
    top_rating: f64,
) -> Vec<i32> {
    let thread_id = thread(conn, user_id, &format!("Series {creator_id}")).await;
    let mut ids = Vec::new();
    for index in 0..count {
        let issue_id = issue(conn, thread_id, index as i32 + 1, index as i32 + 1, "read").await;
        credit(
            conn,
            issue_id,
            &format!("cv-{creator_id}-{index}"),
            creator_id,
            "writer",
            name,
            Some(&format!("https://cdn.test/{creator_id}-{index}.jpg")),
        )
        .await;
        rate(
            conn,
            user_id,
            thread_id,
            issue_id,
            top_rating - index as f64 * 0.1,
        )
        .await;
        ids.push(issue_id);
    }
    ids
}

fn scenes(body: &Value) -> &Vec<Value> {
    body["scenes"].as_array().unwrap()
}

fn scene<'a>(body: &'a Value, key: &str) -> &'a Value {
    scenes(body)
        .iter()
        .find(|scene| scene["creator_key"] == key)
        .unwrap_or_else(|| panic!("missing {key}: {body:?}"))
}

fn ids(scene: &Value) -> Vec<i64> {
    scene["issues"]
        .as_array()
        .unwrap()
        .iter()
        .map(|issue| issue["issue_id"].as_i64().unwrap())
        .collect()
}

#[tokio::test]
async fn showcase_requires_authentication_and_is_owner_scoped() {
    let fixture = setup().await;
    let conn = fixture.state.pool.get().await.unwrap();
    rated_creator(&conn, fixture.reader.user_id, 100, "Writer One", 5, 5.0).await;
    rated_creator(&conn, fixture.other.user_id, 200, "Writer Two", 5, 5.0).await;
    let (status, body) = send(&fixture.state, unauthenticated("/api/v2/creators/showcase")).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "{body:?}");
    let (status, body) = send(
        &fixture.state,
        get(
            "/api/v2/creators/showcase",
            &fixture.reader.token,
            &fixture.reader.csrf,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(scenes(&body).len(), 1, "{body:?}");
    let first = &scenes(&body)[0];
    assert_eq!(first["creator_key"], "creator:100");
    assert_eq!(first["average_rating"], 4.8);
    assert_eq!(first["ratings_count"], 5);
    assert_eq!(first["reliable_sample"], true);
    assert_eq!(first["issues"].as_array().unwrap().len(), 5);
    let text = body.to_string();
    assert!(
        !text.contains("creator:200"),
        "second reader leaked: {text}"
    );
    assert!(!text.contains("https://cdn.test/200"), "cover leaked");
    let (status, summaries) = send(
        &fixture.state,
        get(
            "/api/v2/creators/summaries?keys=creator:100",
            &fixture.reader.token,
            &fixture.reader.csrf,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{summaries:?}");
    assert_eq!(
        summaries["summaries"]["creator:100"]["average_rating"],
        first["average_rating"]
    );
    assert_eq!(
        summaries["summaries"]["creator:100"]["ratings_count"],
        first["ratings_count"]
    );
    assert_eq!(summaries["coverage"], body["coverage"]);
}

fn cover_for(creator_id: i64, index: i64) -> String {
    match (creator_id, index) {
        (300, 0) | (301, 0) => "https://cdn.test/shared.jpg".to_string(),
        (302, 0) | (302, 1) => "https://cdn.test/dup302.jpg".to_string(),
        _ => format!("https://cdn.test/{creator_id}-{index}.jpg"),
    }
}

#[tokio::test]
async fn showcase_is_bounded_and_deduplicated() {
    let fixture = setup().await;
    let conn = fixture.state.pool.get().await.unwrap();
    for offset in 0..6 {
        let creator_id = 300 + offset as i64;
        let thread_id = thread(
            &conn,
            fixture.reader.user_id,
            &format!("Series {creator_id}"),
        )
        .await;
        for index in 0..8 {
            let issue_id =
                issue(&conn, thread_id, index as i32 + 1, index as i32 + 1, "read").await;
            credit(
                &conn,
                issue_id,
                &format!("cv-{creator_id}-{index}"),
                creator_id,
                "writer",
                &format!("Creator {creator_id}"),
                Some(&cover_for(creator_id, index as i64)),
            )
            .await;
            rate(
                &conn,
                fixture.reader.user_id,
                thread_id,
                issue_id,
                5.0 - index as f64 * 0.1,
            )
            .await;
        }
    }
    let (status, body) = send(
        &fixture.state,
        get(
            "/api/v2/creators/showcase",
            &fixture.reader.token,
            &fixture.reader.csrf,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["max_creator_scenes"], 4);
    assert_eq!(body["max_issues_per_scene"], 6);
    assert_eq!(body["minimum_reliable_sample"], 5);
    assert_eq!(scenes(&body).len(), 4, "{body:?}");
    let mut issue_ids = std::collections::HashSet::new();
    let mut cover_urls = std::collections::HashSet::new();
    for scene in scenes(&body) {
        let found = scene["issues"].as_array().unwrap();
        assert!(
            !found.is_empty() && found.len() <= 6,
            "scene over bound: {scene:?}"
        );
        for item in found {
            assert!(
                issue_ids.insert(item["issue_id"].as_i64().unwrap()),
                "duplicate issue id"
            );
            assert!(
                cover_urls.insert(item["cover_url"].as_str().unwrap().to_string()),
                "duplicate cover url"
            );
        }
    }
    assert!(
        issue_ids.len() <= 24,
        "four scenes may hold at most 24 distinct issues"
    );
    let mixed = &body["mixed_scene"];
    assert!(!mixed.is_null(), "{body:?}");
    for item in mixed["issues"].as_array().unwrap() {
        assert!(
            issue_ids.insert(item["issue_id"].as_i64().unwrap()),
            "mixed duplicates an issue id"
        );
        assert!(
            cover_urls.insert(item["cover_url"].as_str().unwrap().to_string()),
            "mixed duplicates a cover url"
        );
    }
}

#[tokio::test]
async fn showcase_ranks_ties_deterministically_and_excludes_unrated_issues() {
    let fixture = setup().await;
    let conn = fixture.state.pool.get().await.unwrap();
    let _ = rated_creator(&conn, fixture.reader.user_id, 400, "Zed Writer", 5, 4.0).await;
    let thread_id = thread(&conn, fixture.reader.user_id, "Zed Extras").await;
    let unrated = issue(&conn, thread_id, 1, 1, "read").await;
    credit(
        &conn,
        unrated,
        "cv-unrated",
        400,
        "writer",
        "Zed Writer",
        Some("https://cdn.test/unrated.jpg"),
    )
    .await;
    let cover_only = issue(&conn, thread_id, 2, 2, "read").await;
    credit(
        &conn,
        cover_only,
        "cv-coveronly",
        400,
        "cover",
        "Zed Writer",
        Some("https://cdn.test/cover-only.jpg"),
    )
    .await;
    rate(&conn, fixture.reader.user_id, thread_id, cover_only, 5.0).await;
    let _ = rated_creator(&conn, fixture.reader.user_id, 401, "Amy Artist", 5, 4.0).await;
    let _ = rated_creator(&conn, fixture.reader.user_id, 500, "Small Sample", 2, 5.0).await;
    let ids_502 = rated_creator(
        &conn,
        fixture.reader.user_id,
        502,
        "Reliable Sample",
        5,
        3.0,
    )
    .await;
    let no_cover = ids_502[4];
    conn.execute(
        "UPDATE external_identities e SET metadata_json = (metadata_json::jsonb - 'image')::json \
         FROM issue_external_identity_mappings m WHERE m.external_identity_id = e.id AND m.issue_id = $1",
        &[&no_cover],
    )
    .await
    .unwrap();
    let (status, body) = send(
        &fixture.state,
        get(
            "/api/v2/creators/showcase",
            &fixture.reader.token,
            &fixture.reader.csrf,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let keys: Vec<&str> = scenes(&body)
        .iter()
        .map(|scene| scene["creator_key"].as_str().unwrap())
        .collect();
    assert_eq!(
        keys,
        vec!["creator:401", "creator:400", "creator:502", "creator:500"],
        "{body:?}"
    );
    let zed = scene(&body, "creator:400");
    let zed_ids = ids(zed);
    assert_eq!(zed_ids.len(), 5, "{zed:?}");
    assert!(!zed_ids.contains(&(unrated as i64)), "unrated issue shown");
    assert!(
        !zed_ids.contains(&(cover_only as i64)),
        "non-headline issue shown"
    );
    assert!(zed["issues"]
        .as_array()
        .unwrap()
        .iter()
        .all(|issue| issue["personal_rating"].as_f64().is_some()));
    let amy = scene(&body, "creator:401");
    let mut sorted = ids(amy);
    sorted.sort_unstable();
    assert_eq!(ids(amy), sorted, "tie order must be deterministic");
    let small = scene(&body, "creator:500");
    assert_eq!(small["reliable_sample"], false);
    assert_eq!(small["ratings_count"], 2);
    assert_eq!(small["average_rating"], 4.95);
    assert_eq!(ids(small).len(), 2);
    let reliable = scene(&body, "creator:502");
    assert_eq!(reliable["reliable_sample"], true);
    assert_eq!(reliable["ratings_count"], 5);
    assert_eq!(reliable["average_rating"], 2.8);
    assert_eq!(ids(reliable).len(), 4, "one cover was lost");
    let (status, summaries) = send(
        &fixture.state,
        get(
            "/api/v2/creators/summaries?keys=creator:400",
            &fixture.reader.token,
            &fixture.reader.csrf,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{summaries:?}");
    assert_eq!(
        summaries["summaries"]["creator:400"]["average_rating"],
        zed["average_rating"]
    );
    assert_eq!(
        summaries["summaries"]["creator:400"]["ratings_count"],
        zed["ratings_count"]
    );
}

#[tokio::test]
async fn showcase_all_unrated_library_returns_a_mixed_scene_without_rating_fields() {
    let fixture = setup().await;
    let conn = fixture.state.pool.get().await.unwrap();
    let thread_a = thread(&conn, fixture.reader.user_id, "Unrated One").await;
    let thread_b = thread(&conn, fixture.reader.user_id, "Unrated Two").await;
    for (index, thread_id) in [thread_a, thread_b, thread_a].into_iter().enumerate() {
        let issue_id = issue(
            &conn,
            thread_id,
            index as i32 + 1,
            index as i32 + 1,
            "unread",
        )
        .await;
        credit(
            &conn,
            issue_id,
            &format!("cv-unrated-{index}"),
            600,
            "writer",
            "Unrated Writer",
            Some(&format!("https://cdn.test/unrated-{index}.jpg")),
        )
        .await;
    }
    let (status, body) = send(
        &fixture.state,
        get(
            "/api/v2/creators/showcase",
            &fixture.reader.token,
            &fixture.reader.csrf,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert!(scenes(&body).is_empty(), "{body:?}");
    let mixed = &body["mixed_scene"];
    assert!(!mixed.is_null(), "{body:?}");
    assert_eq!(mixed["kind"], "mixed_collection");
    assert_eq!(mixed["issues"].as_array().unwrap().len(), 3);
    assert!(mixed["average_rating"].is_null());
    assert!(mixed["ratings_count"].is_null());
    assert!(mixed["creator_key"].is_null());
    for item in mixed["issues"].as_array().unwrap() {
        assert!(item["personal_rating"].is_null());
    }
    let text = body.to_string();
    assert!(!text.contains("average_rating"), "{text}");
    assert!(!text.contains("ratings_count"), "{text}");
    assert!(!text.contains("personal_rating"), "{text}");
    assert!(!text.contains("creator_key"), "{text}");
}
