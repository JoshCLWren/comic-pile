#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Regression for #6509 shared-definition integration: adoption commits link
//! the canonical list into the shared-definition contract; equivalent
//! selections converge, customized ones stay distinct, #6634 still rejects.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{db, router, test_support, AppState};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::Arc;
use tower::ServiceExt;

static NEXT_IP: AtomicU16 = AtomicU16::new(80);

async fn database() -> (Arc<AppState>, tokio::sync::MutexGuard<'static, ()>) {
    let state = test_support::test_state_with_register_budget(4)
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

fn cookie_value(cookies: &[String], name: &str) -> Option<String> {
    cookies.iter().find_map(|cookie| {
        cookie
            .strip_prefix(&format!("{name}="))
            .and_then(|rest| rest.split(';').next())
            .map(str::to_owned)
    })
}

async fn register_and_login(state: &Arc<AppState>, username: &str) -> (String, String) {
    let ip = NEXT_IP.fetch_add(1, Ordering::Relaxed);
    let request = Request::builder()
        .method("POST")
        .uri("/api/v2/auth/register")
        .header(header::CONTENT_TYPE, "application/json")
        .header("x-forwarded-for", format!("198.51.100.{ip}"))
        .body(Body::from(
            json!({
                "username": username,
                "email": format!("{username}@example.com"),
                "password": "correct-horse-battery"
            })
            .to_string(),
        ))
        .unwrap();
    let response = router(state.clone()).oneshot(request).await.unwrap();
    let status = response.status();
    let cookies = response
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok().map(str::to_owned))
        .collect::<Vec<_>>();
    let body = to_bytes(response.into_body(), 65536).await.unwrap();
    let registered: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    assert_eq!(status, StatusCode::OK, "{registered}");
    let csrf = cookie_value(&cookies, "csrf_token").expect("csrf cookie");
    let token = registered["access_token"]
        .as_str()
        .expect("access token")
        .to_string();
    (token, csrf)
}

async fn authed_json(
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
        .header("x-forwarded-for", "198.51.100.200")
        .header(header::COOKIE, format!("csrf_token={csrf}"));
    if body.is_some() {
        builder = builder.header(header::CONTENT_TYPE, "application/json");
    }
    let request = builder
        .body(body.map_or_else(Body::empty, |value| Body::from(value.to_string())))
        .unwrap();
    send(state, request).await
}

async fn user_id_for(state: &Arc<AppState>, username: &str) -> i32 {
    let conn = db::checkout(state).await.expect("user lookup connection");
    conn.query_one("SELECT id FROM users WHERE username = $1", &[&username])
        .await
        .expect("registered user row")
        .get(0)
}

/// Two-entry source at `base` ids (source/list share `base`).
async fn seed_source(conn: &tokio_postgres::Client, base: i32, hash: &str, rev: &str, path: &str) {
    conn.batch_execute(&format!(
        r#"
        INSERT INTO cbl_sources (id, repository, revision_sha, synced_at, created_at, updated_at) VALUES ({base}, '/mnt/bigdata/CBL-ReadingLists', '{rev}', NOW(), NOW(), NOW());
        INSERT INTO cbl_source_lists (id, source_id, source_path, name, declared_issue_count, content_hash, revision_sha, active, created_at, updated_at) VALUES ({base}, {base}, '{path}', 'Shared Test CBL', 2, '{hash}', '{rev}', TRUE, NOW(), NOW());
        INSERT INTO external_identities (id, provider, entity_type, external_id, metadata_json, created_at, updated_at) VALUES ({base}, 'comicvine', 'issue', '4000-{base}-1', '{{}}'::json, NOW(), NOW()), ({}, 'comicvine', 'series', '4050-{base}', '{{}}'::json, NOW(), NOW()), ({}, 'comicvine', 'issue', '4000-{base}-2', '{{}}'::json, NOW(), NOW());
        INSERT INTO cbl_source_entries (id, list_id, "position", series_name, issue_number, volume_year, publication_year, external_issue_identity_id, external_series_identity_id, created_at) VALUES ({base}, {base}, 0, 'Shared Series', '1', 2020, 2020, {base}, {}, NOW()), ({}, {base}, 1, 'New Series', '1', 2024, 2024, {}, NULL, NOW());
        "#,
        base + 1,
        base + 2,
        base + 1,
        base + 2,
        base + 2
    ))
    .await
    .expect("seed CBL source");
}

