#![allow(clippy::unwrap_used, clippy::expect_used)]
//! PostgreSQL-backed HTTP regressions for `GET /api/v2/creators/showcase`
//! (#6513). Seeds real integer rows (threads, issues, events, external
//! identities, mappings) so ownership, the canonical creator population,
//! cover resolution, bounds and deduplication are exercised against the
//! canonical schema. Requires `RUST_ROLL_TEST_DATABASE_URL` and hard-fails
//! without it.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{config::Config, router, test_support, AppState};
use serde_json::{json, Value};
use std::{collections::HashSet, sync::Arc};
use tower::ServiceExt;

type Conn = deadpool_postgres::Object;

struct Reader {
    token: String,
    user_id: i32,
}

fn unique_suffix() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos()
}

fn mint_test_token(username: &str, jti: &str) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let key = jsonwebtoken::EncodingKey::from_secret(
        comicpile_roll_service::test_support::TEST_JWT_SECRET.as_bytes(),
    );
    jsonwebtoken::encode(
        &jsonwebtoken::Header::new(jsonwebtoken::Algorithm::HS256),
        &json!({"sub": username, "jti": jti, "type": "access", "exp": now + 3600}),
        &key,
    )
    .unwrap()
}

async fn add_reader(state: &Arc<AppState>, prefix: &str) -> Reader {
    let suffix = unique_suffix();
    let username = format!("{prefix}-{}-{suffix}", std::process::id());
    let conn = state.pool.get().await.unwrap();
    let user_id: i32 = conn
        .query_one(
            "INSERT INTO users (username, created_at) VALUES ($1, NOW()) RETURNING id",
            &[&username],
        )
        .await
        .unwrap()
        .get(0);
    Reader {
        token: mint_test_token(&username, &format!("jti-{prefix}-{suffix}")),
        user_id,
    }
}

async fn setup() -> (Arc<AppState>, Reader, tokio::sync::MutexGuard<'static, ()>) {
    let url = test_support::database_url().await;
    let state = Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => {
                Some(comicpile_roll_service::test_support::TEST_JWT_SECRET.into())
            }
            "RUST_ROLL_POOL_SIZE" => Some("2".into()),
            _ => None,
        })
        .unwrap(),
    ));
    let guard = test_support::reset_for_test(&state).await;
    let reader = add_reader(&state, "showcase-owner").await;
    (state, reader, guard)
}

