#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #7650 rehearsal: `custom_cbl_source_links` adoption decisions move from
//! `selections_json` / `overlap_decisions_json` into typed tables.
//!
//! The fixture covers every key the writer emits plus the odd variants: int32
//! entry/override keys (including 0 and a negative), a series key with quotes
//! and Unicode, adopted ids deliberately out of id order, created issue/thread
//! provenance, both overlap choices out of order, a NULL payload and an empty
//! payload. The migration is replayed through the real API read path, a replay
//! copies nothing twice, and a malformed choice aborts before anything is
//! copied.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{config::Config, router, test_support, AppState};
use serde_json::{json, Value};
use std::sync::Arc;
use tower::ServiceExt;

const MIGRATION: &str =
    include_str!("../../migrate/migrations/U1797943779__source_link_typed_decisions.sql");
const PRESENCE_MIGRATION: &str =
    include_str!("../../migrate/migrations/U1797967000__source_link_decision_presence.sql");

async fn apply_migrations(admin: &deadpool_postgres::Object, context: &str) {
    admin
        .batch_execute(MIGRATION)
        .await
        .unwrap_or_else(|error| panic!("{context} (base migration): {error}"));
    admin
        .batch_execute(PRESENCE_MIGRATION)
        .await
        .unwrap_or_else(|error| panic!("{context} (presence migration): {error}"));
}

struct Fixture {
    state: Arc<AppState>,
    token: String,
    user_id: i32,
    _guard: tokio::sync::MutexGuard<'static, ()>,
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
    let guard = test_support::reset_for_test(&state).await;
    let suffix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let (token, _csrf, user_id) =
        test_support::seeded_user::seed_user(&state, &format!("source-link-7650-{suffix}")).await;
    Fixture {
        state,
        token,
        user_id,
        _guard: guard,
    }
}

/// Admin connection used only to replay the idempotent migration SQL. The DML
/// test role deliberately cannot issue schema DDL.
async fn admin_connection() -> deadpool_postgres::Object {
    let url = test_support::process_admin_url();
    let state = AppState::new(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some(test_support::TEST_JWT_SECRET.into()),
            "RUST_ROLL_POOL_SIZE" => Some("1".into()),
            _ => None,
        })
        .unwrap(),
    )
    .unwrap();
    state.pool.get().await.unwrap()
}

async fn get(state: &Arc<AppState>, token: &str, uri: &str) -> (StatusCode, Value) {
    let response = router(state.clone())
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(uri)
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 256 * 1024).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

/// One reader, one thread with three issues, one CBL source with three lists,
/// three owned Reading Lists and their source links.
async fn seed_base(fixture: &Fixture) {
    let user_id = fixture.user_id;
    let conn = fixture.state.pool.get().await.unwrap();
    conn.batch_execute(&format!(
        r#"
        INSERT INTO threads
          (id, user_id, title, issues_remaining, queue_position, status,
           manual_creator_credits, is_test, is_blocked, queue_position_is_manual, created_at)
        VALUES (765001, {user_id}, 'Source Link Series', 0, 1, 'active',
                '[]'::json, false, false, false, NOW());

        INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
        VALUES (765010, 765001, '1', 'unread', NOW(), 1),
               (765011, 765001, '2', 'unread', NOW(), 2),
               (765012, 765001, '3', 'unread', NOW(), 3);

        INSERT INTO cbl_sources (id, repository, revision_sha, synced_at, created_at, updated_at)
        VALUES (765020, 'fixture/7650', 'rev', NOW(), NOW(), NOW());

        INSERT INTO cbl_source_lists
          (id, source_id, source_path, name, declared_issue_count, content_hash,
           revision_sha, active, created_at, updated_at)
        VALUES (765021, 765020, 'Fixture/7650-a.cbl', 'Fixture A', 3, 'hash-a', 'rev', TRUE, NOW(), NOW()),
               (765022, 765020, 'Fixture/7650-b.cbl', 'Fixture B', 3, 'hash-b', 'rev', TRUE, NOW(), NOW()),
               (765023, 765020, 'Fixture/7650-c.cbl', 'Fixture C', 3, 'hash-c', 'rev', TRUE, NOW(), NOW()),
               (765024, 765020, 'Fixture/7650-d.cbl', 'Fixture D', 3, 'hash-d', 'rev', TRUE, NOW(), NOW());

        INSERT INTO custom_cbl_lists (id, user_id, name, description, mode, created_at, updated_at)
        VALUES (765030, {user_id}, 'Typed decisions', NULL, 'loose', NOW(), NOW()),
               (765031, {user_id}, 'Null decisions', NULL, 'loose', NOW(), NOW()),
               (765032, {user_id}, 'Empty decisions', NULL, 'loose', NOW(), NOW()),
               (765033, {user_id}, 'Inventory decisions', NULL, 'loose', NOW(), NOW());
        "#
    ))
    .await
    .expect("seed base rows");
}