/// Full content of the three legacy Plan tables, ordered for change detection.
async fn legacy_snapshot(conn: &tokio_postgres::Client) -> (String, String, String) {
    let mut tables = Vec::new();
    for (table, order) in [
        ("continuity_plans", "t.id"),
        ("reading_plan_issues", "t.plan_id, t.occurrence_id"),
        ("reading_plan_sources", "t.id"),
    ] {
        let sql = format!("SELECT COALESCE(jsonb_agg(to_jsonb(t) ORDER BY {order}), '[]'::jsonb)::text FROM {table} t");
        let text: String = conn
            .query_one(&sql, &[])
            .await
            .expect("legacy snapshot")
            .get(0);
        tables.push(text);
    }
    (tables[0].clone(), tables[1].clone(), tables[2].clone())
}

fn adoption_body(hash: &str, rev: &str, key: &str, exclude_second: bool) -> Value {
    let mut overrides = Vec::new();
    if exclude_second {
        overrides.push(json!({"cbl_position": 1, "decision": "exclude"}));
    }
    json!({
        "entry_decisions": {},
        "series_decisions": [],
        "series_overrides": overrides,
        "content_hash": hash,
        "revision_sha": rev,
        "idempotency_key": key,
    })
}

async fn definition_id_for_list(conn: &tokio_postgres::Client, list_id: i32) -> Option<i32> {
    conn.query_opt(
        "SELECT definition_id FROM global_cbl_definition_adoptions WHERE custom_cbl_list_id = $1",
        &[&list_id],
    )
    .await
    .expect("adoption lookup")
    .map(|row| row.get(0))
}

async fn shared_definition(
    state: &Arc<AppState>,
    list_id: i32,
    token: &str,
    csrf: &str,
) -> (StatusCode, Value) {
    authed_json(
        state,
        "GET",
        &format!("/api/v2/reading-lists/{list_id}/sharedDefinition"),
        token,
        csrf,
        None,
    )
    .await
}

