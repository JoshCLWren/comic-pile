#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #7497: the Roll offer's `result_view` equals the separate GET routes.
//!
//! The Roll result screen read the offered comic from four routes after each
//! roll. The offer now carries the same data. These tests seed one offered
//! issue with a confirmed ComicVine identity, credits and tags on the issue,
//! its thread and a Reading List, then compare each `result_view` field with
//! the route the screen used before, for the same issue.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{config::Config, router, test_support, AppState};
use serde_json::{json, Value};
use std::sync::Arc;
use tokio_postgres::Client;
use tower::ServiceExt;

struct Reader {
    state: Arc<AppState>,
    token: String,
    csrf: String,
    user_id: i32,
    _guard: tokio::sync::MutexGuard<'static, ()>,
}

impl Reader {
    async fn new(name: &str) -> Self {
        let url = test_support::database_url().await;
        let state = Arc::new(test_support::test_app_state(
            Config::from_lookup(|key| match key {
                "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
                "RUST_ROLL_JWT_SECRET" => Some("synthetic-result-view-secret".into()),
                "RUST_ROLL_POOL_SIZE" => Some("4".into()),
                "RUST_ROLL_POOL_TIMEOUT_MS" => Some("10000".into()),
                "RUST_ROLL_REQUEST_TIMEOUT_MS" => Some("30000".into()),
                _ => None,
            })
            .unwrap(),
        ));
        let guard = test_support::reset_for_test(&state).await;
        let username = format!("{name}-{}", std::process::id());
        let (token, csrf, user_id) = test_support::seeded_user::seed_user(&state, &username).await;
        Self {
            state,
            token,
            csrf,
            user_id,
            _guard: guard,
        }
    }

    async fn send(&self, method: &str, path: &str, body: Option<Value>) -> (StatusCode, Value) {
        let builder = Request::builder()
            .method(method)
            .uri(path)
            .header(header::AUTHORIZATION, format!("Bearer {}", self.token))
            .header("x-csrf-token", &self.csrf)
            .header(header::COOKIE, format!("csrf_token={}", self.csrf));
        let request = match body {
            Some(body) => builder
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(body.to_string()))
                .unwrap(),
            None => builder.body(Body::empty()).unwrap(),
        };
        let response = router(self.state.clone()).oneshot(request).await.unwrap();
        let status = response.status();
        let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    async fn offer(&self, key: &str) -> Value {
        let (status, body) = self
            .send(
                "POST",
                "/api/v2/roll/offer",
                Some(json!({"snoozed_thread_ids": [], "idempotency_key": key})),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "offer: {body}");
        body
    }

    async fn get(&self, path: &str) -> Value {
        let (status, body) = self.send("GET", path, None).await;
        assert_eq!(status, StatusCode::OK, "{path}: {body}");
        body
    }
}

async fn insert_id(
    conn: &Client,
    sql: &str,
    params: &[&(dyn tokio_postgres::types::ToSql + Sync)],
) -> i32 {
    conn.query_one(sql, params).await.unwrap().get(0)
}

/// Seed one active series with one unread issue and return `(thread, issue)`.
async fn series(conn: &Client, user_id: i32, title: &str) -> (i32, i32) {
    let thread_id = insert_id(
        conn,
        "INSERT INTO threads
            (user_id, title, issues_remaining, queue_position,
             total_issues, reading_progress, status, is_blocked)
         VALUES ($1, $2, 1, 1, 1, '0%', 'active', false) RETURNING id",
        &[&user_id, &title],
    )
    .await;
    let issue_id = insert_id(
        conn,
        "INSERT INTO issues (thread_id, position, status, issue_number, created_at)
         VALUES ($1, 1, 'unread', '137', NOW()) RETURNING id",
        &[&thread_id],
    )
    .await;
    conn.execute(
        "UPDATE threads SET next_unread_issue_id = $1 WHERE id = $2",
        &[&issue_id, &thread_id],
    )
    .await
    .unwrap();
    (thread_id, issue_id)
}

