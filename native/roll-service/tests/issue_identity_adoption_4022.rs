#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Native HTTP regressions for #4022: source-linked, owner-scoped canonical
//! Reading List adoption. Every assertion below runs against real PostgreSQL
//! through the mounted router; the legacy continuity Plan is never the adoption
//! identity.
//!
//! Split out of `issue_identity.rs` so each binary stays under the 500-line
//! source ratchet while keeping the same disposable-PostgreSQL scaffolding.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{config::Config, router, test_support, AppState};
use serde_json::{json, Value};
use std::sync::Arc;
use tower::ServiceExt;

const MIRROR_REPOSITORY: &str = "/mnt/bigdata/CBL-ReadingLists";
const MIRROR_SOURCE_PATH: &str =
    "/mnt/bigdata/CBL-ReadingLists/DC/Mister Miracle (1989)/Mister Miracle.cbl";
const ISSUE_ID: &str = "4000-123";
const VOLUME_ID: &str = "4050-9";

async fn setup() -> (
    Arc<AppState>,
    String,
    String,
    tokio::sync::MutexGuard<'static, ()>,
) {
    // This process's private clone of the canonical schema (test_support).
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
    let guard = comicpile_roll_service::test_support::reset_for_test(&state).await;

    let (token, csrf) = create_test_user(&state, "issue-identity").await;
    seed_catalog(&state).await;
    (state, token, csrf, guard)
}

/// Mint a valid access token for a reader without the bcrypt/HTTP registration
/// round trip. Auth only needs a `users` row with a matching `sub` claim plus a
/// non-empty `jti` (see `auth::identity::authenticate_claims`).
fn mint_test_token(username: &str, jti: &str) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let key = jsonwebtoken::EncodingKey::from_secret(
        comicpile_roll_service::test_support::TEST_JWT_SECRET.as_bytes(),
    )
    .unwrap();
    jsonwebtoken::encode(
        &jsonwebtoken::Header::new(jsonwebtoken::Algorithm::HS256),
        &json!({"sub": username, "jti": jti, "type": "access", "exp": now + 3600}),
        &key,
    )
    .unwrap()
}

/// Create an authenticated test user directly in the private database. The
/// CBL route assertions below are unchanged; this only removes a timing-
/// dependent bcrypt registration from setup so parallel/loaded runs are
/// deterministic (no retries and no longer timeouts).
async fn create_test_user(state: &Arc<AppState>, label: &str) -> (String, String) {
    let suffix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let username = format!("{label}-{suffix}");
    let conn = state.pool.get().await.unwrap();
    conn.execute(
        "INSERT INTO users (username, created_at) VALUES ($1, NOW())",
        &[&username],
    )
    .await
    .unwrap();
    let token = mint_test_token(&username, &format!("jti-{suffix}"));
    let csrf = format!("csrf-{suffix}");
    (token, csrf)
}