fn full_selections() -> Value {
    json!({
        "entry_decisions": {"0": "include", "-7": "exclude"},
        "series_decisions": {
            "provider-series:comicvine:4050-9": "exclude",
            "unicode-\"series\"-é": "include"
        },
        "series_overrides": {"0": "include", "12": "exclude"},
        "adopted_issue_ids": [765012, 765010, 765011],
        "created_artifacts": {"issue_ids": [765010, 765012], "thread_ids": [765001]}
    })
}

fn full_overlap() -> Value {
    json!([
        {"overlap_id": "pair-b", "choice": "continue_series"},
        {"overlap_id": "pair-a", "choice": "protect_order"}
    ])
}

/// The exact production inventory shape from #7650: the four original keys,
/// with no `created_artifacts` key (rows written before #7343).
fn inventory_selections() -> Value {
    json!({
        "entry_decisions": {"-7": "exclude", "0": "include"},
        "series_decisions": {"provider-series:comicvine:4050-9": "exclude"},
        "series_overrides": {"-3": "exclude", "12": "include"},
        "adopted_issue_ids": [765011, 765010]
    })
}

fn inventory_overlap() -> Value {
    json!([{"overlap_id": "pair-inventory", "choice": "protect_order"}])
}

async fn seed_links(fixture: &Fixture, selections: &Value, overlap: &Value) {
    let conn = fixture.state.pool.get().await.unwrap();
    conn.execute(
        "INSERT INTO custom_cbl_source_links
           (id, user_id, cbl_source_list_id, custom_cbl_list_id, source_revision_sha,
            source_content_hash, list_version, selections_json, overlap_decisions_json,
            created_at, updated_at)
         VALUES (765040, $1, 765021, 765030, 'rev', 'hash', 3, $2, $3, NOW(), NOW())",
        &[&fixture.user_id, selections, overlap],
    )
    .await
    .expect("seed full source link");
    let inventory_selections_value = inventory_selections();
    let inventory_overlap_value = inventory_overlap();
    conn.execute(
        "INSERT INTO custom_cbl_source_links
           (id, user_id, cbl_source_list_id, custom_cbl_list_id, source_revision_sha,
            source_content_hash, list_version, selections_json, overlap_decisions_json,
            created_at, updated_at)
         VALUES (765043, $1, 765024, 765033, 'rev', 'hash', 3, $2, $3, NOW(), NOW())",
        &[
            &fixture.user_id,
            &inventory_selections_value,
            &inventory_overlap_value,
        ],
    )
    .await
    .expect("seed inventory source link");
    conn.batch_execute(&format!(
        "INSERT INTO custom_cbl_source_links
           (id, user_id, cbl_source_list_id, custom_cbl_list_id, source_revision_sha,
            source_content_hash, list_version, selections_json, overlap_decisions_json,
            created_at, updated_at)
         VALUES (765041, {user}, 765022, 765031, 'rev', 'hash', 1, NULL, NULL, NOW(), NOW()),
                (765042, {user}, 765023, 765032, 'rev', 'hash', 1, '{{}}'::jsonb, '[]'::jsonb, NOW(), NOW())",
        user = fixture.user_id
    ))
    .await
    .expect("seed null/empty source links");
}

async fn table_counts(conn: &deadpool_postgres::Object) -> Vec<String> {
    let row = conn
        .query_one(
            "SELECT
               COALESCE((SELECT string_agg(overlap_id || ':' || choice, ',' ORDER BY ordinal)
                           FROM cbl_source_link_overlap_decisions WHERE link_id = 765040), ''),
               (SELECT count(*)::text FROM cbl_source_link_series_decisions WHERE link_id = 765040),
               (SELECT count(*)::text FROM cbl_source_link_series_overrides WHERE link_id = 765040),
               (SELECT count(*)::text FROM cbl_source_link_entry_decisions WHERE link_id = 765040),
               COALESCE((SELECT string_agg(issue_id::text, ',' ORDER BY ordinal)
                           FROM cbl_source_link_adopted_issues WHERE link_id = 765040), ''),
               (SELECT count(*)::text FROM cbl_source_link_created_issues WHERE link_id = 765040),
               (SELECT count(*)::text FROM cbl_source_link_created_threads WHERE link_id = 765040),
               (SELECT count(*)::text FROM cbl_source_link_overlap_decisions),
               (SELECT count(*)::text FROM cbl_source_link_adopted_issues),
               (SELECT count(*)::text FROM cbl_source_link_created_issues)
             ",
            &[],
        )
        .await
        .expect("typed counts");
    (0..10).map(|index| row.get(index)).collect()
}