async fn confirmed_identity(conn: &Client, issue_id: i32, metadata: Value) {
    let identity_id = insert_id(
        conn,
        "INSERT INTO external_identities
            (provider, entity_type, external_id, metadata_json, created_at, updated_at)
         VALUES ('comicvine', 'issue', '7497137', $1, now(), now()) RETURNING id",
        &[&metadata],
    )
    .await;
    conn.execute(
        "INSERT INTO issue_external_identity_mappings
             (issue_id, external_identity_id, status, confidence, 
              created_at, updated_at)
         VALUES ($1, $2, 'confirmed', 0.9, now(), now())",
        &[&issue_id, &identity_id],
    )
    .await
    .unwrap();
}

async fn tag(conn: &Client, name: &str, owner: Option<i32>, target: (&str, i32)) {
    let scope = if owner.is_some() { "private" } else { "global" };
    let tag_id = insert_id(
        conn,
        "INSERT INTO tags (name, normalized_name, scope, owner_user_id, color, created_at, updated_at)
         VALUES ($1, $2, $3, $4, 'red', now(), now()) RETURNING id",
        &[&name, &name.to_lowercase(), &scope, &owner],
    )
    .await;
    conn.execute(
        "INSERT INTO tag_assignments_arc (tag_id, created_at, issue_id, thread_id, custom_cbl_list_id)
         VALUES ($1, now(),
           CASE WHEN $2 = 'Issue' THEN $3::int4 END,
           CASE WHEN $2 = 'Thread' THEN $3::int4 END,
           CASE WHEN $2 = 'ReadingList' THEN $3::int4 END)",
        &[&tag_id, &target.0, &target.1],
    )
    .await
    .unwrap();
}

fn metadata() -> Value {
    json!({
        "name": "Dark Phoenix Saga, Part 9",
        "cover_date": "1980-09-01",
        "image": {"original_url": "https://comicvine.example/cover/137.jpg"},
        "person_credits": [
            {"id": 1, "name": "Chris Claremont", "role": "writer"},
            {"id": 2, "name": "John Byrne", "role": "penciler, cover"},
            {"id": 3, "name": "Terry Austin", "role": "inker"},
            {"id": 4, "name": "Tom Orzechowski", "role": "letterer"}
        ]
    })
}

/// Expected credits from the ComicVine route: writer and artist roles only.
fn route_credits(intelligence: &Value) -> Value {
    let mut out = Vec::new();
    for creator in intelligence["creators"].as_array().unwrap() {
        for role in creator["roles"].as_array().unwrap() {
            let role = role.as_str().unwrap();
            if ["writer", "artist", "penciler", "penciller"].contains(&role) {
                out.push(json!({"name": creator["name"], "role": role}));
            }
        }
    }
    Value::Array(out)
}

/// Expected tag groups from the effective-tags route.
fn route_tags(effective: &Value) -> Value {
    let (mut characters, mut teams, mut other) = (Vec::new(), Vec::new(), Vec::new());
    for entry in effective["effective_tags"].as_array().unwrap() {
        let name = entry["tag"]["name"].as_str().unwrap();
        let lower = name.to_lowercase();
        if let Some(rest) = lower.strip_prefix("character:") {
            characters.push(name[name.len() - rest.len()..].trim().to_owned());
        } else if let Some(rest) = lower.strip_prefix("team:") {
            teams.push(name[name.len() - rest.len()..].trim().to_owned());
        } else {
            other.push(name.to_owned());
        }
    }
    json!({"characters": characters, "teams": teams, "other": other})
}

