//! Shared helpers for the #7111 catalog-identity adoption regression.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{db, router, test_support, AppState};
use serde_json::{json, Value};
use std::sync::Arc;
use tower::ServiceExt;

pub(super) async fn database() -> (Arc<AppState>, tokio::sync::MutexGuard<'static, ()>) {
    let state = test_support::test_state(2)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let guard = test_support::reset_for_test(&state).await;
    (state, guard)
}

async fn send(state: &Arc<AppState>, request: Request<Body>) -> (StatusCode, Value) {
    let response = router(state.clone()).oneshot(request).await.unwrap();
    let status = response.status();
    let body = to_bytes(response.into_body(), 65536).await.unwrap();
    (status, serde_json::from_slice(&body).unwrap_or(Value::Null))
}

pub(super) async fn register_and_login(state: &Arc<AppState>, username: &str) -> (String, String) {
    let (token, csrf, _id) =
        comicpile_roll_service::test_support::seeded_user::seed_user(state, username).await;
    (token, csrf)
}

pub(super) async fn authed_json(
    state: &Arc<AppState>,
    method: &str,
    uri: &str,
    token: &str,
    csrf: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut builder = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header("x-csrf-token", csrf)
        .header("x-forwarded-for", "198.51.100.201")
        .header(header::COOKIE, format!("csrf_token={csrf}"));
    if body.is_some() {
        builder = builder.header(header::CONTENT_TYPE, "application/json");
    }
    let request = builder
        .body(body.map_or_else(Body::empty, |value| Body::from(value.to_string())))
        .unwrap();
    send(state, request).await
}

pub(super) async fn user_id_for(state: &Arc<AppState>, username: &str) -> i32 {
    let conn = db::checkout(state).await.expect("user lookup connection");
    conn.query_one("SELECT id FROM users WHERE username = $1", &[&username])
        .await
        .expect("registered user row")
        .get(0)
}

pub(super) fn adoption_body(hash: &str, rev: &str, key: &str, exclude: &[i32]) -> Value {
    let overrides: Vec<Value> = exclude
        .iter()
        .map(|position| json!({"cbl_position": position, "decision": "exclude"}))
        .collect();
    json!({
        "entry_decisions": {},
        "series_decisions": [],
        "series_overrides": overrides,
        "content_hash": hash,
        "revision_sha": rev,
        "idempotency_key": key,
    })
}

pub(super) async fn definition_id_for_list(
    conn: &tokio_postgres::Client,
    list_id: i32,
) -> Option<i32> {
    conn.query_opt(
        "SELECT definition_id FROM global_cbl_definition_adoptions WHERE custom_cbl_list_id = $1",
        &[&list_id],
    )
    .await
    .expect("adoption lookup")
    .map(|row| row.get(0))
}

async fn count(
    conn: &tokio_postgres::Client,
    sql: &str,
    params: &[&(dyn tokio_postgres::types::ToSql + Sync)],
) -> i64 {
    conn.query_one(sql, params)
        .await
        .expect("count query")
        .get(0)
}

pub(super) async fn definitions_for_source(conn: &tokio_postgres::Client, source_id: i32) -> i64 {
    count(
        conn,
        "SELECT count(*)::bigint FROM global_cbl_definitions WHERE source_cbl_source_list_id = $1",
        &[&source_id],
    )
    .await
}

pub(super) async fn entries_for_list(conn: &tokio_postgres::Client, list_id: i32) -> i64 {
    count(
        conn,
        "SELECT count(*)::bigint FROM custom_cbl_entries WHERE list_id = $1",
        &[&list_id],
    )
    .await
}

pub(super) async fn entries_for_definition(
    conn: &tokio_postgres::Client,
    definition_id: i32,
) -> i64 {
    count(
        conn,
        "SELECT count(*)::bigint FROM global_cbl_definition_entries WHERE definition_id = $1",
        &[&definition_id],
    )
    .await
}

async fn seed_identity(conn: &tokio_postgres::Client, id: &i32, entity_type: &str, prefix: &str) {
    let external_id = format!("{prefix}-{id}");
    conn.execute(
        "INSERT INTO external_identities \
           (id, provider, entity_type, external_id, metadata_json, created_at, updated_at) \
         VALUES ($1, 'comicvine', $2, $3, '{}'::json, NOW(), NOW()) \
         ON CONFLICT (id) DO NOTHING",
        &[id, &entity_type, &external_id],
    )
    .await
    .expect("seed external identity");
}

/// One catalog entry: `(position, series, number, external issue identity,
/// external series identity)`.
pub(super) type CatalogEntry<'a> = (i32, &'a str, &'a str, Option<i32>, Option<i32>);

/// Seed one active catalog source list.
pub(super) async fn seed_source(
    conn: &tokio_postgres::Client,
    base: i32,
    hash: &str,
    rev: &str,
    path: &str,
    entries: &[CatalogEntry<'_>],
) {
    conn.execute(
        "INSERT INTO cbl_sources (id, repository, revision_sha, synced_at, created_at, updated_at) \
         VALUES ($1, '/mnt/bigdata/CBL-ReadingLists', $2, NOW(), NOW(), NOW())",
        &[&base, &rev],
    )
    .await
    .expect("seed CBL source");
    conn.execute(
        "INSERT INTO cbl_source_lists \
           (id, source_id, source_path, name, declared_issue_count, content_hash, \
            revision_sha, active, created_at, updated_at) \
         VALUES ($1, $1, $2, 'Catalog Test CBL', $3, $4, $5, TRUE, NOW(), NOW())",
        &[&base, &path, &(entries.len() as i32), &hash, &rev],
    )
    .await
    .expect("seed CBL source list");
    for (position, series, number, issue_identity, series_identity) in entries {
        if let Some(identity) = issue_identity {
            seed_identity(conn, identity, "issue", "4000").await;
        }
        if let Some(identity) = series_identity {
            seed_identity(conn, identity, "series", "4050").await;
        }
        conn.execute(
            "INSERT INTO cbl_source_entries \
               (id, list_id, \"position\", series_name, issue_number, volume_year, \
                publication_year, external_series_identity_id, \
                external_issue_identity_id, created_at) \
             VALUES ($1, $2, $3, $4, $5, 2020, 2020, $6, $7, NOW())",
            &[
                &(base + 100 + *position),
                &base,
                position,
                series,
                number,
                series_identity,
                issue_identity,
            ],
        )
        .await
        .expect("seed catalog entry");
    }
}