#[tokio::test]
async fn adoption_commit_integrates_shared_definition_and_preserves_choices_6509() {
    let (state, _db) = database().await;
    let (token_a, csrf_a) = register_and_login(&state, "cp-6509-shared-a").await;
    let user_a = user_id_for(&state, "cp-6509-shared-a").await;
    let conn = db::checkout(&state).await.expect("seed db");
    seed_source(&conn, 650961, "h-6509s", "rev-6509s", "DC/Test/Shared.cbl").await;
    // A already owns the first issue (confirmed identity); the second is created.
    conn.batch_execute(&format!(
        r#"
        INSERT INTO threads (id, user_id, title, issues_remaining, queue_position, status, total_issues, reading_progress, created_at)
        VALUES (650971, {user_a}, 'Shared Series', 1, 1, 'active', 1, 'not_started', NOW());
        INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
        VALUES (650972, 650971, '1', 'unread', NOW(), 1);
        INSERT INTO thread_external_series_mappings (thread_id, external_identity_id, status, evidence_source, created_at, updated_at)
        VALUES (650971, 650962, 'confirmed', 'test', NOW(), NOW());
        INSERT INTO issue_external_identity_mappings (issue_id, external_identity_id, status, evidence_source, evidence_json, created_at, updated_at)
        VALUES (650972, 650961, 'confirmed', 'test', '{{}}'::json, NOW(), NOW());
        INSERT INTO continuity_plans
          (id, user_id, name, ordering_mode, nodes_json, lanes_json, created_at, updated_at)
        VALUES (650980, {user_a}, 'Legacy sentinel', 'informational',
           '[{{"id":"sentinel","node_type":"issue","ref_id":650972}}]'::json, '[]'::json, NOW(), NOW());
        INSERT INTO reading_plan_issues (plan_id, occurrence_id, issue_id, lane_id, display_position, label)
        VALUES (650980, 'sentinel-occurrence', 650972, 'default', 0, 'Legacy sentinel');
        INSERT INTO reading_plan_sources (plan_id, raw_source_path, recorded_at)
        VALUES (650980, 'custom-cbl:650999', NOW());
        "#
    ))
    .await
    .expect("seed owned issue and legacy sentinel");
    let legacy_before = legacy_snapshot(&conn).await;
    drop(conn);

    let url = "/api/v2/reading-lists/650961/adoption-commits";
    let (status, first) = authed_json(
        &state,
        "POST",
        url,
        &token_a,
        &csrf_a,
        Some(adoption_body("h-6509s", "rev-6509s", "a-first", false)),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{status} {first}");
    let list_a = first["custom_cbl_list_id"].as_i64().expect("list A") as i32;
    let conn = db::checkout(&state).await.expect("verify first adoption");
    let definition_a = definition_id_for_list(&conn, list_a)
        .await
        .expect("A linked to a definition");
    let header = conn
        .query_one(
            "SELECT definition_key, authority_user_id, authority_custom_cbl_list_id, \
                    source_cbl_source_list_id \
             FROM global_cbl_definitions WHERE id = $1",
            &[&definition_a],
        )
        .await
        .expect("definition header");
    let key: String = header.get(0);
    assert!(key.starts_with("source_list:650961:"), "key={key}");
    assert_eq!(header.get::<_, i32>(1), user_a);
    assert_eq!(header.get::<_, i32>(2), list_a);
    assert_eq!(header.get::<_, Option<i32>>(3), Some(650961));
    let def_entries: i32 = conn
        .query_one(
            "SELECT count(*)::int FROM global_cbl_definition_entries WHERE definition_id = $1",
            &[&definition_a],
        )
        .await
        .expect("definition entries")
        .get(0);
    assert_eq!(def_entries, 2);
    let def_links: i32 = conn
        .query_one(
            "SELECT count(*)::int FROM global_cbl_definition_source_links \
             WHERE definition_id = $1 AND cbl_source_list_id = 650961",
            &[&definition_a],
        )
        .await
        .expect("definition source links")
        .get(0);
    assert_eq!(def_links, 1);
    let personal_entries: i64 = conn
        .query_one(
            "SELECT COUNT(*)::bigint FROM custom_cbl_entries WHERE list_id = $1",
            &[&list_a],
        )
        .await
        .expect("personal entries")
        .get(0);
    assert_eq!(personal_entries, 2, "reader choices stay materialized");
    assert_eq!(legacy_snapshot(&conn).await, legacy_before);
    drop(conn);
    // Owner resolves the linked definition by participation; foreign reads 404.
    let (status, body) = shared_definition(&state, list_a, &token_a, &csrf_a).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["definition"]["id"], definition_a, "{body}");
    assert_eq!(
        body["definition"]["my_custom_cbl_list_id"], list_a,
        "{body}"
    );
    assert_eq!(
        body["definition"]["source_cbl_source_list_id"], 650961,
        "{body}"
    );
    assert_eq!(body["definition"]["entry_count"], 2, "{body}");
    // Reader B with the equivalent full selection shares the same definition.
    let (token_b, csrf_b) = register_and_login(&state, "cp-6509-shared-b").await;
    let user_b = user_id_for(&state, "cp-6509-shared-b").await;
    let (foreign_status, _) = shared_definition(&state, list_a, &token_b, &csrf_b).await;
    assert_eq!(foreign_status, StatusCode::NOT_FOUND);
    let (status, second) = authed_json(
        &state,
        "POST",
        url,
        &token_b,
        &csrf_b,
        Some(adoption_body("h-6509s", "rev-6509s", "b-first", false)),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{status} {second}");
    let list_b = second["custom_cbl_list_id"].as_i64().expect("list B") as i32;
    assert_ne!(list_b, list_a);
    let conn = db::checkout(&state).await.expect("verify second adoption");
    assert_eq!(
        definition_id_for_list(&conn, list_b).await,
        Some(definition_a)
    );
    let b_adoption_user: i32 = conn
        .query_one(
            "SELECT user_id FROM global_cbl_definition_adoptions \
             WHERE custom_cbl_list_id = $1",
            &[&list_b],
        )
        .await
        .expect("B adoption")
        .get(0);
    assert_eq!(b_adoption_user, user_b);
    drop(conn);
    let (status, body) = shared_definition(&state, list_b, &token_b, &csrf_b).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["definition"]["id"], definition_a, "{body}");
    assert_eq!(
        body["definition"]["my_custom_cbl_list_id"], list_b,
        "{body}"
    );
    assert_eq!(body["definition"]["adopter_count"], 2, "{body}");
    // Reader C with a customized (excluded) selection is a distinct definition.
    let (token_c, csrf_c) = register_and_login(&state, "cp-6509-shared-c").await;
    let (status, third) = authed_json(
        &state,
        "POST",
        url,
        &token_c,
        &csrf_c,
        Some(adoption_body("h-6509s", "rev-6509s", "c-first", true)),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{status} {third}");
    let list_c = third["custom_cbl_list_id"].as_i64().expect("list C") as i32;
    let conn = db::checkout(&state).await.expect("verify third adoption");
    let definition_c = definition_id_for_list(&conn, list_c)
        .await
        .expect("C linked");
    assert_ne!(
        definition_c, definition_a,
        "customized selection stays distinct"
    );
    let c_entries: i64 = conn
        .query_one(
            "SELECT COUNT(*)::bigint FROM custom_cbl_entries WHERE list_id = $1",
            &[&list_c],
        )
        .await
        .expect("C entries")
        .get(0);
    assert_eq!(c_entries, 1);
    drop(conn);
    let (status, body) = shared_definition(&state, list_c, &token_c, &csrf_c).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["definition"]["entry_count"], 1, "{body}");
    // Duplicate plain Add by A (#6634) still rejects with zero integration drift.
    let (status, error) = authed_json(
        &state,
        "POST",
        url,
        &token_a,
        &csrf_a,
        Some(adoption_body("h-6509s", "rev-6509s", "a-second-add", false)),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{status} {error}");
    assert_eq!(error["detail"]["code"], "already_adopted", "{error}");
    // Explicit version-guarded Update keeps A's original definition link even
    // though the personal selection now diverges from it.
    let mut update = adoption_body("h-6509s", "rev-6509s", "a-update", true);
    update["list_version"] = json!(1);
    let (status, updated) = authed_json(&state, "POST", url, &token_a, &csrf_a, Some(update)).await;
    assert_eq!(status, StatusCode::OK, "{status} {updated}");
    assert_eq!(updated["custom_cbl_list_id"], list_a, "{updated}");
    let conn = db::checkout(&state).await.expect("verify update");
    assert_eq!(
        definition_id_for_list(&conn, list_a).await,
        Some(definition_a)
    );
    let defs_for_source: i64 = conn
        .query_one(
            "SELECT COUNT(*)::bigint FROM global_cbl_definitions \
             WHERE source_cbl_source_list_id = 650961",
            &[],
        )
        .await
        .expect("definitions for source")
        .get(0);
    assert_eq!(defs_for_source, 2, "full + customized definitions only");
    let def_entries_after: i32 = conn
        .query_one(
            "SELECT count(*)::int FROM global_cbl_definition_entries WHERE definition_id = $1",
            &[&definition_a],
        )
        .await
        .expect("definition entries after update")
        .get(0);
    assert_eq!(
        def_entries_after, 2,
        "personal update never rewrites the definition"
    );
    let a_entries: i64 = conn
        .query_one(
            "SELECT COUNT(*)::bigint FROM custom_cbl_entries WHERE list_id = $1",
            &[&list_a],
        )
        .await
        .expect("A entries after update")
        .get(0);
    assert_eq!(a_entries, 1);
    assert_eq!(legacy_snapshot(&conn).await, legacy_before);
}

#[tokio::test]
async fn concurrent_equivalent_adoptions_converge_on_one_definition_6509() {
    let (state, _db) = database().await;
    let (token_d, csrf_d) = register_and_login(&state, "cp-6509-shared-d").await;
    let (token_e, csrf_e) = register_and_login(&state, "cp-6509-shared-e").await;
    let conn = db::checkout(&state).await.expect("seed db");
    seed_source(&conn, 650962, "h-6509r", "rev-6509r", "DC/Test/Race.cbl").await;
    drop(conn);

    let url = "/api/v2/reading-lists/650962/adoption-commits";
    let first = authed_json(
        &state,
        "POST",
        url,
        &token_d,
        &csrf_d,
        Some(adoption_body("h-6509r", "rev-6509r", "d-race", false)),
    );
    let second = authed_json(
        &state,
        "POST",
        url,
        &token_e,
        &csrf_e,
        Some(adoption_body("h-6509r", "rev-6509r", "e-race", false)),
    );
    let (first, second) = tokio::join!(first, second);
    assert_eq!(first.0, StatusCode::CREATED, "{first:?}");
    assert_eq!(second.0, StatusCode::CREATED, "{second:?}");
    let list_d = first.1["custom_cbl_list_id"].as_i64().expect("list D") as i32;
    let list_e = second.1["custom_cbl_list_id"].as_i64().expect("list E") as i32;
    assert_ne!(list_d, list_e);
    let conn = db::checkout(&state).await.expect("verify race");
    let defs: i64 = conn
        .query_one(
            "SELECT COUNT(*)::bigint FROM global_cbl_definitions \
             WHERE source_cbl_source_list_id = 650962",
            &[],
        )
        .await
        .expect("race definitions")
        .get(0);
    assert_eq!(
        defs, 1,
        "equivalent concurrent adoptions share one definition"
    );
    let def_d = definition_id_for_list(&conn, list_d)
        .await
        .expect("D linked");
    assert_eq!(definition_id_for_list(&conn, list_e).await, Some(def_d));
    let adoptions: i64 = conn
        .query_one(
            "SELECT COUNT(*)::bigint FROM global_cbl_definition_adoptions \
             WHERE definition_id = $1",
            &[&def_d],
        )
        .await
        .expect("race adoptions")
        .get(0);
    assert_eq!(adoptions, 2);
    let def_entries: i32 = conn
        .query_one(
            "SELECT count(*)::int FROM global_cbl_definition_entries WHERE definition_id = $1",
            &[&def_d],
        )
        .await
        .expect("race definition entries")
        .get(0);
    assert_eq!(def_entries, 2);
}