async fn send(state: &Arc<AppState>, request: Request<Body>) -> (StatusCode, Value) {
    let response = router(state.clone()).oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

fn get(path: &str, token: Option<&str>) -> Request<Body> {
    let builder = Request::builder().method("GET").uri(path);
    match token {
        Some(token) => builder
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .body(Body::empty())
            .unwrap(),
        None => builder.body(Body::empty()).unwrap(),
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

async fn issue(conn: &Conn, thread_id: i32, number: i32, status: &str) -> i32 {
    conn.query_one(
        "INSERT INTO issues (thread_id, issue_number, status, created_at, position) \
         VALUES ($1, $2, $3, NOW(), $4) RETURNING id",
        &[&thread_id, &number.to_string(), &status, &number],
    )
    .await
    .unwrap()
    .get(0)
}

/// Confirmed ComicVine mapping carrying one creator credit and, when given, a
/// stored provider cover.
async fn credit_identity(
    conn: &Conn,
    issue_id: i32,
    external_id: &str,
    creator_id: i64,
    role: &str,
    name: &str,
    cover_url: Option<&str>,
) {
    let mut metadata = json!({
        "creator_credits": [{"id": creator_id, "name": name, "role": role}]
    });
    if let Some(cover_url) = cover_url {
        metadata["image"] = json!({"medium_url": cover_url});
    }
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

/// Seed `count` rated headline issues for one creator, highest rating first.
async fn rated_creator(
    conn: &Conn,
    reader: &Reader,
    creator_id: i64,
    name: &str,
    count: usize,
    top_rating: f64,
) -> Vec<i32> {
    let thread_id = thread(conn, reader.user_id, &format!("Series {creator_id}")).await;
    let mut ids = Vec::new();
    for index in 0..count {
        let issue_id = issue(conn, thread_id, index as i32 + 1, "read").await;
        credit_identity(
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
            reader.user_id,
            thread_id,
            issue_id,
            top_rating - index as f64 * 0.1,
        )
        .await;
        ids.push(issue_id);
    }
    ids
}

#[tokio::test]
async fn showcase_requires_authentication() {
    let (state, _reader, _guard) = setup().await;
    let (status, body) = send(&state, get("/api/v2/creators/showcase", None)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "{body:?}");
}

#[tokio::test]
async fn showcase_is_owner_scoped_and_matches_the_creator_summary() {
    let (state, reader_a, _guard) = setup().await;
    let reader_b = add_reader(&state, "showcase-other").await;
    let conn = state.pool.get().await.unwrap();

    let thread_a = thread(&conn, reader_a.user_id, "Alpha").await;
    for (index, rating) in [5.0, 4.0, 4.5, 3.0, 5.0].into_iter().enumerate() {
        let issue_id = issue(&conn, thread_a, index as i32 + 1, "read").await;
        credit_identity(
            &conn,
            issue_id,
            &format!("cv-a-{index}"),
            100,
            "writer",
            "Writer One",
            Some(&format!("https://cdn.test/a{index}.jpg")),
        )
        .await;
        rate(&conn, reader_a.user_id, thread_a, issue_id, rating).await;
    }
    let thread_b = thread(&conn, reader_b.user_id, "Beta").await;
    for index in 0..5 {
        let issue_id = issue(&conn, thread_b, index + 1, "read").await;
        credit_identity(
            &conn,
            issue_id,
            &format!("cv-b-{index}"),
            200,
            "writer",
            "Writer Two",
            Some(&format!("https://cdn.test/b{index}.jpg")),
        )
        .await;
        rate(&conn, reader_b.user_id, thread_b, issue_id, 5.0).await;
    }

    let (status, body) = send(
        &state,
        get("/api/v2/creators/showcase", Some(&reader_a.token)),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let scenes = body["scenes"].as_array().unwrap();
    assert_eq!(scenes.len(), 1, "{body:?}");
    assert_eq!(scenes[0]["creator_key"], "creator:100");
    assert_eq!(scenes[0]["average_rating"], 4.3);
    assert_eq!(scenes[0]["ratings_count"], 5);
    assert_eq!(scenes[0]["reliable_sample"], true);
    assert!(body["mixed_scene"].is_null(), "all covers consumed");
    let text = body.to_string();
    assert!(
        !text.contains("creator:200"),
        "second reader leaked: {text}"
    );
    assert!(
        !text.contains("https://cdn.test/b"),
        "second reader cover leaked"
    );

    let (status, summaries) = send(
        &state,
        get(
            "/api/v2/creators/summaries?keys=creator:100",
            Some(&reader_a.token),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{summaries:?}");
    assert_eq!(
        summaries["summaries"]["creator:100"]["average_rating"],
        scenes[0]["average_rating"]
    );
    assert_eq!(
        summaries["summaries"]["creator:100"]["ratings_count"],
        scenes[0]["ratings_count"]
    );
    assert_eq!(summaries["coverage"], body["coverage"]);

    let (status, other) = send(
        &state,
        get("/api/v2/creators/showcase", Some(&reader_b.token)),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{other:?}");
    assert_eq!(other["scenes"][0]["creator_key"], "creator:200");
    assert_eq!(other["scenes"][0]["average_rating"], 5.0);
    assert!(!other.to_string().contains("creator:100"));
}

#[tokio::test]
async fn showcase_is_bounded_and_deduplicated() {
    let (state, reader, _guard) = setup().await;
    let conn = state.pool.get().await.unwrap();
    for creator_offset in 0..6 {
        let creator_id = 300 + creator_offset as i64;
        let thread_id = thread(&conn, reader.user_id, &format!("Series {creator_id}")).await;
        for index in 0..8 {
            let issue_id = issue(&conn, thread_id, index + 1, "read").await;
            let cover = match (creator_id, index) {
                (300, 0) | (301, 0) => "https://cdn.test/shared.jpg".to_string(),
                (302, 0) | (302, 1) => "https://cdn.test/dup302.jpg".to_string(),
                _ => format!("https://cdn.test/{creator_id}-{index}.jpg"),
            };
            credit_identity(
                &conn,
                issue_id,
                &format!("cv-{creator_id}-{index}"),
                creator_id,
                "writer",
                &format!("Creator {creator_id}"),
                Some(&cover),
            )
            .await;
            rate(
                &conn,
                reader.user_id,
                thread_id,
                issue_id,
                5.0 - index as f64 * 0.1,
            )
            .await;
        }
    }

    let (status, body) = send(
        &state,
        get("/api/v2/creators/showcase", Some(&reader.token)),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["max_creator_scenes"], 4);
    assert_eq!(body["max_issues_per_scene"], 6);
    let scenes = body["scenes"].as_array().unwrap();
    assert_eq!(scenes.len(), 4, "{body:?}");
    let mut issue_ids = HashSet::new();
    let mut cover_urls = HashSet::new();
    for scene in scenes {
        let issues = scene["issues"].as_array().unwrap();
        assert!(!issues.is_empty());
        assert!(issues.len() <= 6, "scene over bound: {scene:?}");
        for issue in issues {
            assert!(issue_ids.insert(issue["issue_id"].as_i64().unwrap()));
            assert!(cover_urls.insert(issue["cover_url"].as_str().unwrap().to_string()));
        }
    }
    assert_eq!(issue_ids.len(), 24, "four scenes of six distinct issues");
    assert_eq!(cover_urls.len(), 24, "cover URLs deduplicated");
    let mixed = &body["mixed_scene"];
    assert!(!mixed.is_null(), "{body:?}");
    let mixed_issues = mixed["issues"].as_array().unwrap();
    assert!(!mixed_issues.is_empty());
    assert!(mixed_issues.len() <= 6);
    for issue in mixed_issues {
        assert!(issue_ids.insert(issue["issue_id"].as_i64().unwrap()));
        assert!(cover_urls.insert(issue["cover_url"].as_str().unwrap().to_string()));
    }
    assert!(mixed["average_rating"].is_null());
    assert!(mixed["ratings_count"].is_null());
}

#[tokio::test]
async fn showcase_ranks_ties_deterministically_and_excludes_unrated_issues() {
    let (state, reader, _guard) = setup().await;
    let conn = state.pool.get().await.unwrap();
    rated_creator(&conn, &reader, 400, "Zed Writer", 5, 4.0).await;
    let amy_ids = rated_creator(&conn, &reader, 401, "Amy Artist", 5, 4.0).await;
    let thread_id = thread(&conn, reader.user_id, "Zed Extras").await;
    let unrated = issue(&conn, thread_id, 1, "read").await;
    credit_identity(
        &conn,
        unrated,
        "cv-unrated-extra",
        400,
        "writer",
        "Zed Writer",
        Some("https://cdn.test/unrated-extra.jpg"),
    )
    .await;
    let cover_only = issue(&conn, thread_id, 2, "read").await;
    credit_identity(
        &conn,
        cover_only,
        "cv-cover-only",
        400,
        "cover",
        "Zed Writer",
        Some("https://cdn.test/cover-only.jpg"),
    )
    .await;
    rate(&conn, reader.user_id, thread_id, cover_only, 5.0).await;

    let (status, body) = send(
        &state,
        get("/api/v2/creators/showcase", Some(&reader.token)),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let scenes = body["scenes"].as_array().unwrap();
    assert_eq!(scenes.len(), 2, "{body:?}");
    assert_eq!(
        scenes[0]["creator_key"], "creator:401",
        "name breaks the tie"
    );
    assert_eq!(scenes[1]["creator_key"], "creator:400");
    let zed_issues: Vec<i64> = scenes[1]["issues"]
        .as_array()
        .unwrap()
        .iter()
        .map(|issue| issue["issue_id"].as_i64().unwrap())
        .collect();
    assert!(zed_issues.windows(2).all(|pair| pair[0] < pair[1]));
    for excluded in [unrated, cover_only] {
        assert!(
            !zed_issues.contains(&(excluded as i64)),
            "unranked issue shown"
        );
    }
    assert!(scenes[1]["issues"]
        .as_array()
        .unwrap()
        .iter()
        .all(|issue| issue["personal_rating"].as_f64().is_some()));
    let amy_shown: Vec<i64> = scenes[0]["issues"]
        .as_array()
        .unwrap()
        .iter()
        .map(|issue| issue["issue_id"].as_i64().unwrap())
        .collect();
    let mut expected = amy_ids.iter().map(|id| *id as i64).collect::<Vec<_>>();
    expected.sort_unstable();
    assert_eq!(amy_shown, expected);
}

#[tokio::test]
async fn showcase_labels_insufficient_sample_and_keeps_population_averages_under_partial_coverage()
{
    let (state, reader, _guard) = setup().await;
    let conn = state.pool.get().await.unwrap();
    rated_creator(&conn, &reader, 500, "Small Sample", 2, 5.0).await;
    rated_creator(&conn, &reader, 501, "Reliable Sample", 5, 3.0).await;
    rated_creator(&conn, &reader, 502, "Six Rated", 6, 4.0).await;

    // One of the six rated issues for 502 has a creator credit but no cover.
    let mut rows = conn
        .query(
            "SELECT i.id FROM issues i JOIN threads t ON t.id = i.thread_id \
             WHERE t.user_id = $1 AND t.title = 'Series 502' ORDER BY i.id DESC LIMIT 1",
            &[&reader.user_id],
        )
        .await
        .unwrap();
    let no_cover = rows.pop().unwrap().get::<_, i32>(0);
    conn.execute(
        "UPDATE external_identities SET metadata_json = metadata_json::jsonb - 'image' \
         WHERE external_id IN (SELECT e.external_id FROM external_identities e \
             JOIN issue_external_identity_mappings m ON m.external_identity_id = e.id \
             WHERE m.issue_id = $1)",
        &[&no_cover],
    )
    .await
    .unwrap();

    // A rated issue with no creator metadata at all makes coverage partial.
    let bare_thread = thread(&conn, reader.user_id, "Bare").await;
    let bare = issue(&conn, bare_thread, 1, "read").await;
    rate(&conn, reader.user_id, bare_thread, bare, 2.0).await;

    let (status, body) = send(
        &state,
        get("/api/v2/creators/showcase", Some(&reader.token)),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["coverage"]["ratings_complete"], false, "{body:?}");
    assert_eq!(body["minimum_reliable_sample"], 5);
    let scenes = body["scenes"].as_array().unwrap();
    let scene = |key: &str| {
        scenes
            .iter()
            .find(|scene| scene["creator_key"] == key)
            .unwrap_or_else(|| panic!("missing {key}: {body:?}"))
    };
    assert_eq!(scene("creator:502")["reliable_sample"], true);
    assert_eq!(scene("creator:501")["reliable_sample"], true);
    assert_eq!(scene("creator:500")["reliable_sample"], false);
    let six = scene("creator:502");
    assert_eq!(six["issues"].as_array().unwrap().len(), 5);
    assert_eq!(six["ratings_count"], 6, "count is the full population");
    assert_eq!(six["average_rating"], 4.0, "average is the full population");
    let keys: Vec<&str> = scenes
        .iter()
        .map(|scene| scene["creator_key"].as_str().unwrap())
        .collect();
    assert_eq!(keys, vec!["creator:502", "creator:501", "creator:500"]);

    let (status, summaries) = send(
        &state,
        get(
            "/api/v2/creators/summaries?keys=creator:502",
            Some(&reader.token),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{summaries:?}");
    assert_eq!(
        summaries["summaries"]["creator:502"]["average_rating"],
        six["average_rating"]
    );
    assert_eq!(
        summaries["summaries"]["creator:502"]["ratings_count"],
        six["ratings_count"]
    );
}

#[tokio::test]
async fn showcase_all_unrated_library_returns_a_mixed_scene_without_rating_fields() {
    let (state, reader, _guard) = setup().await;
    let conn = state.pool.get().await.unwrap();
    let first = thread(&conn, reader.user_id, "Unrated One").await;
    let second = thread(&conn, reader.user_id, "Unrated Two").await;
    for (index, thread_id) in [first, second, first].into_iter().enumerate() {
        let issue_id = issue(&conn, thread_id, index as i32 + 1, "unread").await;
        credit_identity(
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
        &state,
        get("/api/v2/creators/showcase", Some(&reader.token)),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert!(body["scenes"].as_array().unwrap().is_empty(), "{body:?}");
    let mixed = &body["mixed_scene"];
    assert!(!mixed.is_null(), "{body:?}");
    assert_eq!(mixed["kind"], "mixed_collection");
    assert_eq!(mixed["issues"].as_array().unwrap().len(), 3);
    assert_no_rating_fields(&body);

    let empty = add_reader(&state, "showcase-empty").await;
    let (status, empty_body) =
        send(&state, get("/api/v2/creators/showcase", Some(&empty.token))).await;
    assert_eq!(status, StatusCode::OK, "{empty_body:?}");
    assert!(empty_body["scenes"].as_array().unwrap().is_empty());
    assert!(empty_body["mixed_scene"].is_null());
}

fn assert_no_rating_fields(value: &Value) {
    match value {
        Value::Object(map) => {
            for key in [
                "average_rating",
                "ratings_count",
                "personal_rating",
                "creator_key",
            ] {
                assert!(!map.contains_key(key), "{key} present in {value:?}");
            }
            for nested in map.values() {
                assert_no_rating_fields(nested);
            }
        }
        Value::Array(items) => {
            for item in items {
                assert_no_rating_fields(item);
            }
        }
        _ => {}
    }
}