#[tokio::test]
async fn source_link_json_backfills_typed_and_the_read_path_round_trips_it() {
    let fixture = setup().await;
    seed_base(&fixture).await;
    let selections = full_selections();
    let overlap = full_overlap();
    seed_links(&fixture, &selections, &overlap).await;

    let admin = admin_connection().await;
    let link_before: String = admin
        .query_one(
            "SELECT to_jsonb(s)::text FROM custom_cbl_source_links s WHERE s.id = 765040",
            &[],
        )
        .await
        .expect("source link before backfill")
        .get(0);
    apply_migrations(&admin, "first migration replay").await;
    let link_after: String = admin
        .query_one(
            "SELECT to_jsonb(s)::text FROM custom_cbl_source_links s WHERE s.id = 765040",
            &[],
        )
        .await
        .expect("source link after backfill")
        .get(0);
    assert_eq!(
        link_before, link_after,
        "the additive migration never changes the existing row"
    );

    assert_eq!(
        table_counts(&admin).await,
        vec![
            "pair-b:continue_series,pair-a:protect_order".to_string(),
            "2".to_string(),
            "2".to_string(),
            "2".to_string(),
            "765012,765010,765011".to_string(),
            "2".to_string(),
            "1".to_string(),
            "3".to_string(),
            "5".to_string(),
            "2".to_string(),
        ],
        "every JSON key lands in its typed table, in order"
    );

    // A replay copies nothing twice.
    apply_migrations(&admin, "idempotent migration replay").await;
    assert_eq!(
        table_counts(&admin).await,
        vec![
            "pair-b:continue_series,pair-a:protect_order".to_string(),
            "2".to_string(),
            "2".to_string(),
            "2".to_string(),
            "765012,765010,765011".to_string(),
            "2".to_string(),
            "1".to_string(),
            "3".to_string(),
            "5".to_string(),
            "2".to_string(),
        ],
        "a replay copies nothing twice"
    );
    drop(admin);

    // The API read path rebuilds exactly the committed documents from the
    // typed rows (the JSON columns are no longer read).
    let (status, body) = get(
        &fixture.state,
        &fixture.token,
        "/api/v2/reading-lists/765030",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["selections"], selections, "{body}");
    assert_eq!(body["overlap_decisions"], overlap, "{body}");

    // The production inventory shape rebuilds the exact four keys it held:
    // no `created_artifacts` key is added when the JSON did not carry one.
    let (status, inventory_body) = get(
        &fixture.state,
        &fixture.token,
        "/api/v2/reading-lists/765033",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{inventory_body}");
    assert_eq!(
        inventory_body["selections"],
        inventory_selections(),
        "{inventory_body}"
    );
    assert_eq!(
        inventory_body["overlap_decisions"],
        inventory_overlap(),
        "{inventory_body}"
    );

    // NULL payloads stay null; empty `{}` / `[]` payloads stay empty. Neither
    // is padded into a full document.
    let (status, null_body) = get(
        &fixture.state,
        &fixture.token,
        "/api/v2/reading-lists/765031",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{null_body}");
    assert_eq!(null_body["selections"], Value::Null, "{null_body}");
    assert_eq!(null_body["overlap_decisions"], Value::Null, "{null_body}");

    let (status, empty_body) = get(
        &fixture.state,
        &fixture.token,
        "/api/v2/reading-lists/765032",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{empty_body}");
    assert_eq!(empty_body["selections"], json!({}), "{empty_body}");
    assert_eq!(empty_body["overlap_decisions"], json!([]), "{empty_body}");
}

#[tokio::test]
async fn malformed_source_link_json_aborts_the_backfill_before_copying() {
    let fixture = setup().await;
    seed_base(&fixture).await;
    let selections = full_selections();
    let overlap = json!([{"overlap_id": "pair-a", "choice": "nope"}]);
    seed_links(&fixture, &selections, &overlap).await;

    let admin = admin_connection().await;
    let error = admin
        .batch_execute(MIGRATION)
        .await
        .expect_err("an unknown overlap choice must abort the migration");
    // tokio-postgres puts the server message on the error source, not in its
    // own Display, so assert against the database error text itself.
    let message = error
        .as_db_error()
        .map(|error| error.message().to_string())
        .unwrap_or_else(|| error.to_string());
    assert!(
        message.contains("overlap_decisions elements do not match"),
        "{error}"
    );

    // Validation runs before the inserts, so nothing was partially copied.
    let counts = table_counts(&admin).await;
    assert_eq!(counts[7], "0", "no overlap rows copied: {counts:?}");
    assert_eq!(counts[8], "0", "no adopted rows copied: {counts:?}");
}

#[tokio::test]
async fn duplicate_adopted_issue_ids_abort_the_presence_migration() {
    let fixture = setup().await;
    seed_base(&fixture).await;
    let selections = json!({
        "entry_decisions": {},
        "series_decisions": {},
        "series_overrides": {},
        "adopted_issue_ids": [765010, 765010]
    });
    seed_links(&fixture, &selections, &json!([])).await;

    let admin = admin_connection().await;
    admin
        .batch_execute(MIGRATION)
        .await
        .expect("base migration accepts the duplicate into the typed table once");
    let error = admin
        .batch_execute(PRESENCE_MIGRATION)
        .await
        .expect_err("a repeated adopted issue id must abort the presence migration");
    let message = error
        .as_db_error()
        .map(|error| error.message().to_string())
        .unwrap_or_else(|| error.to_string());
    assert!(
        message.contains("adopted_issue_ids elements repeat"),
        "{error}"
    );
    let documents: i64 = admin
        .query_one(
            "SELECT count(*)::bigint FROM cbl_source_link_decision_documents WHERE link_id = 765040",
            &[],
        )
        .await
        .expect("presence rows after refusal")
        .get(0);
    assert_eq!(documents, 0, "nothing was recorded before the refusal");
}