#[tokio::test]
async fn result_view_matches_cards_comicvine_and_effective_tag_routes() {
    let reader = Reader::new("result-view").await;
    let conn = reader.state.pool.get().await.unwrap();
    let (thread_id, issue_id) = series(&conn, reader.user_id, "Uncanny X-Men").await;
    confirmed_identity(&conn, issue_id, metadata()).await;
    let list_id = insert_id(
        &conn,
        "INSERT INTO custom_cbl_lists (user_id, name, mode, created_at, updated_at)
         VALUES ($1, 'Phoenix order', 'loose', NOW(), NOW()) RETURNING id",
        &[&reader.user_id],
    )
    .await;
    conn.execute(
        "INSERT INTO custom_cbl_entries (list_id, issue_id, position, gate, skipped, created_at)
         VALUES ($1, $2, 1, 'none', FALSE, NOW())",
        &[&list_id, &issue_id],
    )
    .await
    .unwrap();
    tag(&conn, "character:Jean Grey", None, ("Issue", issue_id)).await;
    tag(&conn, "team:X-Men", None, ("Thread", thread_id)).await;
    tag(
        &conn,
        "Favorite",
        Some(reader.user_id),
        ("ReadingList", list_id),
    )
    .await;
    // Another reader's private tag on the same issue must not show.
    let other_id = insert_id(
        &conn,
        "INSERT INTO users (username, created_at) VALUES ($1, now()) RETURNING id",
        &[&format!("result-view-other-{}", std::process::id())],
    )
    .await;
    tag(
        &conn,
        "character:Hidden",
        Some(other_id),
        ("Issue", issue_id),
    )
    .await;
    drop(conn);

    let offer = reader.offer("result-view-offer-0001").await;
    assert_eq!(offer["issue_id"], json!(issue_id), "offer: {offer}");
    let view = &offer["result_view"];

    let (status, cards) = reader
        .send(
            "POST",
            "/api/v2/issues/cards",
            Some(json!({"issue_ids": [issue_id]})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "cards: {cards}");
    let card = &cards["items"][0];
    let intelligence = reader
        .get(&format!("/api/v2/issues/{issue_id}/comicvine"))
        .await;
    let effective = reader
        .get(&format!("/api/v2/tags/effective/issues/{issue_id}"))
        .await;

    assert_eq!(view["series_title"], card["thread_title"]);
    assert_eq!(view["issue_number"], card["issue_number"]);
    assert_eq!(view["cover_url"], card["cover_image_url"]);
    assert_eq!(view["story_title"], intelligence["name"]);
    assert_eq!(view["cover_date"], intelligence["cover_date"]);
    assert_eq!(view["credits"], route_credits(&intelligence));
    assert_eq!(view["tags"], route_tags(&effective));
    assert_eq!(view["reason"], offer["explanation"]);

    // Pin the seeded values so an empty pair cannot pass as equal.
    assert_eq!(view["series_title"], "Uncanny X-Men");
    assert_eq!(view["issue_number"], "137");
    assert_eq!(view["cover_url"], "https://comicvine.example/cover/137.jpg");
    assert_eq!(view["story_title"], "Dark Phoenix Saga, Part 9");
    assert_eq!(view["cover_date"], "1980-09-01");
    assert_eq!(
        view["credits"],
        json!([
            {"name": "Chris Claremont", "role": "writer"},
            {"name": "John Byrne", "role": "penciler"}
        ])
    );
    assert_eq!(
        view["tags"],
        json!({"characters": ["Jean Grey"], "teams": ["X-Men"], "other": ["Favorite"]})
    );
    assert!(view["reason"].is_null());
    assert!(offer.get("pool_version").is_none());

    // A retry with the same key replays the offer and the same view.
    let replay = reader.offer("result-view-offer-0001").await;
    assert_eq!(replay["result_view"], *view);
}

#[tokio::test]
async fn unmapped_issue_keeps_card_fields_and_empty_metadata() {
    let reader = Reader::new("result-view-bare").await;
    let conn = reader.state.pool.get().await.unwrap();
    let (_, issue_id) = series(&conn, reader.user_id, "Bare run").await;
    drop(conn);

    let offer = reader.offer("result-view-bare-0001").await;
    assert_eq!(offer["issue_id"], json!(issue_id), "offer: {offer}");
    let intelligence = reader
        .get(&format!("/api/v2/issues/{issue_id}/comicvine"))
        .await;
    assert!(intelligence.is_null(), "unmapped issue: {intelligence}");
    assert_eq!(
        offer["result_view"],
        json!({
            "series_title": "Bare run",
            "issue_number": "137",
            "story_title": null,
            "cover_url": null,
            "cover_date": null,
            "credits": [],
            "tags": {"characters": [], "teams": [], "other": []},
            "reason": null
        })
    );
}