async fn send(state: &Arc<AppState>, request: Request<Body>) -> (StatusCode, Value) {
    let response = router(state.clone()).oneshot(request).await.unwrap();
    let status = response.status();
    // Large adoption responses carry a node per issue (#5522); allow enough
    // body room to assert the full atomic result instead of truncating it.
    let bytes = to_bytes(response.into_body(), 4 * 1024 * 1024)
        .await
        .unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

async fn get(state: &Arc<AppState>, token: &str, uri: &str) -> (StatusCode, Value) {
    send(
        state,
        Request::builder()
            .method("GET")
            .uri(uri)
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .body(Body::empty())
            .unwrap(),
    )
    .await
}

async fn seed_catalog(state: &Arc<AppState>) {
    let conn = state.pool.get().await.unwrap();
    conn.batch_execute(&format!(
        r#"
        INSERT INTO cbl_sources (id, repository, revision_sha, synced_at, created_at, updated_at)
        VALUES (1, '{MIRROR_REPOSITORY}', 'rev-1', NOW(), NOW(), NOW());

        INSERT INTO cbl_source_lists
          (id, source_id, source_path, name, declared_issue_count, content_hash,
           revision_sha, active, created_at, updated_at)
        VALUES
          (1, 1, '{MIRROR_SOURCE_PATH}', 'Mister Miracle 1989', 5, 'h-mm', 'rev-1', TRUE, NOW(), NOW()),
          (2, 1, 'DC/JLI/JLI.cbl', 'JLI', 10, 'h-jli', 'rev-1', TRUE, NOW(), NOW()),
          (3, 1, 'DC/Archived/Dead.cbl', 'Archived', 1, 'h-dead', 'rev-1', FALSE, NOW(), NOW());

        INSERT INTO external_identities
          (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
        VALUES
          (1, 'comicvine', 'issue', '{ISSUE_ID}', '{{}}'::json, NOW(), NOW()),
          (2, 'comicvine', 'series', '{VOLUME_ID}', '{{}}'::json, NOW(), NOW());

        INSERT INTO cbl_source_entries
          (id, list_id, "position", series_name, issue_number, volume_year,
           publication_year, external_issue_identity_id, external_series_identity_id, created_at)
        VALUES
          (1, 1, 0, 'Mister Miracle', '1', 1989, 1989, 1, 2, NOW()),
          (2, 1, 1, 'Mister Miracle', '2', 1989, 1989, 1, 2, NOW()),
          (3, 2, 0, 'Justice League', '1', 1987, NULL, NULL, NULL, NOW());
        "#
    ))
    .await
    .unwrap();
}

async fn post_json(
    state: &Arc<AppState>,
    token: &str,
    csrf: &str,
    uri: &str,
    body: Value,
) -> (StatusCode, Value) {
    send(
        state,
        Request::builder()
            .method("POST")
            .uri(uri)
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .header(header::CONTENT_TYPE, "application/json")
            .header("x-csrf-token", csrf)
            .header(header::COOKIE, format!("csrf_token={csrf}"))
            .body(Body::from(body.to_string()))
            .unwrap(),
    )
    .await
}

// ---------------------------------------------------------------------------
// #4022: source-linked, owner-scoped canonical Reading List adoption.
// Every assertion below runs against real PostgreSQL through the mounted
// router; the legacy continuity Plan is never the adoption identity.
// ---------------------------------------------------------------------------

async fn second_reader(state: &Arc<AppState>, label: &str) -> (String, String, i32) {
    let (token, csrf) = create_test_user(state, label).await;
    let (status, me) = get(state, &token, "/api/v2/auth/me").await;
    assert_eq!(status, StatusCode::OK, "{me}");
    (token, csrf, me["id"].as_i64().unwrap() as i32)
}

fn adoption_body(
    include_positions: &[i32],
    exclude_positions: &[i32],
    revision_sha: &str,
    content_hash: &str,
) -> Value {
    let mut overrides = Vec::new();
    for position in include_positions {
        overrides.push(json!({"cbl_position": position, "decision": "include"}));
    }
    for position in exclude_positions {
        overrides.push(json!({"cbl_position": position, "decision": "exclude"}));
    }
    json!({
        "entry_decisions": {},
        "series_decisions": [],
        "series_overrides": overrides,
        "content_hash": content_hash,
        "revision_sha": revision_sha,
    })
}

#[tokio::test]
async fn adoption_commit_source_link_is_the_canonical_identity_issue_4022() {
    let (state, token, csrf, _guard) = setup().await;
    let body = adoption_body(&[0], &[1], "rev-1", "h-mm");

    let (status, first) = post_json(
        &state,
        &token,
        &csrf,
        "/api/v2/reading-lists/1/adoption-commits",
        body.clone(),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{first}");
    let list_id = first["custom_cbl_list_id"].as_i64().unwrap() as i32;
    assert!(
        list_id > 0,
        "commit must return the canonical list ID: {first}"
    );
    assert_eq!(first["list_version"], 1, "{first}");

    let conn = state.pool.get().await.unwrap();
    let link = conn
        .query_one(
            "SELECT custom_cbl_list_id, list_version, source_revision_sha, source_content_hash
             FROM custom_cbl_source_links WHERE cbl_source_list_id = 1",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(link.get::<_, i32>(0), list_id);
    assert_eq!(link.get::<_, i32>(1), 1);
    assert_eq!(link.get::<_, String>(2), "rev-1");
    assert_eq!(link.get::<_, String>(3), "h-mm");

    // An exact retry replays the receipt: same list, same version, no new rows.
    let (status2, retry) = post_json(
        &state,
        &token,
        &csrf,
        "/api/v2/reading-lists/1/adoption-commits",
        body,
    )
    .await;
    assert!(
        status2 == StatusCode::CREATED || status2 == StatusCode::OK,
        "{retry}"
    );
    assert_eq!(retry["custom_cbl_list_id"], list_id, "{retry}");
    assert_eq!(retry["list_version"], 1, "{retry}");
    let entry_count: i64 = conn
        .query_one(
            "SELECT COUNT(*)::bigint FROM custom_cbl_entries WHERE list_id = $1",
            &[&list_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(entry_count, 1, "retry must not duplicate issues: {retry}");
}

#[tokio::test]
async fn adoption_commit_revision_and_list_version_guards_are_atomic_issue_4022() {
    let (state, token, csrf, _guard) = setup().await;
    let (status, first) = post_json(
        &state,
        &token,
        &csrf,
        "/api/v2/reading-lists/1/adoption-commits",
        adoption_body(&[0], &[1], "rev-1", "h-mm"),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{first}");
    let list_id = first["custom_cbl_list_id"].as_i64().unwrap() as i32;
    let conn = state.pool.get().await.unwrap();

    // Source revision changed after the preview: reject before any write.
    conn.execute(
        "UPDATE cbl_source_lists SET revision_sha = 'rev-2' WHERE id = 1",
        &[],
    )
    .await
    .unwrap();
    let (stale_status, stale) = post_json(
        &state,
        &token,
        &csrf,
        "/api/v2/reading-lists/1/adoption-commits",
        adoption_body(&[], &[0, 1], "rev-1", "h-mm"),
    )
    .await;
    assert_eq!(stale_status, StatusCode::CONFLICT, "{stale}");
    assert_eq!(stale["detail"]["code"], "stale_preview", "{stale}");
    let version: i32 = conn
        .query_one(
            "SELECT list_version FROM custom_cbl_source_links WHERE cbl_source_list_id = 1",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(version, 1, "stale source must not bump the list version");
    let entry_count: i64 = conn
        .query_one(
            "SELECT COUNT(*)::bigint FROM custom_cbl_entries WHERE list_id = $1",
            &[&list_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(entry_count, 1, "stale source must not create partial rows");

    // Restore the source, then send a stale owned-list version.
    conn.execute(
        "UPDATE cbl_source_lists SET revision_sha = 'rev-1' WHERE id = 1",
        &[],
    )
    .await
    .unwrap();
    let mut changed = adoption_body(&[], &[0, 1], "rev-1", "h-mm");
    changed["list_version"] = json!(0);
    let (version_status, version_body) = post_json(
        &state,
        &token,
        &csrf,
        "/api/v2/reading-lists/1/adoption-commits",
        changed,
    )
    .await;
    assert_eq!(version_status, StatusCode::CONFLICT, "{version_body}");
    assert_eq!(
        version_body["detail"]["code"], "stale_preview",
        "{version_body}"
    );
    let entry_count: i64 = conn
        .query_one(
            "SELECT COUNT(*)::bigint FROM custom_cbl_entries WHERE list_id = $1",
            &[&list_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(entry_count, 1, "stale list must not create partial rows");
}

#[tokio::test]
async fn adoption_commit_isolates_readers_and_same_name_sources_issue_4022() {
    let (state, token, csrf, _guard) = setup().await;
    let (status, first) = post_json(
        &state,
        &token,
        &csrf,
        "/api/v2/reading-lists/1/adoption-commits",
        adoption_body(&[0], &[1], "rev-1", "h-mm"),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{first}");
    let list_a = first["custom_cbl_list_id"].as_i64().unwrap() as i32;

    // A second reader adopting the same source gets a distinct owner-scoped list.
    let (token_b, csrf_b, user_b) = second_reader(&state, "issue-identity-b").await;
    let (status_b, second) = post_json(
        &state,
        &token_b,
        &csrf_b,
        "/api/v2/reading-lists/1/adoption-commits",
        adoption_body(&[0], &[1], "rev-1", "h-mm"),
    )
    .await;
    assert_eq!(status_b, StatusCode::CREATED, "{second}");
    let list_b = second["custom_cbl_list_id"].as_i64().unwrap() as i32;
    assert_ne!(
        list_a, list_b,
        "readers must not share a source-linked list"
    );

    // Same display name, different source identity: still distinct lists.
    let conn = state.pool.get().await.unwrap();
    conn.batch_execute(
        r#"
        INSERT INTO cbl_source_lists
          (id, source_id, source_path, name, declared_issue_count, content_hash,
           revision_sha, active, created_at, updated_at)
        VALUES (4, 1, 'DC/Duplicate/Mister Miracle.cbl', 'Mister Miracle 1989',
                1, 'h-dup', 'rev-1', TRUE, NOW(), NOW());
        INSERT INTO cbl_source_entries
          (id, list_id, "position", series_name, issue_number, volume_year,
           publication_year, external_issue_identity_id, external_series_identity_id, created_at)
        VALUES (990004, 4, 0, 'Mister Miracle', '3', 1989, 1989, 1, 2, NOW());
        "#,
    )
    .await
    .unwrap();
    drop(conn);
    let (status_dup, duplicate) = post_json(
        &state,
        &token,
        &csrf,
        "/api/v2/reading-lists/4/adoption-commits",
        adoption_body(&[0], &[], "rev-1", "h-dup"),
    )
    .await;
    assert_eq!(status_dup, StatusCode::CREATED, "{duplicate}");
    let list_dup = duplicate["custom_cbl_list_id"].as_i64().unwrap() as i32;
    assert_ne!(list_a, list_dup, "display name is not adoption identity");
    assert_ne!(list_b, list_dup, "display name is not adoption identity");

    let conn = state.pool.get().await.unwrap();
    let owners: Vec<(i32, i32)> = conn
        .query(
            "SELECT user_id, custom_cbl_list_id FROM custom_cbl_source_links
             WHERE cbl_source_list_id IN (1, 4) ORDER BY cbl_source_list_id, user_id",
            &[],
        )
        .await
        .unwrap()
        .into_iter()
        .map(|row| (row.get(0), row.get(1)))
        .collect();
    assert_eq!(owners.len(), 3, "one link per reader+source: {owners:?}");
    assert!(owners
        .iter()
        .any(|(uid, lid)| *uid == user_b && *lid == list_b));
}

#[tokio::test]
async fn adoption_commit_rejects_cross_owner_plan_and_leaves_no_rows_issue_4022() {
    let (state, token, csrf, _guard) = setup().await;
    let (_, _, user_b) = second_reader(&state, "issue-identity-owner").await;
    let conn = state.pool.get().await.unwrap();
    conn.execute(
        "INSERT INTO continuity_plans
           (id, user_id, name, ordering_mode, lanes_json, nodes_json, created_at, updated_at)
         VALUES (40220, $1, 'Other reader plan', 'informational',
                 '[{\"id\":\"default\",\"name\":\"Default\",\"order\":0}]'::jsonb,
                 '[]'::jsonb, NOW(), NOW())",
        &[&user_b],
    )
    .await
    .unwrap();
    drop(conn);

    let (status, body) = post_json(
        &state,
        &token,
        &csrf,
        "/api/v2/reading-lists/1/reading-plans/40220/adoption-commits",
        adoption_body(&[0], &[1], "rev-1", "h-mm"),
    )
    .await;
    assert!(
        status == StatusCode::NOT_FOUND || status == StatusCode::UNPROCESSABLE_ENTITY,
        "{status} {body}"
    );
    let conn = state.pool.get().await.unwrap();
    let links: i64 = conn
        .query_one(
            "SELECT COUNT(*)::bigint FROM custom_cbl_source_links WHERE cbl_source_list_id = 1",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        links, 0,
        "cross-owner adoption must not create a source link"
    );
}

#[tokio::test]
async fn adoption_commit_restores_committed_choices_on_reopen_issue_4022() {
    let (state, token, csrf, _guard) = setup().await;
    let mut body = adoption_body(&[0], &[1], "rev-1", "h-mm");
    body["series_decisions"] = json!([
        {"series_name": "provider-series:comicvine:4050-9", "decision": "exclude"}
    ]);
    body["overlap_decisions"] = json!([
        {"continuing_volume_id": "4050-9", "waiting_volume_id": "4050-10"}
    ]);

    let (status, committed) = post_json(
        &state,
        &token,
        &csrf,
        "/api/v2/reading-lists/1/adoption-commits",
        body,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{committed}");
    assert_eq!(
        committed["overlap_decisions"],
        json!([{"continuing_volume_id": "4050-9", "waiting_volume_id": "4050-10"}]),
        "{committed}"
    );
    let list_id = committed["custom_cbl_list_id"].as_i64().unwrap() as i32;

    let (open_status, reopened) =
        get(&state, &token, &format!("/api/v2/reading-lists/{list_id}")).await;
    assert_eq!(open_status, StatusCode::OK, "{reopened}");
    assert_eq!(reopened["list_version"], 1, "{reopened}");
    assert_eq!(reopened["source_revision_sha"], "rev-1", "{reopened}");
    assert_eq!(reopened["source_content_hash"], "h-mm", "{reopened}");
    let selections = &reopened["selections"];
    assert_eq!(
        selections["series_decisions"]["provider-series:comicvine:4050-9"], "exclude",
        "{reopened}"
    );
    assert_eq!(selections["series_overrides"]["0"], "include", "{reopened}");
    assert_eq!(
        reopened["overlap_decisions"][0]["waiting_volume_id"], "4050-10",
        "{reopened}"
    );
}

#[tokio::test]
async fn adoption_commit_revised_selection_keeps_manual_history_issue_4022() {
    let (state, token, csrf, _guard) = setup().await;
    let (status, first) = post_json(
        &state,
        &token,
        &csrf,
        "/api/v2/reading-lists/1/adoption-commits",
        adoption_body(&[0], &[1], "rev-1", "h-mm"),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{first}");
    let list_id = first["custom_cbl_list_id"].as_i64().unwrap() as i32;
    let (_, me) = get(&state, &token, "/api/v2/auth/me").await;
    let real_user = me["id"].as_i64().unwrap() as i32;
    let conn = state.pool.get().await.unwrap();

    // A manually added issue and the adopted issue's read history must survive
    // a revised source selection on the same source-linked list.
    conn.execute(
        "INSERT INTO threads
           (id, title, issues_remaining, queue_position, status, created_at, user_id)
         VALUES (40221, 'Manual extra', 1, 0, 'active', NOW(), $1)",
        &[&real_user],
    )
    .await
    .unwrap();
    conn.execute(
        "INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
         VALUES (40221, 40221, '99', 'unread', NOW(), 0)",
        &[],
    )
    .await
    .unwrap();
    conn.execute(
        "INSERT INTO custom_cbl_entries
           (list_id, issue_id, position, created_at, is_checkpoint,
            checkpoint_target_issue_ids, gate, skipped)
         VALUES ($1, 40221, 99, NOW(), false, '[]'::json, 'none', false)",
        &[&list_id],
    )
    .await
    .unwrap();
    conn.execute(
        "UPDATE issues SET status = 'read', read_at = NOW()
         WHERE id IN (
           SELECT issue_id FROM custom_cbl_entries WHERE list_id = $1 AND issue_id <> 40221
         )",
        &[&list_id],
    )
    .await
    .unwrap();

    // Both source positions resolve to one physical issue: the revised commit
    // must update the same list in place and not duplicate it.
    let mut revised = adoption_body(&[0, 1], &[], "rev-1", "h-mm");
    revised["list_version"] = json!(1);
    let (status2, second) = post_json(
        &state,
        &token,
        &csrf,
        "/api/v2/reading-lists/1/adoption-commits",
        revised,
    )
    .await;
    assert!(
        status2 == StatusCode::CREATED || status2 == StatusCode::OK,
        "{second}"
    );
    assert_eq!(second["custom_cbl_list_id"], list_id, "{second}");
    assert_eq!(second["list_version"], 2, "{second}");

    let entries: Vec<(i32, i32)> = conn
        .query(
            "SELECT issue_id, position FROM custom_cbl_entries WHERE list_id = $1 ORDER BY position",
            &[&list_id],
        )
        .await
        .unwrap()
        .into_iter()
        .map(|row| (row.get(0), row.get(1)))
        .collect();
    assert_eq!(
        entries.len(),
        2,
        "one adopted issue plus the manual extra: {entries:?}"
    );
    assert!(
        entries.iter().any(|(issue_id, _)| *issue_id == 40221),
        "{entries:?}"
    );
    let manual_status: String = conn
        .query_one("SELECT status FROM issues WHERE id = 40221", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        manual_status, "unread",
        "manual issue must not be marked read"
    );
    let adopted_read: i64 = conn
        .query_one(
            "SELECT COUNT(*)::bigint FROM issues
             WHERE id IN (
               SELECT issue_id FROM custom_cbl_entries WHERE list_id = $1 AND issue_id <> 40221
             ) AND status = 'read'",
            &[&list_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(adopted_read, 1, "adopted issue read history must survive");
}

#[tokio::test]
async fn adoption_commit_does_not_truncate_large_source_issue_4022() {
    let (state, token, csrf, _guard) = setup().await;
    let (_, me) = get(&state, &token, "/api/v2/auth/me").await;
    let real_user = me["id"].as_i64().unwrap() as i32;
    let conn = state.pool.get().await.unwrap();
    conn.batch_execute(&format!(
        r#"
        INSERT INTO cbl_source_lists
          (id, source_id, source_path, name, declared_issue_count, content_hash,
           revision_sha, active, created_at, updated_at)
        VALUES (5, 1, 'DC/Big/Big.cbl', 'Big Source', 1001, 'h-big', 'rev-1', TRUE, NOW(), NOW());
        INSERT INTO external_identities
          (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
        SELECT 500000 + g, 'comicvine', 'issue', 'CV-BIG-' || g, '{{}}'::json, NOW(), NOW()
        FROM generate_series(0, 1000) g;
        INSERT INTO threads
          (id, title, issues_remaining, queue_position, status, created_at, user_id)
        SELECT 500000 + g, 'Big ' || g, 1, g::int, 'active', NOW(), {real_user}
        FROM generate_series(0, 1000) g;
        INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
        SELECT 500000 + g, 500000 + g, (g + 1)::text, 'unread', NOW(), 0
        FROM generate_series(0, 1000) g;
        INSERT INTO issue_external_identity_mappings
          (issue_id, external_identity_id, status, evidence_source, evidence_json, created_at, updated_at)
        SELECT 500000 + g, 500000 + g, 'confirmed', 'cbl_adoption_commit', '{{}}'::json, NOW(), NOW()
        FROM generate_series(0, 1000) g;
        INSERT INTO cbl_source_entries
          (id, list_id, "position", series_name, issue_number, volume_year,
           publication_year, external_issue_identity_id, external_series_identity_id, created_at)
        SELECT 600000 + g, 5, g::int, 'Big Series', (g + 1)::text, 2000, 2000,
               500000 + g, NULL, NOW()
        FROM generate_series(0, 1000) g;
        "#
    ))
    .await
    .unwrap();
    drop(conn);

    let (status, body) = post_json(
        &state,
        &token,
        &csrf,
        "/api/v2/reading-lists/5/adoption-commits",
        adoption_body(&[], &[], "rev-1", "h-big"),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CREATED,
        "{}",
        String::from_utf8_lossy(&serde_json::to_vec(&body).unwrap_or_default())
    );
    let list_id = body["custom_cbl_list_id"].as_i64().unwrap() as i32;
    let conn = state.pool.get().await.unwrap();
    let count: i64 = conn
        .query_one(
            "SELECT COUNT(*)::bigint FROM custom_cbl_entries WHERE list_id = $1",
            &[&list_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(count, 1001, "all 1001 adopted issues must be persisted");
}
