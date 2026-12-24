#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Parity regressions for the reader-first creator reads (#7579). The scoped
//! summaries path reads the reader's own confirmed identities and their typed
//! ComicVine credits; the full-library path runs the same typed query without
//! the reader-first candidate scope. These tests seed every supported
//! credit-key shape, string ids and comma-joined roles for two readers, check
//! that the scoped path and the full-library path agree, and assert the counts
//! the retired JSON parser produced, so the JSON version stays the oracle.
//! Requires `RUST_ROLL_TEST_DATABASE_URL` and hard-fails without it.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{config::Config, router, test_support, AppState};
use serde_json::{json, Value};
use std::sync::Arc;
use tower::ServiceExt;

fn unique_suffix() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos()
}

#[path = "creators_v2_http/support.rs"]
mod support;

use support::{register_extra_user, setup_user};

type Conn = deadpool_postgres::Object;

async fn send(state: &Arc<AppState>, path: &str, token: &str, csrf: &str) -> (StatusCode, Value) {
    let request = Request::builder()
        .method("GET")
        .uri(path)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header("x-csrf-token", csrf)
        .header(header::COOKIE, format!("csrf_token={csrf}"))
        .body(Body::empty())
        .unwrap();
    let response = router(state.clone()).oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 256 * 1024).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

async fn thread(conn: &Conn, user_id: i32, title: &str) -> i32 {
    conn.query_one(
        "INSERT INTO threads (title, issues_remaining, queue_position, status, user_id, \
         manual_creator_credits) VALUES ($1, 0, 1, 'active', $2, '[]'::jsonb) RETURNING id",
        &[&title, &user_id],
    )
    .await
    .unwrap()
    .get(0)
}

async fn issue(conn: &Conn, thread_id: i32, number: &str, position: i32) -> i32 {
    conn.query_one(
        "INSERT INTO issues (thread_id, issue_number, status, created_at, position) \
         VALUES ($1, $2, 'read', NOW(), $3) RETURNING id",
        &[&thread_id, &number, &position],
    )
    .await
    .unwrap()
    .get(0)
}

/// A numeric ComicVine id unique to one reader and slot. The typed
/// ComicVine tables are filled from it by the normalize trigger (#7577), so
/// this parity test reads the same rows production reads (#7579).
fn comicvine_id(user_id: i32, slot: i32) -> String {
    (7_000_000_000_i64 + i64::from(user_id) * 100 + i64::from(slot)).to_string()
}

/// Maps `issue_id` to a new ComicVine identity whose `metadata_json` is
/// `metadata` exactly, so each credit-key shape can be seeded as stored.
async fn identity(conn: &Conn, issue_id: i32, external_id: &str, metadata: Value, status: &str) {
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
         created_at, updated_at, evidence_json) VALUES ($1, $2, $3, NOW(), NOW(), '{}'::json)",
        &[&issue_id, &identity, &status],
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

fn credit(id: Value, name: &str, role: &str) -> Value {
    json!({"id": id, "name": name, "role": role})
}

