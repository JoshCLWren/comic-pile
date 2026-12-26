#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Library search reads the typed ComicVine tables (#7879).
//!
//! Each issue holds one credit-key variant. The facets, cover URL, cover year
//! and volume publisher must equal the answers that the archive JSON gave.
//! An identity with archive JSON alone gives no answer, because this path
//! does not read `metadata_json`. Requires `RUST_ROLL_TEST_DATABASE_URL`.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{config::Config, router, test_support, AppState};
use serde_json::{json, Value};
use std::collections::BTreeSet;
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

async fn confirmed(conn: &Client, issue_id: i32, external_id: &str, entity: &str, meta: Value) {
    let identity_id: i32 = conn
        .query_one(
            "INSERT INTO external_identities (provider, entity_type, external_id, metadata_json, created_at, updated_at)
             VALUES ('comicvine', $1, $2, $3, now(), now()) RETURNING id",
            &[&entity, &external_id, &meta],
        )
        .await
        .unwrap()
        .get(0);
    if issue_id > 0 {
        conn.execute(
            "INSERT INTO issue_external_identity_mappings
                (issue_id, external_identity_id, status, confidence, evidence_json, created_at, updated_at)
             VALUES ($1, $2, 'confirmed', 0.9, '{}'::json, now(), now())",
            &[&issue_id, &identity_id],
        )
        .await
        .unwrap();
    }
}

type Facet = (String, String, String);

fn facets(item: &Value) -> BTreeSet<Facet> {
    item["facets"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| {
            let text = |key: &str| f[key].as_str().unwrap().to_owned();
            (text("kind"), text("value"), text("name"))
        })
        .collect()
}

fn facet(kind: &str, value: &str, name: &str) -> BTreeSet<Facet> {
    BTreeSet::from([(kind.into(), value.into(), name.into())])
}

#[tokio::test]
async fn typed_answers_match_the_json_answers_for_every_credit_key_variant() {
    let (state, token, owner, _guard) = setup_user("typed-7879").await;
    let conn = state.pool.get().await.unwrap();
    let thread_id = thread(&conn, owner, "Parity Series", 1).await;
    confirmed(
        &conn,
        0,
        "7879",
        "series",
        json!({"publisher": {"name": "Parity Pub"}}),
    )
    .await;

    // (credit key, kind, id, name, role) and the facet the JSON path gave.
    let variants = [
        ("character_credits", "character", "101", "Char A", None),
        ("characters", "character", "102", "Char B", None),
        ("team_credits", "team", "201", "Team A", None),
        ("teams", "team", "202", "Team B", None),
        (
            "person_credits",
            "creator",
            "301",
            "Writer A",
            Some("writer, penciler"),
        ),
        (
            "creator_credits",
            "creator",
            "302",
            "Writer B",
            Some("cover"),
        ),
        ("story_arc_credits", "story_arc", "401", "Arc A", None),
        ("story_arcs", "story_arc", "402", "Arc B", None),
    ];
    let mut expected = Vec::new();
    for (n, (key, kind, id, name, role)) in variants.iter().enumerate() {
        let n = n as i32 + 1;
        let issue_id = issue(&conn, thread_id, &n.to_string(), "unread", n).await;
        let mut credit = json!({"id": id, "name": name});
        if let Some(role) = role {
            credit["role"] = json!(role);
        }
        // Odd issues name the volume by `volume.id`, even ones by `volume_id`.
        let volume = if n % 2 == 1 {
            json!({"volume": {"id": "7879"}})
        } else {
            json!({"volume_id": "7879"})
        };
        let mut meta = json!({
            *key: [credit],
            "image": {"original_url": format!("https://cdn.test/{n}.jpg")},
            "cover_date": format!("199{n}-05-01"),
        });
        meta.as_object_mut()
            .unwrap()
            .extend(volume.as_object().unwrap().clone());
        let label = format!("parity-{n}");
        confirmed(
            &conn,
            issue_id,
            &comicvine_fixture_id(&label),
            "issue",
            meta,
        )
        .await;
        expected.push((issue_id, facet(kind, id, name), n));
    }

    // Archive JSON alone: a text id gets no typed row, so it gives nothing.
    let archive = issue(&conn, thread_id, "9", "unread", 9).await;
    let archive_meta = json!({
        "characters": [{"id": "109", "name": "Archive Hero"}],
        "image": {"original_url": "https://cdn.test/archive.jpg"},
        "cover_date": "1999-01-01",
        "volume_id": "7879",
    });
    confirmed(&conn, archive, "archive-7879", "issue", archive_meta).await;

    let (status, body) = get(&state, &token, "/api/v2/library/issueMatches?limit=50").await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let items = body["items"].as_array().unwrap();
    assert_eq!(items.len(), 9, "{body:?}");
    let item = |id: i32| {
        items
            .iter()
            .find(|i| i["issue_id"].as_i64() == Some(id as i64))
            .unwrap()
    };
    for (issue_id, want, n) in &expected {
        let hit = item(*issue_id);
        assert_eq!(&facets(hit), want, "issue {n}");
        assert_eq!(
            hit["image_url"],
            format!("https://cdn.test/{n}.jpg"),
            "issue {n}"
        );
        assert_eq!(
            hit["cover_year"].as_i64(),
            Some(1990 + *n as i64),
            "issue {n}"
        );
        assert_eq!(hit["publisher"], "Parity Pub", "issue {n}");
    }
    let hit = item(archive);
    assert!(facets(hit).is_empty(), "{hit:?}");
    assert!(hit["image_url"].is_null(), "{hit:?}");
    assert!(hit["cover_year"].is_null(), "{hit:?}");
    assert!(hit["publisher"].is_null(), "{hit:?}");

    // Comma-joined roles count the creator once, as the JSON path did.
    let (status, body) = get(&state, &token, "/api/v2/library/facets?limit=50").await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let creators = body["groups"]
        .as_array()
        .unwrap()
        .iter()
        .find(|g| g["kind"] == "creator")
        .unwrap()["values"]
        .as_array()
        .unwrap()
        .clone();
    let writer = creators.iter().find(|c| c["value"] == "301").unwrap();
    assert_eq!(writer["count"], 1, "{creators:?}");
    assert_eq!(creators.len(), 2, "{creators:?}");

    // A facet filter finds the issue through the typed credit rows.
    let (status, body) = get(&state, &token, "/api/v2/library/issueMatches?creator=301").await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let ids: Vec<i64> = body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["issue_id"].as_i64().unwrap())
        .collect();
    assert_eq!(ids, vec![expected[4].0 as i64]);
}
