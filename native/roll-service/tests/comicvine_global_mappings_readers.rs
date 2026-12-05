#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Two-reader reuse and owner-scoped status regressions for the global
//! ComicVine mapping layer (#6201). Requires `RUST_ROLL_TEST_DATABASE_URL`.

use comicpile_roll_service::{
    comicvine_v2::global_mappings::{
        alias_key, register_issue, register_series, resolve_by_alias, Scope,
    },
    db, test_support, AppState,
};

async fn state() -> (
    std::sync::Arc<AppState>,
    tokio::sync::MutexGuard<'static, ()>,
) {
    let state = test_support::test_state(3)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let guard = test_support::reset_for_test(&state).await;
    (state, guard)
}

#[tokio::test]
async fn two_readers_reuse_one_canonical_identity_without_library_leakage() {
    let (state, _guard) = state().await;
    let mut conn = db::checkout(&state).await.unwrap();
    conn.batch_execute(
            "INSERT INTO users (id, username, created_at) VALUES \
                (1, 'owner', now()), (2, 'reader', now()); \
             INSERT INTO external_identities \
                (id, provider, entity_type, external_id, external_url, metadata_json, created_at, updated_at) \
             VALUES (100, 'comicvine', 'issue', '2001', \
                     'https://comicvine.gamespot.com/issue/4000-2001/', \
                     '{\"volume_year\":\"2011\",\"publisher\":\"DC\",\"cover\":\"cached\"}'::json, now(), now()); \
             INSERT INTO threads \
                (id, user_id, title, issues_remaining, queue_position, status, created_at, is_test, is_blocked) \
             VALUES (10, 1, 'Batman', 1, 1, 'active', now(), false, false), \
                    (11, 2, 'Batman', 1, 1, 'active', now(), false, false); \
             INSERT INTO issues (id, thread_id, issue_number, position, status, created_at) \
             VALUES (20, 10, '1', 1, 'read', now()), (21, 11, '1', 1, 'unread', now()); \
             INSERT INTO issue_external_identity_mappings \
                (id, issue_id, external_identity_id, status, evidence_source, evidence_json, created_at, updated_at) \
             VALUES (30, 20, 100, 'confirmed', 'owner', '{}'::json, now(), now()), \
                    (31, 21, 100, 'confirmed', 'reader', '{}'::json, now(), now());",
        )
        .await
        .unwrap();
    {
        let tx = conn.transaction().await.unwrap();
        register_issue(&tx, 1, 20, "2001", 100, "owner")
            .await
            .unwrap();
        register_issue(&tx, 2, 21, "2001", 100, "reader")
            .await
            .unwrap();
        tx.commit().await.unwrap();
    }
    let tx = conn.transaction().await.unwrap();
    let alias = alias_key(Scope::Issue, "Batman", Some("2011"), Some("DC"), Some("1"));
    let resolved = resolve_by_alias(&tx, Scope::Issue, &alias)
        .await
        .unwrap()
        .expect("shared alias");
    assert_eq!(resolved.external_identity_id, 100);
    assert_eq!(resolved.authority, "user_confirmed");
    let identities: i64 = tx
        .query_one(
            "SELECT count(*) FROM external_identities \
                 WHERE provider = 'comicvine' AND entity_type = 'issue' AND external_id = '2001'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(identities, 1, "one shared identity, no per-user duplicate");
    let metadata: serde_json::Value = tx
        .query_one(
            "SELECT metadata_json::jsonb FROM external_identities WHERE id = 100",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(metadata["cover"], "cached", "cached provider art is reused");
    let owner_issue: i32 = tx
        .query_one(
            "SELECT count(*)::int FROM issues i JOIN threads t ON t.id = i.thread_id \
                 WHERE t.user_id = 1 AND i.id = 20",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    let reader_issue: i32 = tx
        .query_one(
            "SELECT count(*)::int FROM issues i JOIN threads t ON t.id = i.thread_id \
                 WHERE t.user_id = 2 AND i.id = 20",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        (owner_issue, reader_issue),
        (1, 0),
        "personal rows stay isolated"
    );
    tx.commit().await.unwrap();
}

#[tokio::test]
async fn a_competing_runtime_confirmation_is_retained_as_a_conflict() {
    let (state, _guard) = state().await;
    let mut conn = db::checkout(&state).await.unwrap();
    conn.batch_execute(
            "INSERT INTO users (id, username, created_at) VALUES \
                (1, 'owner', now()), (2, 'reader', now()); \
             INSERT INTO external_identities \
                (id, provider, entity_type, external_id, metadata_json, created_at, updated_at) \
             VALUES \
                (100, 'comicvine', 'issue', '2001', '{\"volume_year\":\"2011\",\"publisher\":\"DC\"}'::json, now(), now()), \
                (101, 'comicvine', 'issue', '2002', '{\"volume_year\":\"2011\",\"publisher\":\"DC\"}'::json, now(), now()); \
             INSERT INTO threads \
                (id, user_id, title, issues_remaining, queue_position, status, created_at, is_test, is_blocked) \
             VALUES \
                (10, 1, 'Batman', 1, 1, 'active', now(), false, false), \
                (11, 2, 'Batman', 1, 1, 'active', now(), false, false); \
             INSERT INTO issues (id, thread_id, issue_number, position, status, created_at) \
             VALUES (20, 10, '1', 1, 'unread', now()), (21, 11, '1', 1, 'unread', now()); \
             INSERT INTO issue_external_identity_mappings \
                (id, issue_id, external_identity_id, status, evidence_source, evidence_json, created_at, updated_at) \
             VALUES (30, 20, 100, 'confirmed', 'owner', '{}'::json, now(), now()), \
                    (31, 21, 101, 'confirmed', 'reader', '{}'::json, now(), now());",
        )
        .await
        .unwrap();
    let tx = conn.transaction().await.unwrap();
    register_issue(&tx, 1, 20, "2001", 100, "owner")
        .await
        .unwrap();
    register_issue(&tx, 2, 21, "2002", 101, "reader")
        .await
        .unwrap();
    let alias = alias_key(Scope::Issue, "Batman", Some("2011"), Some("DC"), Some("1"));
    let resolved = resolve_by_alias(&tx, Scope::Issue, &alias)
        .await
        .unwrap()
        .expect("first confirmation keeps the alias");
    assert_eq!(resolved.external_identity_id, 100);
    let reason: String = tx
        .query_one(
            "SELECT reason FROM public.comicvine_mapping_conflicts \
                 WHERE scope = 'issue' AND resolution = 'unresolved'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(reason, "runtime_conflicting_confirmation");
    tx.commit().await.unwrap();
}

#[tokio::test]
async fn series_alias_uses_comicvine_start_year_and_nested_publisher() {
    let (state, _guard) = state().await;
    let mut conn = db::checkout(&state).await.unwrap();
    conn.batch_execute(
            "INSERT INTO users (id, username, created_at) VALUES (1, 'owner', now()); \
             INSERT INTO external_identities \
                (id, provider, entity_type, external_id, metadata_json, created_at, updated_at) \
             VALUES (100, 'comicvine', 'series', '9', \
                     '{\"name\":\"Saga\",\"start_year\":2012,\"publisher\":{\"name\":\"Image\"}}'::json, now(), now()); \
             INSERT INTO threads \
                (id, user_id, title, issues_remaining, queue_position, status, created_at, is_test, is_blocked) \
             VALUES (10, 1, 'Saga', 1, 1, 'active', now(), false, false); \
             INSERT INTO thread_external_series_mappings \
                (id, thread_id, external_identity_id, status, evidence_source, created_at, updated_at) \
             VALUES (30, 10, 100, 'confirmed', 'owner', now(), now());",
        )
        .await
        .unwrap();
    let tx = conn.transaction().await.unwrap();
    register_series(&tx, 1, 9, 100, "Saga").await.unwrap();
    let alias = alias_key(Scope::Series, "Saga", Some("2012"), Some("Image"), None);
    let resolved = resolve_by_alias(&tx, Scope::Series, &alias)
        .await
        .unwrap()
        .expect("real provider metadata shape must mint the alias");
    assert_eq!(resolved.external_identity_id, 100);
    tx.commit().await.unwrap();
}

#[tokio::test]
async fn issue_alias_falls_back_to_the_confirmed_series_metadata() {
    let (state, _guard) = state().await;
    let mut conn = db::checkout(&state).await.unwrap();
    conn.batch_execute(
            "INSERT INTO users (id, username, created_at) VALUES (1, 'owner', now()); \
             INSERT INTO external_identities \
                (id, provider, entity_type, external_id, metadata_json, created_at, updated_at) \
             VALUES (100, 'comicvine', 'series', '9', \
                     '{\"name\":\"Saga\",\"start_year\":2012,\"publisher\":{\"name\":\"Image\"}}'::json, now(), now()), \
                    (101, 'comicvine', 'issue', '2001', '{}'::json, now(), now()); \
             INSERT INTO threads \
                (id, user_id, title, issues_remaining, queue_position, status, created_at, is_test, is_blocked) \
             VALUES (10, 1, 'Saga', 1, 1, 'active', now(), false, false); \
             INSERT INTO issues (id, thread_id, issue_number, position, status, created_at) \
             VALUES (20, 10, '1', 1, 'unread', now()); \
             INSERT INTO thread_external_series_mappings \
                (id, thread_id, external_identity_id, status, evidence_source, created_at, updated_at) \
             VALUES (30, 10, 100, 'confirmed', 'owner', now(), now());",
        )
        .await
        .unwrap();
    let tx = conn.transaction().await.unwrap();
    register_issue(&tx, 1, 20, "2001", 101, "owner")
        .await
        .unwrap();
    let alias = alias_key(Scope::Issue, "Saga", Some("2012"), Some("Image"), Some("1"));
    let resolved = resolve_by_alias(&tx, Scope::Issue, &alias)
        .await
        .unwrap()
        .expect("series edition coordinates must cover a bare issue payload");
    assert_eq!(resolved.external_identity_id, 101);
    tx.commit().await.unwrap();
}

#[tokio::test]
async fn global_series_mapping_does_not_expose_another_readers_import_status() {
    let (state, _guard) = state().await;
    let mut conn = db::checkout(&state).await.unwrap();
    conn.batch_execute(
            "INSERT INTO users (id, username, created_at) VALUES (1, 'owner', now()), (2, 'reader', now()); \
             INSERT INTO external_identities \
                (id, provider, entity_type, external_id, external_url, metadata_json, created_at, updated_at) \
             VALUES (100, 'comicvine', 'series', '9', \
                     'https://comicvine.gamespot.com/volume/4050-9/', '{}'::json, now(), now()); \
             INSERT INTO threads \
                (id, user_id, title, issues_remaining, queue_position, status, created_at, is_test, is_blocked, total_issues) \
             VALUES (10, 1, 'Saga', 1, 1, 'active', now(), false, false, 12); \
             INSERT INTO thread_external_series_mappings \
                (id, thread_id, external_identity_id, status, evidence_source, created_at, updated_at) \
             VALUES (30, 10, 100, 'confirmed', 'owner', now(), now());",
        )
        .await
        .unwrap();
    let tx = conn.transaction().await.unwrap();
    register_series(&tx, 1, 9, 100, "Saga").await.unwrap();
    let owner = tx
        .query_opt(
            comicpile_roll_service::comicvine_resolution::STATUS_SQL,
            &[&1_i32, &"9"],
        )
        .await
        .unwrap()
        .is_some();
    let reader = tx
        .query_opt(
            comicpile_roll_service::comicvine_resolution::STATUS_SQL,
            &[&2_i32, &"9"],
        )
        .await
        .unwrap()
        .is_some();
    assert!(owner);
    assert!(
        !reader,
        "imported status stays personal after mapping goes global"
    );
    tx.commit().await.unwrap();
}