/// Reader library with one issue per credit-key shape:
/// - `canonical`: `creator_credits` with an integer id (creator 300).
/// - `person`: top-level `person_credits` with a string id and the
///   comma-joined role `writer, penciller` (creator 301).
/// - `raw`: empty `creator_credits` and `raw_provider_payload.person_credits`
///   with a `Cover Artist` role (creator 302), read but unrated.
/// - `invalid`: a credit with no id, so the issue has no creator metadata.
/// - `candidate`: a valid credit on a candidate (not confirmed) mapping.
/// - `bare`: read and unrated with no identity at all.
/// - `raw_only`: a second thread whose only credit is in the raw payload
///   (creator 303), so the scoped read must find that thread.
async fn seed_reader(conn: &Conn, user_id: i32, tag: &str) {
    let main = thread(conn, user_id, &format!("Shapes {tag}")).await;
    let canonical = issue(conn, main, "1", 1).await;
    identity(
        conn,
        canonical,
        &comicvine_id(user_id, 1),
        json!({"creator_credits": [credit(json!(300), "Integer Id", "writer")]}),
        "confirmed",
    )
    .await;
    rate(conn, user_id, main, canonical, 4.0).await;

    let person = issue(conn, main, "2", 2).await;
    identity(
        conn,
        person,
        &comicvine_id(user_id, 2),
        json!({"person_credits": [credit(json!("301"), "String Id", "writer, penciller")]}),
        "confirmed",
    )
    .await;
    rate(conn, user_id, main, person, 3.0).await;

    let raw = issue(conn, main, "3", 3).await;
    identity(
        conn,
        raw,
        &comicvine_id(user_id, 3),
        json!({
            "creator_credits": [],
            "raw_provider_payload": {
                "person_credits": [credit(json!(302), "Raw Payload", "Cover Artist")]
            }
        }),
        "confirmed",
    )
    .await;

    let invalid = issue(conn, main, "4", 4).await;
    identity(
        conn,
        invalid,
        &comicvine_id(user_id, 4),
        json!({"creator_credits": [{"name": "No Id", "role": "writer"}]}),
        "confirmed",
    )
    .await;
    rate(conn, user_id, main, invalid, 2.0).await;

    let candidate = issue(conn, main, "5", 5).await;
    identity(
        conn,
        candidate,
        &comicvine_id(user_id, 5),
        json!({"creator_credits": [credit(json!(300), "Integer Id", "writer")]}),
        "candidate",
    )
    .await;
    rate(conn, user_id, main, candidate, 5.0).await;

    issue(conn, main, "6", 6).await;

    let second = thread(conn, user_id, &format!("Raw only {tag}")).await;
    let raw_only = issue(conn, second, "1", 1).await;
    identity(
        conn,
        raw_only,
        &comicvine_id(user_id, 7),
        json!({"raw_provider_payload": {"person_credits": [credit(json!(303), "Raw Only", "writer")]}}),
        "confirmed",
    )
    .await;
    rate(conn, user_id, second, raw_only, 4.5).await;
}

