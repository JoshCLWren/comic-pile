#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #6288: global CBL definition discovery and trusted authored edits.
//!
//! DB-backed HTTP tests over the canonical migration schema: two synthetic
//! readers discover the same source-backed and custom definitions, adoption
//! state is per-reader, unauthorized edits fail 403, stale revisions fail
//! 409, and a successful authority edit propagates authored fields into
//! every participation while preserving personal skipped/overlap state.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{config::Config, router, test_support, AppState};
use serde_json::{json, Value};
use std::sync::{
    atomic::{AtomicU16, Ordering},
    Arc,
};
use tower::ServiceExt;

static NEXT_IP: AtomicU16 = AtomicU16::new(600);

const PASSWORD: &str = "correct-horse-battery";
const SOURCE_DEF: i32 = 9401;
const CUSTOM_DEF: i32 = 9402;

struct Reader {
    id: i32,
    token: String,
    csrf: String,
}

async fn setup() -> (Arc<AppState>, tokio::sync::MutexGuard<'static, ()>) {
    let url = test_support::database_url().await;
    let state = Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some(test_support::TEST_JWT_SECRET.into()),
            "RUST_ROLL_POOL_SIZE" => Some("4".into()),
            _ => None,
        })
        .unwrap(),
    ));
    let guard = test_support::reset_for_test(&state).await;
    (state, guard)
}

async fn send(state: &Arc<AppState>, request: Request<Body>) -> (StatusCode, Value, Vec<String>) {
    let response = router(state.clone()).oneshot(request).await.unwrap();
    let status = response.status();
    let cookies = response
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok().map(str::to_owned))
        .collect();
    let bytes = to_bytes(response.into_body(), 1 << 20).await.unwrap();
    let body = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, body, cookies)
}

