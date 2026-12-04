#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Two-reader reuse and owner-scoped status regressions for the global
//! ComicVine mapping layer (#6201). Requires `RUST_ROLL_TEST_DATABASE_URL`.

use comicpile_roll_service::{
    comicvine_global_mappings::{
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
    register_series(&tx, 1, 9, 100, "Saga", Some("2012"), Some("Image"))
        .await
        .unwrap();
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

#[tokio::test]
async fn multiple_other_user_confirmations_stay_unresolved_and_unminted() {
    let (state, _guard) = state().await;
    let mut conn = db::checkout(&state).await.unwrap();
    conn.batch_execute(
            "INSERT INTO users (id, username, created_at) VALUES \
                (1, 'owner', now()), (2, 'reader_a', now()), (3, 'reader_b', now()); \
             INSERT INTO external_identities \
                (id, provider, entity_type, external_id, metadata_json, created_at, updated_at) \
             VALUES (100, 'comicvine', 'issue', '2001', '{\"volume_year\":\"2011\",\"publisher\":\"DC\"}'::json, now(), now()), \
                    (101, 'comicvine', 'issue', '2002', '{\"volume_year\":\"2011\",\"publisher\":\"DC\"}'::json, now(), now()); \
             INSERT INTO threads \
                (id, user_id, title, issues_remaining, queue_position, status, created_at, is_test, is_blocked) \
             VALUES (10, 2, 'Batman', 1, 1, 'active', now(), false, false), \
                    (11, 3, 'Batman', 1, 2, 'active', now(), false, false); \
             INSERT INTO issues (id, thread_id, issue_number, position, status, created_at) \
             VALUES (20, 10, '1', 1, 'unread', now()), (21, 11, '1', 1, 'unread', now()); \
             INSERT INTO issue_external_identity_mappings \
                (id, issue_id, external_identity_id, status, evidence_source, evidence_json, created_at, updated_at) \
             VALUES (30, 20, 100, 'confirmed', 'reader_a', '{}'::json, now(), now()), \
                    (31, 21, 101, 'confirmed', 'reader_b', '{}'::json, now(), now());",
        )
        .await
        .unwrap();
    conn.execute("SELECT public.refresh_comicvine_global_mappings()", &[])
        .await
        .unwrap();
    let tx = conn.transaction().await.unwrap();
    let conflict = tx
        .query_one(
            "SELECT resolution, resolved_canonical_key FROM comicvine_mapping_conflicts \
             WHERE scope = 'issue' AND reason = 'conflicting_confirmations'",
            &[],
        )
        .await
        .unwrap();
    let resolution: String = conflict.get(0);
    let chosen: Option<String> = conflict.get(1);
    assert_eq!(resolution, "unresolved", "no chosen key means unresolved");
    assert!(chosen.is_none());
    let alias = alias_key(Scope::Issue, "Batman", Some("2011"), Some("DC"), Some("1"));
    assert!(resolve_by_alias(&tx, Scope::Issue, &alias)
        .await
        .unwrap()
        .is_none());
    tx.commit().await.unwrap();
}

#[tokio::test]
async fn a_later_user1_confirmation_converges_on_rerun() {
    let (state, _guard) = state().await;
    let mut conn = db::checkout(&state).await.unwrap();
    conn.batch_execute(
            "INSERT INTO users (id, username, created_at) VALUES \
                (1, 'owner', now()), (2, 'reader', now()); \
             INSERT INTO external_identities \
                (id, provider, entity_type, external_id, metadata_json, created_at, updated_at) \
             VALUES (100, 'comicvine', 'issue', '2001', '{\"volume_year\":\"2011\",\"publisher\":\"DC\"}'::json, now(), now()), \
                    (101, 'comicvine', 'issue', '2002', '{\"volume_year\":\"2011\",\"publisher\":\"DC\"}'::json, now(), now()); \
             INSERT INTO threads \
                (id, user_id, title, issues_remaining, queue_position, status, created_at, is_test, is_blocked) \
             VALUES (10, 2, 'Batman', 1, 1, 'active', now(), false, false), \
                    (11, 1, 'Batman', 1, 2, 'active', now(), false, false); \
             INSERT INTO issues (id, thread_id, issue_number, position, status, created_at) \
             VALUES (20, 10, '1', 1, 'unread', now()), (21, 11, '1', 1, 'unread', now()); \
             INSERT INTO issue_external_identity_mappings \
                (id, issue_id, external_identity_id, status, evidence_source, evidence_json, created_at, updated_at) \
             VALUES (30, 20, 101, 'confirmed', 'reader', '{}'::json, now(), now()), \
                    (31, 21, 100, 'candidate', 'owner', '{}'::json, now(), now());",
        )
        .await
        .unwrap();
    conn.execute("SELECT public.refresh_comicvine_global_mappings()", &[])
        .await
        .unwrap();
    conn.execute(
        "UPDATE issue_external_identity_mappings SET status = 'confirmed' WHERE id = 31",
        &[],
    )
    .await
    .unwrap();
    conn.execute("SELECT public.refresh_comicvine_global_mappings()", &[])
        .await
        .unwrap();
    let tx = conn.transaction().await.unwrap();
    let alias = alias_key(Scope::Issue, "Batman", Some("2011"), Some("DC"), Some("1"));
    let resolved = resolve_by_alias(&tx, Scope::Issue, &alias)
        .await
        .unwrap()
        .expect("rerun converges to the user-1 identity");
    assert_eq!(resolved.external_identity_id, 100);
    assert_eq!(resolved.authority, "owner_user_1");
    let resolution: String = tx
        .query_one(
            "SELECT resolution FROM comicvine_mapping_conflicts \
             WHERE scope = 'issue' AND reason = 'conflicting_confirmations'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(resolution, "user_1_authoritative");
    tx.commit().await.unwrap();
}

#[tokio::test]
async fn series_aliases_are_edition_aware_and_conflicts_are_retained() {
    let (state, _guard) = state().await;
    let mut conn = db::checkout(&state).await.unwrap();
    conn.batch_execute(
            "INSERT INTO users (id, username, created_at) VALUES (1, 'owner', now()), (2, 'reader', now()); \
             INSERT INTO external_identities \
                (id, provider, entity_type, external_id, metadata_json, created_at, updated_at) \
             VALUES (100, 'comicvine', 'series', '9', '{\"volume_year\":\"2011\",\"publisher\":\"DC\"}'::json, now(), now()), \
                    (101, 'comicvine', 'series', '10', '{\"volume_year\":\"2011\",\"publisher\":\"DC\"}'::json, now(), now());",
        )
        .await
        .unwrap();
    {
        let tx = conn.transaction().await.unwrap();
        register_series(&tx, 1, 9, 100, "Batman", Some("2011"), Some("DC"))
            .await
            .unwrap();
        register_series(&tx, 2, 10, 101, "Batman", Some("2011"), Some("DC"))
            .await
            .unwrap();
        let alias = alias_key(Scope::Series, "Batman", Some("2011"), Some("DC"), None);
        let resolved = resolve_by_alias(&tx, Scope::Series, &alias)
            .await
            .unwrap()
            .expect("first edition stays effective");
        assert_eq!(resolved.external_identity_id, 100);
        let conflicts: i64 = tx
            .query_one(
                "SELECT count(*) FROM comicvine_mapping_conflicts \
                 WHERE scope = 'series' AND reason = 'runtime_conflicting_confirmation' \
                   AND resolution = 'unresolved'",
                &[],
            )
            .await
            .unwrap()
            .get(0);
        assert_eq!(conflicts, 1, "competing evidence is retained, not dropped");
        tx.commit().await.unwrap();
    }
    // Without edition metadata no alias is minted, so two volumes sharing a
    // title cannot collapse onto a single identity.
    let tx = conn.transaction().await.unwrap();
    register_series(&tx, 1, 9, 100, "Untitled", None, None)
        .await
        .unwrap();
    let empty = alias_key(Scope::Series, "Untitled", None, None, None);
    assert!(resolve_by_alias(&tx, Scope::Series, &empty)
        .await
        .unwrap()
        .is_none());
    tx.commit().await.unwrap();
}