/// A ComicVine person credit with no role stays one typed row with a NULL
/// role after `comicvine_normalize`. Analytics keeps that credit: it counts
/// as creator metadata and the creator still summarizes, with no roles.
/// Decoding the grouped roles must not panic on the missing role.
#[tokio::test]
async fn reader_first_roleless_person_credit_is_kept_for_analytics() {
    let (state, token, csrf, user_id, _guard) = setup_user("crv2-7579-roleless").await;
    let conn = state.pool.get().await.unwrap();
    let main = thread(&conn, user_id, "Roleless").await;
    let roleless = issue(&conn, main, "1", 1).await;
    identity(
        &conn,
        roleless,
        &comicvine_id(user_id, 11),
        json!({"creator_credits": [{"id": 304, "name": "No Role"}]}),
        "confirmed",
    )
    .await;

    let (status, list) = send(&state, "/api/v2/creators", &token, &csrf).await;
    assert_eq!(status, StatusCode::OK, "{list:?}");
    let coverage = &list["coverage"];
    assert_eq!(coverage["read_unrated_issues_total"], 1, "{coverage:?}");
    assert_eq!(
        coverage["read_unrated_issues_with_creator_metadata"], 1,
        "{coverage:?}"
    );
    // No headline role, so the creator is not listed, but the summary keeps
    // the unrated issue attribution.
    assert_eq!(list["total"], 0, "{list:?}");

    let (status, summaries) = send(
        &state,
        "/api/v2/creators/summaries?keys=creator:304",
        &token,
        &csrf,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{summaries:?}");
    let summary = &summaries["summaries"]["creator:304"];
    assert_eq!(summary["normalized_roles"], json!([]), "{summaries:?}");
    assert_eq!(summary["read_unrated_count"], 1, "{summaries:?}");
    assert_eq!(summary["ratings_count"], 0, "{summaries:?}");
}

/// A second reader whose identities credit the same creators on many more
/// issues. Its rows must not change the first reader's counts.
async fn seed_other_reader(conn: &Conn, user_id: i32) {
    let other = thread(conn, user_id, "Other reader").await;
    for n in 1..=5 {
        let id = issue(conn, other, &n.to_string(), n).await;
        identity(
            conn,
            id,
            &comicvine_id(user_id, n),
            json!({"creator_credits": [
                credit(json!(300), "Integer Id", "writer"),
                credit(json!(303), "Raw Only", "inker")
            ]}),
            "confirmed",
        )
        .await;
        rate(conn, user_id, other, id, 1.0).await;
    }
}

const KEYS: &str = "creator:300,creator:301,creator:302,creator:303";

#[tokio::test]
async fn reader_first_coverage_matches_full_library_for_every_credit_shape() {
    let (state, token, csrf, user_id, _guard) = setup_user("crv2-7579-shapes").await;
    let (_token_b, _csrf_b, user_b) = register_extra_user(&state, "crv2-7579-other").await;
    let conn = state.pool.get().await.unwrap();
    seed_reader(&conn, user_id, "a").await;
    seed_other_reader(&conn, user_b).await;

    let (status, list) = send(&state, "/api/v2/creators", &token, &csrf).await;
    assert_eq!(status, StatusCode::OK, "{list:?}");
    let (status, summaries) = send(
        &state,
        &format!("/api/v2/creators/summaries?keys={KEYS}"),
        &token,
        &csrf,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{summaries:?}");

    // Scoped (reader-first typed SQL) and full-library (unscoped typed SQL)
    // coverage agree, and the explicit counts below are the retired JSON
    // parser's expected output, which keeps it the parity oracle.
    assert_eq!(summaries["coverage"], list["coverage"]);
    let coverage = &list["coverage"];
    // Rated: canonical, person, invalid, candidate, raw_only. Only the three
    // confirmed mappings with a valid credit count as creator metadata.
    assert_eq!(coverage["rated_issues_total"], 5, "{coverage:?}");
    assert_eq!(
        coverage["rated_issues_with_creator_metadata"], 3,
        "{coverage:?}"
    );
    // Read and unrated: raw and bare. Only raw has creator metadata.
    assert_eq!(coverage["read_unrated_issues_total"], 2, "{coverage:?}");
    assert_eq!(
        coverage["read_unrated_issues_with_creator_metadata"], 1,
        "{coverage:?}"
    );

    // Every rated credit shape yields its creator on both paths. Creator 302
    // is only on a read, unrated issue, so it shows in coverage above
    // (`read_unrated_issues_with_creator_metadata`) and in no listing.
    let listed: Vec<&str> = list["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["canonical_creator_key"].as_str().unwrap())
        .collect();
    for key in ["creator:300", "creator:301", "creator:303"] {
        assert!(listed.contains(&key), "{key} missing from list: {listed:?}");
        assert!(
            summaries["summaries"].get(key).is_some(),
            "{key} missing from summaries: {summaries:?}"
        );
    }
    // The raw-only thread is found by the scoped candidate search.
    assert_eq!(summaries["summaries"]["creator:303"]["ratings_count"], 1);
    assert_eq!(summaries["summaries"]["creator:303"]["average_rating"], 4.5);
    // The other reader's five ratings of creator 300 stay out.
    assert_eq!(summaries["summaries"]["creator:300"]["ratings_count"], 1);
    assert_eq!(summaries["summaries"]["creator:300"]["average_rating"], 4.0);
}

#[tokio::test]
async fn reader_first_coverage_is_unchanged_by_another_readers_identities() {
    let (state, token, csrf, user_id, _guard) = setup_user("crv2-7579-iso").await;
    let (_token_b, _csrf_b, user_b) = register_extra_user(&state, "crv2-7579-iso-b").await;
    let conn = state.pool.get().await.unwrap();
    seed_reader(&conn, user_id, "iso").await;

    let path = format!("/api/v2/creators/summaries?keys={KEYS}");
    let (status, before) = send(&state, &path, &token, &csrf).await;
    assert_eq!(status, StatusCode::OK, "{before:?}");

    seed_other_reader(&conn, user_b).await;
    let (status, after) = send(&state, &path, &token, &csrf).await;
    assert_eq!(status, StatusCode::OK, "{after:?}");
    assert_eq!(before["coverage"], after["coverage"]);
    assert_eq!(before["summaries"], after["summaries"]);
}
