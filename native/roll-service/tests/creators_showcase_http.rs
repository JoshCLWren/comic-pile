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
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};
use tower::ServiceExt;

static NEXT_TEST_CLIENT: AtomicUsize = AtomicUsize::new(1);

fn unique_suffix() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos()
}

async fn setup_user(
    prefix: &str,
) -> (
    Arc<AppState>,
    String,
    String,
    i32,
    tokio::sync::MutexGuard<'static, ()>,
) {
    let url = test_support::database_url().await;
    let state = Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some("synthetic-roll-routes-secret".into()),
            "RUST_ROLL_POOL_SIZE" => Some("2".into()),
            _ => None,
        })
        .unwrap(),
    ));
    let guard = test_support::reset_for_test(&state).await;
    let username = format!("{prefix}-{}-{}", std::process::id(), unique_suffix());
    let (token, csrf, user_id) = register_user(&state, &username).await;
    (state, token, csrf, user_id, guard)
}

async fn register_user(state: &Arc<AppState>, username: &str) -> (String, String, i32) {
    let response = router(state.clone())
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v2/auth/register")
                .header(
                    "x-forwarded-for",
                    format!(
                        "2001:db8::{:x}",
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
    let status = response.status();
    let csrf = response
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|cookie| cookie.to_str().ok())
        .find_map(|cookie| cookie.strip_prefix("csrf_token="))
        .and_then(|cookie| cookie.split(';').next())
        .expect("csrf cookie")
        .to_owned();
    let bytes = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let token = body["access_token"].as_str().unwrap().to_owned();
    let user_id: i32 = state
        .pool
        .get()
        .await
        .unwrap()
        .query_one("SELECT id FROM users WHERE username = $1", &[&username])
        .await
        .unwrap()
        .get(0);
    (token, csrf, user_id)
}

async fn send(state: &Arc<AppState>, request: Request<Body>) -> (StatusCode, Value) {
    let response = router(state.clone()).oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

fn authed(method: &str, path: &str, token: &str, csrf: &str, body: Option<Value>) -> Request<Body> {
    let builder = Request::builder()
        .method(method)
        .uri(path)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header("x-csrf-token", csrf)
        .header(header::COOKIE, format!("csrf_token={csrf}"));
    if let Some(body) = body {
        builder
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .unwrap()
    } else {
        builder.body(Body::empty()).unwrap()
    }
}

fn get(path: &str, token: &str, csrf: &str) -> Request<Body> {
    authed("GET", path, token, csrf, None)
}

type Conn = deadpool_postgres::Object;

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

async fn issue(conn: &Conn, thread_id: i32, number: &str, position: i32, status: &str) -> i32 {
    conn.query_one(
        "INSERT INTO issues (thread_id, issue_number, status, created_at, position) \
         VALUES ($1, $2, $3, NOW(), $4) RETURNING id",
        &[&thread_id, &number, &status, &position],
    )
    .await
    .unwrap()
    .get(0)
}

async fn credit_identity(
    conn: &Conn,
    issue_id: i32,
    external_id: &str,
    credits: Value,
    cover: Option<&str>,
) {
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

fn writer(id: i64, name: &str) -> Value {
    json!({"id": id, "name": name, "role": "writer"})
}

fn cover(id: i64, name: &str) -> Value {
    json!({"id": id, "name": name, "role": "cover"})
}

async fn seed_rated_creator(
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
        let number = (index + 1).to_string();
        let issue_id = issue(conn, thread_id, &number, index as i32 + 1, "read").await;
        credit_identity(
            conn,
            issue_id,
            &format!("cv-{creator_id}-{index}"),
            json!([writer(creator_id, name)]),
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

fn unauthed(path: &str) -> Request<Body> {
    Request::builder()
        .method("GET")
        .uri(path)
        .body(Body::empty())
        .unwrap()
}

/// Seed `creator_id` with `count` rated writer issues, ratings descending
/// from `top_rating`, each with a distinct stored cover.
async fn seed_rated_creator(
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
        let number = (index + 1).to_string();
        let issue_id = issue(conn, thread_id, &number, index as i32 + 1, "read").await;
        credit_identity(
            conn,
            issue_id,
            &format!("cv-{creator_id}-{index}"),
            json!([writer(creator_id, name)]),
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

/// Seed several creators with `count` rated issues each; the covers of
/// creators 300/301 (index 0) and creator 302 (indices 0/1) are shared.
async fn seed_showcase_batch(conn: &Conn, user_id: i32, creator_ids: &[i64], count: usize) {
    for creator_id in creator_ids {
        let thread_id = thread(conn, user_id, &format!("Series {creator_id}")).await;
        for index in 0..count {
            let issue_id = issue(
                conn,
                thread_id,
                &(index + 1).to_string(),
                index as i32 + 1,
                "read",
            )
            .await;
            let cover = match (creator_id, index) {
                (300, 0) | (301, 0) => "https://cdn.test/shared.jpg".to_string(),
                (302, 0) | (302, 1) => "https://cdn.test/dup302.jpg".to_string(),
                _ => format!("https://cdn.test/{creator_id}-{index}.jpg"),
            };
            credit_identity(
                conn,
                issue_id,
                &format!("cv-{creator_id}-{index}"),
                json!([writer(*creator_id, &format!("Creator {creator_id}"))]),
                Some(&cover),
            )
            .await;
            rate(conn, user_id, thread_id, issue_id, 5.0 - index as f64 * 0.1).await;
        }
    }
}

#[tokio::test]
async fn showcase_requires_authentication_and_is_owner_scoped() {
    let (state, token, csrf, user_id, _guard) = setup_user("sc-auth").await;
    let other_username = format!("sc-other-{}", unique_suffix());
    let (_other_token, _other_csrf, other_user_id) = register_user(&state, &other_username).await;
    let conn = state.pool.get().await.unwrap();
    let _ids_100 = seed_rated_creator(&conn, user_id, 100, "Writer One", 5, 5.0).await;
    let _ids_200 = seed_rated_creator(&conn, other_user_id, 200, "Writer Two", 5, 5.0).await;

    let (status, body) = send(&state, unauthed("/api/v2/creators/showcase")).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "{body:?}");

    let (status, body) = send(&state, get("/api/v2/creators/showcase", &token, &csrf)).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let scene_list = body["scenes"].as_array().unwrap();
    assert_eq!(scene_list.len(), 1, "{body:?}");
    let scene = &scene_list[0];
    assert_eq!(scene["creator_key"], "creator:100");
    assert_eq!(scene["average_rating"].as_f64().unwrap(), 4.8);
    assert_eq!(scene["ratings_count"].as_i64().unwrap(), 5);
    assert_eq!(scene["reliable_sample"], true);
    assert_eq!(scene["issues"].as_array().unwrap().len(), 5, "{scene:?}");
    assert!(scene["issues"]
        .as_array()
        .unwrap()
        .iter()
        .all(|issue| issue["personal_rating"].as_f64().is_some()));
    let text = body.to_string();
    assert!(
        !text.contains("creator:200"),
        "second reader leaked: {text}"
    );
    assert!(
        !text.contains("https://cdn.test/200"),
        "second reader cover leaked"
    );

    let (status, summaries) = send(
        &state,
        get("/api/v2/creators/summaries?keys=creator:100", &token, &csrf),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{summaries:?}");
    assert_eq!(
        summaries["summaries"]["creator:100"]["average_rating"],
        scene["average_rating"]
    );
    assert_eq!(
        summaries["summaries"]["creator:100"]["ratings_count"],
        scene["ratings_count"]
    );
    assert_eq!(summaries["coverage"], body["coverage"]);
}

#[tokio::test]
async fn showcase_is_bounded_and_deduplicated() {
    let (state, token, csrf, user_id, _guard) = setup_user("sc-bounded").await;
    let conn = state.pool.get().await.unwrap();
    seed_showcase_batch(&conn, user_id, &[300, 301, 302, 303, 304, 305], 8).await;
    let (status, body) = send(&state, get("/api/v2/creators/showcase", &token, &csrf)).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["max_creator_scenes"].as_i64().unwrap(), 4);
    assert_eq!(body["max_issues_per_scene"].as_i64().unwrap(), 6);
    assert_eq!(body["minimum_reliable_sample"].as_i64().unwrap(), 5);
    let scenes = body["scenes"].as_array().unwrap();
    assert_eq!(scenes.len(), 4, "{body:?}");
    let mut issue_ids = std::collections::HashSet::new();
    let mut cover_urls = std::collections::HashSet::new();
    for scene in scenes {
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
    let (state, token, csrf, user_id, _guard) = setup_user("sc-ranks").await;
    let conn = state.pool.get().await.unwrap();
    let _ids_400 = seed_rated_creator(&conn, user_id, 400, "Zed Writer", 5, 4.0).await;
    let thread_id = thread(&conn, user_id, "Zed Extras").await;
    let unrated = issue(&conn, thread_id, "1", 1, "read").await;
    credit_identity(
        &conn,
        unrated,
        "cv-unrated",
        json!([writer(400, "Zed Writer")]),
        Some("https://cdn.test/unrated.jpg"),
    )
    .await;
    let cover_only = issue(&conn, thread_id, "2", 2, "read").await;
    credit_identity(
        &conn,
        cover_only,
        "cv-coveronly",
        json!([cover(400, "Zed Writer")]),
        Some("https://cdn.test/cover-only.jpg"),
    )
    .await;
    rate(&conn, user_id, thread_id, cover_only, 5.0).await;
    let _ids_401 = seed_rated_creator(&conn, user_id, 401, "Amy Artist", 5, 4.0).await;
    let _ids_500 = seed_rated_creator(&conn, user_id, 500, "Small Sample", 2, 5.0).await;
    let ids_502 = seed_rated_creator(&conn, user_id, 502, "Reliable Sample", 5, 3.0).await;
    let no_cover = ids_502[4];
    conn.execute(
        "UPDATE external_identities e SET metadata_json = (metadata_json::jsonb - 'image')::json \
         FROM issue_external_identity_mappings m WHERE m.external_identity_id = e.id AND m.issue_id = $1",
        &[&no_cover],
    )
    .await
    .unwrap();

    let (status, body) = send(&state, get("/api/v2/creators/showcase", &token, &csrf)).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let keys: Vec<&str> = body["scenes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|scene| scene["creator_key"].as_str().unwrap())
        .collect();
    assert_eq!(
        keys,
        vec!["creator:401", "creator:400", "creator:502", "creator:500"],
        "{body:?}"
    );

    let scenes = body["scenes"].as_array().unwrap();
    let zed = &scenes[1];
    let zed_ids: Vec<i64> = zed["issues"]
        .as_array()
        .unwrap()
        .iter()
        .map(|issue| issue["issue_id"].as_i64().unwrap())
        .collect();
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

    let amy = &scenes[0];
    let amy_ids: Vec<i64> = amy["issues"]
        .as_array()
        .unwrap()
        .iter()
        .map(|issue| issue["issue_id"].as_i64().unwrap())
        .collect();
    let mut sorted = amy_ids.clone();
    sorted.sort_unstable();
    assert_eq!(amy_ids, sorted, "tie order must be deterministic");

    let small = &scenes[3];
    assert_eq!(small["reliable_sample"], false);
    assert_eq!(small["ratings_count"].as_i64().unwrap(), 2);
    assert_eq!(small["average_rating"].as_f64().unwrap(), 4.95);
    assert_eq!(small["issues"].as_array().unwrap().len(), 2);

    let reliable = &scenes[2];
    assert_eq!(reliable["reliable_sample"], true);
    assert_eq!(reliable["ratings_count"].as_i64().unwrap(), 5);
    assert_eq!(reliable["average_rating"].as_f64().unwrap(), 2.8);
    assert_eq!(
        reliable["issues"].as_array().unwrap().len(),
        4,
        "one cover was lost"
    );

    let (status, summaries) = send(
        &state,
        get("/api/v2/creators/summaries?keys=creator:400", &token, &csrf),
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
    let (state, token, csrf, user_id, _guard) = setup_user("sc-unrated").await;
    let conn = state.pool.get().await.unwrap();
    let thread_id = thread(&conn, user_id, "Unrated One").await;
    for index in 0..3 {
        let issue_id = issue(
            &conn,
            thread_id,
            &(index + 1).to_string(),
            index as i32 + 1,
            "unread",
        )
        .await;
        credit_identity(
            &conn,
            issue_id,
            &format!("cv-unrated-{index}"),
            json!([writer(600, "Unrated Writer")]),
            Some(&format!("https://cdn.test/unrated-{index}.jpg")),
        )
        .await;
    }
    let (status, body) = send(&state, get("/api/v2/creators/showcase", &token, &csrf)).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["scenes"].as_array().unwrap().len(), 0, "{body:?}");
    let mixed = &body["mixed_scene"];
    assert!(!mixed.is_null(), "{body:?}");
    assert_eq!(mixed["kind"], "mixed_collection");
    assert_eq!(mixed["issues"].as_array().unwrap().len(), 3, "{mixed:?}");
    assert!(mixed.get("average_rating").is_none(), "{mixed:?}");
    assert!(mixed.get("ratings_count").is_none(), "{mixed:?}");
    assert!(mixed.get("creator_key").is_none(), "{mixed:?}");
    for item in mixed["issues"].as_array().unwrap() {
        assert!(item.get("personal_rating").is_none(), "{item:?}");
    }
    let text = body.to_string();
    assert!(!text.contains("average_rating"), "{text}");
    assert!(!text.contains("ratings_count"), "{text}");
    assert!(!text.contains("personal_rating"), "{text}");
    assert!(!text.contains("creator_key"), "{text}");
}