async fn register(state: &Arc<AppState>, label: &str) -> Reader {
    let suffix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let username = format!("{label}-{suffix}");
    let ip = NEXT_IP.fetch_add(1, Ordering::Relaxed);
    let (status, body, cookies) = send(
        state,
        Request::builder()
            .method("POST")
            .uri("/api/v2/auth/register")
            .header(header::CONTENT_TYPE, "application/json")
            .header("x-forwarded-for", format!("198.51.101.{ip}"))
            .body(Body::from(
                json!({
                    "username": username,
                    "email": format!("{username}@example.com"),
                    "password": PASSWORD,
                })
                .to_string(),
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let csrf = cookies
        .iter()
        .find_map(|cookie| {
            cookie
                .strip_prefix("csrf_token=")
                .map(|rest| rest.split(';').next().unwrap().to_owned())
        })
        .expect("csrf cookie");
    let conn = state.pool.get().await.unwrap();
    let id: i32 = conn
        .query_one("SELECT id FROM users WHERE username = $1", &[&username])
        .await
        .unwrap()
        .get(0);
    Reader {
        id,
        token: body["access_token"].as_str().unwrap().to_owned(),
        csrf,
    }
}

async fn authed(
    state: &Arc<AppState>,
    method: &str,
    uri: &str,
    reader: &Reader,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut builder = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::AUTHORIZATION, format!("Bearer {}", reader.token))
        .header("x-csrf-token", &reader.csrf)
        .header(header::COOKIE, format!("csrf_token={}", reader.csrf));
    if body.is_some() {
        builder = builder.header(header::CONTENT_TYPE, "application/json");
    }
    let (status, value, _) = send(
        state,
        builder
            .body(body.map_or_else(Body::empty, |value| Body::from(value.to_string())))
            .unwrap(),
    )
    .await;
    (status, value)
}

/// Seed the shared world: authority A, readers B and C, one source-backed
/// and one custom shared definition, canonical identities, and the
/// authority's own seeded participations (as the #6287 backfill left them).
async fn seed_world(state: &Arc<AppState>, a: i32, b: i32, c: i32) {
    let conn = state.pool.get().await.unwrap();
    conn.batch_execute(&format!(
        r#"
        INSERT INTO threads (id, user_id, title, format, issues_remaining, queue_position, status, last_rating, created_at, total_issues)
        VALUES
          (6101, {a}, 'Shared Series (authority)', 'Comic', 3, 11, 'active', NULL, NOW(), 3),
          (6102, {b}, 'Shared Series (reader b)', 'Comic', 2, 22, 'active', 4.5, NOW(), 3),
          (6103, {c}, 'Shared Series (reader c)', 'Comic', 3, 33, 'active', NULL, NOW(), 3);
        INSERT INTO issues (id, thread_id, issue_number, position, status, read_at, created_at)
        VALUES
          (7101, 6101, '1', 1, 'unread', NULL, NOW()),
          (7102, 6101, '2', 2, 'unread', NULL, NOW()),
          (7103, 6101, '3', 3, 'unread', NULL, NOW()),
          (7201, 6102, '1', 1, 'read', NOW(), NOW()),
          (7202, 6102, '2', 2, 'unread', NULL, NOW()),
          (7203, 6102, '3', 3, 'unread', NULL, NOW()),
          (7301, 6103, '1', 1, 'unread', NULL, NOW()),
          (7302, 6103, '2', 2, 'unread', NULL, NOW()),
          (7303, 6103, '3', 3, 'unread', NULL, NOW());
        INSERT INTO external_identities (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
        VALUES
          (8100, 'comicvine', 'series', 'cv-series-800', '{{}}'::json, NOW(), NOW()),
          (8109, 'comicvine', 'series', 'cv-series-809', '{{}}'::json, NOW(), NOW()),
          (8101, 'comicvine', 'issue', 'cv-800-1', '{{}}'::json, NOW(), NOW()),
          (8102, 'comicvine', 'issue', 'cv-800-2', '{{}}'::json, NOW(), NOW()),
          (8103, 'comicvine', 'issue', 'cv-800-3', '{{}}'::json, NOW(), NOW());
        INSERT INTO issue_external_identity_mappings
          (id, issue_id, external_identity_id, status, evidence_source, confidence, created_at, updated_at, evidence_json)
        VALUES
          (8501, 7101, 8101, 'confirmed', 'seed', 1.0, NOW(), NOW(), '{{}}'::json),
          (8502, 7102, 8102, 'confirmed', 'seed', 1.0, NOW(), NOW(), '{{}}'::json),
          (8503, 7103, 8103, 'confirmed', 'seed', 1.0, NOW(), NOW(), '{{}}'::json),
          (8504, 7201, 8101, 'confirmed', 'seed', 1.0, NOW(), NOW(), '{{}}'::json),
          (8505, 7202, 8102, 'confirmed', 'seed', 1.0, NOW(), NOW(), '{{}}'::json),
          (8506, 7203, 8103, 'confirmed', 'seed', 1.0, NOW(), NOW(), '{{}}'::json),
          (8507, 7301, 8101, 'confirmed', 'seed', 1.0, NOW(), NOW(), '{{}}'::json);
        INSERT INTO cbl_sources (id, repository, revision_sha, synced_at, created_at, updated_at)
        VALUES (9101, 'JoshCLWren/CBL-ReadingLists', 'rev-global', NOW(), NOW(), NOW());
        INSERT INTO cbl_source_lists
          (id, source_id, source_path, name, declared_issue_count, content_hash, revision_sha, active, created_at, updated_at)
        VALUES (9201, 9101, 'Marvel/Shared Event.cbl', 'Shared Source Event', 3, 'hash-global', 'rev-global', TRUE, NOW(), NOW());
        INSERT INTO cbl_source_entries
          (id, list_id, "position", series_name, issue_number, volume_year, publication_year,
           external_issue_identity_id, external_series_identity_id, created_at)
        VALUES
          (9301, 9201, 0, 'Shared Series', '1', 2020, 2020, 8101, 8100, NOW()),
          (9302, 9201, 1, 'Shared Series', '2', 2020, 2020, 8102, 8100, NOW()),
          (9303, 9201, 2, 'Shared Series', '3', 2020, 2020, 8103, 8100, NOW());
        INSERT INTO custom_cbl_lists (id, user_id, name, description, mode, created_at, updated_at)
        VALUES
          (9501, {a}, 'Shared Source Event', 'source backed', 'loose', NOW(), NOW()),
          (9502, {a}, 'Custom Shared Path', 'custom', 'strict', NOW(), NOW());
        INSERT INTO custom_cbl_entries
          (id, list_id, issue_id, "position", created_at, is_checkpoint, checkpoint_target_issue_ids, gate, skipped)
        VALUES
          (9551, 9501, 7101, 0, NOW(), false, '[]'::json, 'none', false),
          (9552, 9501, 7102, 1, NOW(), true, '[7101]'::json, 'after_previous', true),
          (9553, 9501, 7103, 2, NOW(), false, '[]'::json, 'none', false),
          (9571, 9502, 7101, 0, NOW(), false, '[]'::json, 'none', false),
          (9572, 9502, 7102, 1, NOW(), false, '[]'::json, 'hold', false);
        INSERT INTO custom_cbl_overlap_decisions
          (id, user_id, list_id, continuing_external_identity_id, waiting_external_identity_id, created_at, updated_at)
        VALUES (9751, {a}, 9501, 8100, 8109, NOW(), NOW());
        INSERT INTO global_cbl_definitions
          (id, definition_key, name, description, mode, authority_user_id, authority_custom_cbl_list_id,
           source_cbl_source_list_id, source_revision_sha, source_content_hash, created_at, updated_at)
        VALUES
          ({SOURCE_DEF}, 'source_list:9201:deadbeef', 'Shared Source Event', 'source backed', 'loose',
           {a}, 9501, 9201, 'rev-global', 'hash-global', NOW(), '2026-01-01 10:00:00+00'),
          ({CUSTOM_DEF}, 'authored:synthetic-custom', 'Custom Shared Path', 'custom', 'strict',
           {a}, 9502, NULL, NULL, NULL, NOW(), '2026-01-01 11:00:00+00');
        INSERT INTO global_cbl_definition_entries
          (id, definition_id, "position", issue_id, external_issue_identity_id, is_checkpoint, checkpoint_target_issue_ids, gate, created_at)
        VALUES
          (9511, {SOURCE_DEF}, 0, 7101, 8101, false, '[]'::json, 'none', NOW()),
          (9512, {SOURCE_DEF}, 1, 7102, 8102, true, '[7101]'::json, 'after_previous', NOW()),
          (9513, {SOURCE_DEF}, 2, 7103, 8103, false, '[]'::json, 'none', NOW()),
          (9514, {CUSTOM_DEF}, 0, 7101, 8101, false, '[]'::json, 'none', NOW()),
          (9515, {CUSTOM_DEF}, 1, 7102, NULL, false, '[]'::json, 'hold', NOW());
        INSERT INTO global_cbl_definition_source_links
          (id, definition_id, cbl_source_list_id, source_revision_sha, source_content_hash, created_at)
        VALUES (9601, {SOURCE_DEF}, 9201, 'rev-global', 'hash-global', NOW());
        INSERT INTO global_cbl_definition_adoptions (id, definition_id, user_id, custom_cbl_list_id, adopted_at)
        VALUES
          (9651, {SOURCE_DEF}, {a}, 9501, NOW()),
          (9652, {CUSTOM_DEF}, {a}, 9502, NOW());
        INSERT INTO global_cbl_definition_unresolved_references
          (id, definition_id, custom_cbl_list_id, "position", external_series_identity_id,
           series_name, issue_number, volume_year, publication_year, evidence_json, created_at)
        VALUES (9701, {SOURCE_DEF}, 9501, 3, 8100, 'Shared Series', '4', 2020, 2020,
                '{{"source":"cbl_source_entry","reason":"missing_external_issue_identity"}}'::jsonb, NOW());
        "#
    ))
    .await
    .unwrap();
}

fn entry_issue_ids(list: &Value) -> Vec<i64> {
    list["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["issue_id"].as_i64().unwrap())
        .collect()
}

#[tokio::test]
async fn discovery_lists_and_reads_definitions_with_revision_and_adoption_state() {
    let (state, _guard) = setup().await;
    let authority = register(&state, "global-authority").await;
    let reader_b = register(&state, "global-reader-b").await;
    let _reader_c = register(&state, "global-reader-c").await;
    seed_world(&state, authority.id, reader_b.id, _reader_c.id).await;

    // Unauthenticated discovery is rejected.
    let (status, _) = send(
        &state,
        Request::builder()
            .method("GET")
            .uri("/api/v2/globalCblDefinitions")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // Bounded paging over both definitions advances with an opaque token.
    let (status, first) = authed(
        &state,
        "GET",
        "/api/v2/globalCblDefinitions?page_size=1",
        &reader_b,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{first}");
    assert_eq!(first["definitions"].as_array().unwrap().len(), 1);
    let token = first["next_page_token"].as_str().unwrap().to_owned();
    let (status, second) = authed(
        &state,
        "GET",
        &format!("/api/v2/globalCblDefinitions?page_size=1&page_token={token}"),
        &reader_b,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{second}");
    assert_eq!(second["definitions"].as_array().unwrap().len(), 1);
    assert_ne!(
        first["definitions"][0]["id"], second["definitions"][0]["id"],
        "continuation must advance the page"
    );

    // Detail carries authored order, revision state, shared unresolved
    // evidence, and the authored/personal field classification.
    let (status, detail) = authed(
        &state,
        "GET",
        &format!("/api/v2/globalCblDefinitions/{SOURCE_DEF}"),
        &reader_b,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{detail}");
    assert_eq!(detail["name"], "Shared Source Event");
    assert_eq!(detail["mode"], "loose");
    assert_eq!(detail["source_cbl_source_list_id"], 9201);
    assert_eq!(detail["source_revision_sha"], "rev-global");
    assert_eq!(detail["is_authority"], false);
    assert_eq!(detail["my_adoption_id"], Value::Null);
    assert!(
        !detail["revision"].as_str().unwrap().is_empty(),
        "revision state must be inspectable: {detail}"
    );
    let entries = detail["entries"].as_array().unwrap();
    assert_eq!(entries.len(), 3);
    assert_eq!(entries[0]["position"], 0);
    assert_eq!(entries[0]["external_issue_identity_id"], 8101);
    assert_eq!(entries[1]["is_checkpoint"], true);
    assert_eq!(entries[1]["checkpoint_target_issue_ids"], json!([7101]));
    assert_eq!(entries[1]["gate"], "after_previous");
    assert_eq!(detail["unresolved_references"].as_array().unwrap().len(), 1);
    assert_eq!(detail["unresolved_references"][0]["issue_number"], "4");
    assert_eq!(
        detail["my_unresolved_references"].as_array().unwrap().len(),
        0
    );
    assert!(detail["authored_fields"]
        .as_array()
        .unwrap()
        .iter()
        .any(|field| field == "mode"));
    assert!(detail["personal_fields"]
        .as_array()
        .unwrap()
        .iter()
        .any(|field| field == "entries.skipped"));

    // The authority sees itself flagged; a missing definition is a 404.
    let (status, authority_detail) = authed(
        &state,
        "GET",
        &format!("/api/v2/globalCblDefinitions/{SOURCE_DEF}"),
        &authority,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{authority_detail}");
    assert_eq!(authority_detail["is_authority"], true);
    assert!(authority_detail["my_adoption_id"].as_i64().is_some());
    let (status, _) = authed(
        &state,
        "GET",
        "/api/v2/globalCblDefinitions/999999",
        &reader_b,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn unauthorized_and_stale_edits_fail_without_mutating_the_definition() {
    let (state, _guard) = setup().await;
    let authority = register(&state, "global-editor").await;
    let reader_b = register(&state, "global-outsider").await;
    let reader_c = register(&state, "global-bystander").await;
    seed_world(&state, authority.id, reader_b.id, reader_c.id).await;

    let (status, detail) = authed(
        &state,
        "GET",
        &format!("/api/v2/globalCblDefinitions/{SOURCE_DEF}"),
        &authority,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{detail}");
    let revision = detail["revision"].as_str().unwrap().to_owned();

    // A non-authority edit is forbidden, even with a current revision.
    let (status, body) = authed(
        &state,
        "PATCH",
        &format!("/api/v2/globalCblDefinitions/{SOURCE_DEF}"),
        &reader_b,
        Some(json!({ "expected_revision": revision, "name": "Hijacked" })),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");

    // A stale revision from the authority conflicts and changes nothing.
    let (status, body) = authed(
        &state,
        "PATCH",
        &format!("/api/v2/globalCblDefinitions/{SOURCE_DEF}"),
        &authority,
        Some(json!({ "expected_revision": "stale-revision-value", "name": "Hijacked" })),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert!(
        body.to_string()
            .contains("global_cbl_definition_revision_conflict"),
        "conflict must name the fencing code: {body}"
    );

    // Invalid authored entries are rejected against the current revision.
    let (status, body) = authed(
        &state,
        "PATCH",
        &format!("/api/v2/globalCblDefinitions/{SOURCE_DEF}"),
        &authority,
        Some(json!({
            "expected_revision": revision,
            "entries": [{ "external_issue_identity_id": 8102, "gate": "bogus" }]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");

    // None of the failed edits mutated the definition.
    let (status, after) = authed(
        &state,
        "GET",
        &format!("/api/v2/globalCblDefinitions/{SOURCE_DEF}"),
        &authority,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{after}");
    assert_eq!(after["name"], "Shared Source Event");
    assert_eq!(after["revision"].as_str().unwrap(), revision);
}

#[tokio::test]
async fn successful_edit_propagates_authored_fields_and_preserves_personal_state() {
    let (state, _guard) = setup().await;
    let authority = register(&state, "global-prop-authority").await;
    let reader_b = register(&state, "global-prop-reader").await;
    let reader_c = register(&state, "global-prop-other").await;
    seed_world(&state, authority.id, reader_b.id, reader_c.id).await;

    // Reader B adopts, then records personal state on their participation.
    let (status, adopted) = authed(
        &state,
        "POST",
        &format!("/api/v2/globalCblDefinitions/{SOURCE_DEF}/adoptions"),
        &reader_b,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{adopted}");
    let b_list_id = adopted["custom_cbl_list_id"].as_i64().unwrap();
    let conn = state.pool.get().await.unwrap();
    conn.execute(
        "UPDATE custom_cbl_entries SET skipped = true WHERE list_id = $1 AND issue_id = 7202",
        &[&b_list_id],
    )
    .await
    .unwrap();
    conn.execute(
        "INSERT INTO custom_cbl_overlap_decisions \
           (user_id, list_id, continuing_external_identity_id, waiting_external_identity_id, created_at, updated_at) \
         VALUES ($1, $2, 8100, 8109, NOW(), NOW())",
        &[&reader_b.id, &b_list_id],
    )
    .await
    .unwrap();

    let (status, detail) = authed(
        &state,
        "GET",
        &format!("/api/v2/globalCblDefinitions/{SOURCE_DEF}"),
        &authority,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{detail}");
    let old_revision = detail["revision"].as_str().unwrap().to_owned();

    // Trusted edit: rename and reorder (loose mode, no order gates, so the
    // new sequence stays cycle-safe against each reader's series order).
    let (status, edited) = authed(
        &state,
        "PATCH",
        &format!("/api/v2/globalCblDefinitions/{SOURCE_DEF}"),
        &authority,
        Some(json!({
            "expected_revision": old_revision,
            "name": "Shared Source Event II",
            "entries": [
                { "external_issue_identity_id": 8103, "issue_id": 7103,
                  "is_checkpoint": true, "checkpoint_target_issue_ids": [7101], "gate": "none" },
                { "external_issue_identity_id": 8101, "issue_id": 7101, "gate": "none" },
                { "external_issue_identity_id": 8102, "issue_id": 7102, "gate": "none" }
            ]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{edited}");
    assert_eq!(
        edited["propagated_adoption_count"], 2,
        "authority + reader B"
    );
    assert_eq!(edited["definition"]["name"], "Shared Source Event II");
    assert_ne!(
        edited["definition"]["revision"].as_str().unwrap(),
        old_revision,
        "a successful edit must advance the revision"
    );

    // B's participation reflects the authored rename/reorder/checkpoint,
    // mapped to B's own issues, with B's skipped flag preserved.
    let (status, b_list) = authed(
        &state,
        "GET",
        &format!("/api/v2/reading-lists/{b_list_id}"),
        &reader_b,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{b_list}");
    assert_eq!(b_list["name"], "Shared Source Event II");
    assert_eq!(entry_issue_ids(&b_list), vec![7203, 7201, 7202]);
    let entries = b_list["entries"].as_array().unwrap();
    assert_eq!(entries[0]["is_checkpoint"], true);
    assert_eq!(entries[0]["checkpoint_target_issue_ids"], json!([7201]));
    assert_eq!(entries[2]["skipped"], true, "personal skip preserved");

    // The authority's own participation propagated too, keeping its skip.
    let (status, a_list) = authed(
        &state,
        "GET",
        "/api/v2/reading-lists/9501",
        &authority,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{a_list}");
    assert_eq!(entry_issue_ids(&a_list), vec![7103, 7101, 7102]);
    assert_eq!(
        a_list["entries"][2]["skipped"], true,
        "authority personal skip preserved"
    );

    // Personal state outside the projection is untouched by adoption+edit.
    let b_decisions: i64 = conn
        .query_one(
            "SELECT count(*) FROM custom_cbl_overlap_decisions WHERE list_id = $1",
            &[&b_list_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(b_decisions, 1, "B overlap decision preserved");
    let a_decisions: i64 = conn
        .query_one(
            "SELECT count(*) FROM custom_cbl_overlap_decisions WHERE list_id = 9501",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(a_decisions, 1, "authority overlap decision preserved");
    let b_issue: (String, bool) = conn
        .query_one(
            "SELECT status, read_at IS NOT NULL FROM issues WHERE id = 7201",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(
        b_issue,
        ("read".to_string(), true),
        "adoption/edit never rewrites read state"
    );
    let b_rating: f64 = conn
        .query_one("SELECT last_rating FROM threads WHERE id = 6102", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(b_rating, 4.5, "ratings untouched");
    let b_queue: i32 = conn
        .query_one("SELECT queue_position FROM threads WHERE id = 6102", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(b_queue, 22, "queue untouched");

    // Replaying the pre-edit revision now conflicts.
    let (status, body) = authed(
        &state,
        "PATCH",
        &format!("/api/v2/globalCblDefinitions/{SOURCE_DEF}"),
        &authority,
        Some(json!({ "expected_revision": old_revision, "name": "Too Late" })),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
}
