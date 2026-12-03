#![allow(clippy::unwrap_used, clippy::expect_used)]
//! DB-backed migration and authority regressions for the global ComicVine
//! mapping layer (#6201). Requires `RUST_ROLL_TEST_DATABASE_URL`.

use comicpile_roll_service::{
    comicvine_global_mappings::{
        alias_key, apply_trusted_global_correction, canonical_key, ensure_alias,
        ensure_for_identity, register_issue, register_series, resolve_by_alias, GlobalMapping,
        Scope,
    },
    db, test_support, AppState,
};
use deadpool_postgres::Object;

#[test]
    fn canonical_keys_are_edition_aware_and_scope_separated() {
        assert_eq!(canonical_key(Scope::Series, "4050-7"), "comicvine:series:4050-7");
        assert_eq!(canonical_key(Scope::Issue, "4000-9"), "comicvine:issue:4000-9");
        assert_ne!(
            canonical_key(Scope::Series, "7"),
            canonical_key(Scope::Issue, "7")
        );
    }

    #[test]
    fn alias_keys_keep_editions_and_issue_variants_distinct() {
        let base = alias_key(Scope::Series, " Batman ", Some("2011"), Some("DC"), None);
        let other_volume = alias_key(Scope::Series, "Batman", Some("1940"), Some("DC"), None);
        let issue = alias_key(Scope::Issue, "Batman", Some("2011"), Some("DC"), Some(" 1 "));
        let annual = alias_key(Scope::Issue, "Batman", Some("2011"), Some("DC"), Some("1 Annual"));
        assert_eq!(base, "batman|v=2011|p=dc");
        assert_ne!(base, other_volume);
        assert_ne!(issue, annual);
        assert!(issue.ends_with("|i=1"));
    }

    #[test]
    fn alias_key_never_merges_on_title_or_number_alone() {
        // Missing edition metadata is represented explicitly; two comics with
        // the same title but different volumes still need a confirmed decision,
        // and that decision is what creates an alias. A bare title key without
        // volume information cannot be minted by an ordinary confirmation.
        let no_volume = alias_key(Scope::Series, "Batman", None, None, None);
        assert_eq!(no_volume, "batman|v=|p=");
        assert_ne!(no_volume, alias_key(Scope::Series, "Batman", Some("2011"), None, None));
    }

    #[test]
    fn global_mapping_has_no_user_field() {
        // Compile-time shape guard: the shared authority cannot carry an owner.
        let mapping = GlobalMapping {
            canonical_key: "comicvine:issue:1".to_owned(),
            external_identity_id: 1,
            status: "confirmed".to_owned(),
            authority: "owner_user_1".to_owned(),
        };
        assert_eq!(mapping.authority, "owner_user_1");
    }

    // -----------------------------------------------------------------------
    // Database-backed migration and authority regressions (#6201).
    // -----------------------------------------------------------------------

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

    fn batman_alias() -> String {
        alias_key(Scope::Issue, "Batman", Some("2011"), Some("DC"), Some("1"))
    }

    /// Two users, two confirmed ComicVine ids for the same edition-aware local
    /// reference. User 2 is inserted first: precedence must not depend on
    /// insertion order.
    async fn seed_conflict(conn: &Object) {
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
                (10, 2, 'Batman', 1, 1, 'active', now(), false, false), \
                (11, 1, 'Batman', 1, 1, 'active', now(), false, false); \
             INSERT INTO issues (id, thread_id, issue_number, position, status, created_at) \
             VALUES (20, 10, '1', 1, 'unread', now()), (21, 11, '1', 1, 'read', now()); \
             INSERT INTO issue_external_identity_mappings \
                (id, issue_id, external_identity_id, status, evidence_source, evidence_json, created_at, updated_at) \
             VALUES \
                (30, 20, 101, 'confirmed', 'reader', '{}'::json, now(), now()), \
                (31, 21, 100, 'confirmed', 'owner', '{}'::json, now(), now());",
        )
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn migration_user1_precedence_wins_regardless_of_insertion_order() {
        let (state, _guard) = state().await;
        let mut conn = db::checkout(&state).await.unwrap();
        seed_conflict(&conn).await;
        conn.execute("SELECT public.refresh_comicvine_global_mappings()", &[])
            .await
            .unwrap();

        let tx = conn.transaction().await.unwrap();
        let resolved = resolve_by_alias(&tx, Scope::Issue, &batman_alias())
            .await
            .unwrap()
            .expect("alias resolved");
        assert_eq!(resolved.canonical_key, canonical_key(Scope::Issue, "2001"));
        assert_eq!(resolved.external_identity_id, 100);
        assert_eq!(resolved.authority, "owner_user_1");

        let conflict: serde_json::Value = tx
            .query_one(
                "SELECT evidence_json FROM public.comicvine_mapping_conflicts \
                 WHERE scope = 'issue' AND resolution = 'user_1_authoritative'",
                &[],
            )
            .await
            .unwrap()
            .get(0);
        let evidence = conflict["evidence"].to_string();
        assert!(evidence.contains("2001") && evidence.contains("2002"));
        assert_eq!(conflict["user1_confirmed_ids"], 1);
        assert_eq!(conflict["confirmed_ids"], 2);

        // Personal reading state and local ids are unchanged by the migration.
        let states: Vec<String> = tx
            .query(
                "SELECT status FROM issues WHERE id IN (20, 21) ORDER BY id",
                &[],
            )
            .await
            .unwrap()
            .iter()
            .map(|row| row.get(0))
            .collect();
        assert_eq!(states, vec!["unread", "read"]);
        tx.commit().await.unwrap();
    }

    #[tokio::test]
    async fn migration_backfill_is_idempotent() {
        let (state, _guard) = state().await;
        let conn = db::checkout(&state).await.unwrap();
        seed_conflict(&conn).await;
        conn.execute("SELECT public.refresh_comicvine_global_mappings()", &[])
            .await
            .unwrap();
        let before: i64 = conn
            .query_one(
                "SELECT (SELECT count(*) FROM public.comicvine_global_mappings) + \
                        (SELECT count(*) FROM public.comicvine_canonical_aliases) + \
                        (SELECT count(*) FROM public.comicvine_mapping_conflicts)",
                &[],
            )
            .await
            .unwrap()
            .get(0);
        conn.execute("SELECT public.refresh_comicvine_global_mappings()", &[])
            .await
            .unwrap();
        let after: i64 = conn
            .query_one(
                "SELECT (SELECT count(*) FROM public.comicvine_global_mappings) + \
                        (SELECT count(*) FROM public.comicvine_canonical_aliases) + \
                        (SELECT count(*) FROM public.comicvine_mapping_conflicts)",
                &[],
            )
            .await
            .unwrap()
            .get(0);
        assert_eq!(before, after);
    }

    #[tokio::test]
    async fn nonconfirmed_user1_evidence_never_displaces_a_confirmed_mapping() {
        let (state, _guard) = state().await;
        let mut conn = db::checkout(&state).await.unwrap();
        conn.batch_execute(
            "INSERT INTO users (id, username, created_at) VALUES (1, 'owner', now()), (2, 'reader', now()); \
             INSERT INTO external_identities \
                (id, provider, entity_type, external_id, metadata_json, created_at, updated_at) \
             VALUES (100, 'comicvine', 'issue', '2001', '{\"volume_year\":\"2011\",\"publisher\":\"DC\"}'::json, now(), now()), \
                    (101, 'comicvine', 'issue', '2002', '{\"volume_year\":\"2011\",\"publisher\":\"DC\"}'::json, now(), now()); \
             INSERT INTO threads \
                (id, user_id, title, issues_remaining, queue_position, status, created_at, is_test, is_blocked) \
             VALUES (10, 2, 'Batman', 1, 1, 'active', now(), false, false), \
                    (11, 1, 'Batman', 1, 1, 'active', now(), false, false); \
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
        let tx = conn.transaction().await.unwrap();
        let resolved = resolve_by_alias(&tx, Scope::Issue, &batman_alias())
            .await
            .unwrap()
            .expect("confirmed alias exists");
        assert_eq!(resolved.external_identity_id, 101);
        let conflicts: i64 = tx
            .query_one(
                "SELECT count(*) FROM public.comicvine_mapping_conflicts WHERE resolution = 'user_1_authoritative'",
                &[],
            )
            .await
            .unwrap()
            .get(0);
        assert_eq!(conflicts, 0);
        tx.commit().await.unwrap();
    }

    #[tokio::test]
    async fn no_user1_mapping_preserves_other_user_confirmation() {
        let (state, _guard) = state().await;
        let mut conn = db::checkout(&state).await.unwrap();
        conn.batch_execute(
            "INSERT INTO users (id, username, created_at) VALUES (1, 'owner', now()), (2, 'reader', now()); \
             INSERT INTO external_identities \
                (id, provider, entity_type, external_id, metadata_json, created_at, updated_at) \
             VALUES (101, 'comicvine', 'issue', '2002', '{\"volume_year\":\"2011\",\"publisher\":\"DC\"}'::json, now(), now()); \
             INSERT INTO threads \
                (id, user_id, title, issues_remaining, queue_position, status, created_at, is_test, is_blocked) \
             VALUES (10, 2, 'Batman', 1, 1, 'active', now(), false, false); \
             INSERT INTO issues (id, thread_id, issue_number, position, status, created_at) \
             VALUES (20, 10, '1', 1, 'unread', now()); \
             INSERT INTO issue_external_identity_mappings \
                (id, issue_id, external_identity_id, status, evidence_source, evidence_json, created_at, updated_at) \
             VALUES (30, 20, 101, 'confirmed', 'reader', '{}'::json, now(), now());",
        )
        .await
        .unwrap();
        conn.execute("SELECT public.refresh_comicvine_global_mappings()", &[])
            .await
            .unwrap();
        let tx = conn.transaction().await.unwrap();
        let resolved = resolve_by_alias(&tx, Scope::Issue, &batman_alias())
            .await
            .unwrap()
            .expect("other reader confirmation is global");
        assert_eq!(resolved.external_identity_id, 101);
        assert_eq!(resolved.authority, "user_confirmed");
        tx.commit().await.unwrap();
    }

    #[tokio::test]
    async fn conflicting_user1_evidence_stays_unresolved_without_silent_merge() {
        let (state, _guard) = state().await;
        let mut conn = db::checkout(&state).await.unwrap();
        conn.batch_execute(
            "INSERT INTO users (id, username, created_at) VALUES (1, 'owner', now()); \
             INSERT INTO external_identities \
                (id, provider, entity_type, external_id, metadata_json, created_at, updated_at) \
             VALUES (100, 'comicvine', 'issue', '2001', '{\"volume_year\":\"2011\",\"publisher\":\"DC\"}'::json, now(), now()), \
                    (101, 'comicvine', 'issue', '2002', '{\"volume_year\":\"2011\",\"publisher\":\"DC\"}'::json, now(), now()); \
             INSERT INTO threads \
                (id, user_id, title, issues_remaining, queue_position, status, created_at, is_test, is_blocked) \
             VALUES (10, 1, 'Batman', 1, 1, 'active', now(), false, false), \
                    (11, 1, 'Batman', 1, 2, 'active', now(), false, false); \
             INSERT INTO issues (id, thread_id, issue_number, position, status, created_at) \
             VALUES (20, 10, '1', 1, 'unread', now()), (21, 11, '1', 1, 'read', now()); \
             INSERT INTO issue_external_identity_mappings \
                (id, issue_id, external_identity_id, status, evidence_source, evidence_json, created_at, updated_at) \
             VALUES (30, 20, 100, 'confirmed', 'owner', '{}'::json, now(), now()), \
                    (31, 21, 101, 'confirmed', 'owner', '{}'::json, now(), now());",
        )
        .await
        .unwrap();
        conn.execute("SELECT public.refresh_comicvine_global_mappings()", &[])
            .await
            .unwrap();
        let tx = conn.transaction().await.unwrap();
        assert!(resolve_by_alias(&tx, Scope::Issue, &batman_alias())
            .await
            .unwrap()
            .is_none());
        let reason: String = tx
            .query_one(
                "SELECT reason FROM public.comicvine_mapping_conflicts \
                 WHERE scope = 'issue' AND resolution = 'unresolved'",
                &[],
            )
            .await
            .unwrap()
            .get(0);
        assert_eq!(reason, "user1_conflicting_confirmed");
        tx.commit().await.unwrap();
    }

    #[tokio::test]
    async fn distinct_editions_and_variants_stay_distinct() {
        let (state, _guard) = state().await;
        let mut conn = db::checkout(&state).await.unwrap();
        conn.batch_execute(
            "INSERT INTO users (id, username, created_at) VALUES (1, 'owner', now()); \
             INSERT INTO external_identities \
                (id, provider, entity_type, external_id, metadata_json, created_at, updated_at) \
             VALUES (100, 'comicvine', 'issue', '2001', '{\"volume_year\":\"2011\"}'::json, now(), now()), \
                    (101, 'comicvine', 'issue', '2002', '{\"volume_year\":\"1940\"}'::json, now(), now()); \
             INSERT INTO threads \
                (id, user_id, title, issues_remaining, queue_position, status, created_at, is_test, is_blocked) \
             VALUES (10, 1, 'Batman', 2, 1, 'active', now(), false, false); \
             INSERT INTO issues (id, thread_id, issue_number, position, status, created_at) \
             VALUES (20, 10, '1', 1, 'unread', now()), (21, 10, 'Annual 1', 2, 'unread', now()); \
             INSERT INTO issue_external_identity_mappings \
                (id, issue_id, external_identity_id, status, evidence_source, evidence_json, created_at, updated_at) \
             VALUES (30, 20, 100, 'confirmed', 'owner', '{}'::json, now(), now()), \
                    (31, 21, 101, 'confirmed', 'owner', '{}'::json, now(), now());",
        )
        .await
        .unwrap();
        let tx = conn.transaction().await.unwrap();
        // Fresh global writes key on provider-native ids and edition-aware
        // aliases; they never merge on title or issue number alone.
        let first = ensure_for_identity(
            &tx,
            Scope::Issue,
            "2001",
            100,
            "owner_user_1",
            serde_json::json!({"test": 1}),
        )
        .await
        .unwrap();
        let second = ensure_for_identity(
            &tx,
            Scope::Issue,
            "2002",
            101,
            "owner_user_1",
            serde_json::json!({"test": 2}),
        )
        .await
        .unwrap();
        assert_ne!(first.canonical_key, second.canonical_key);
        let annual = alias_key(Scope::Issue, "Batman", Some("2011"), None, Some("Annual 1"));
        let regular = alias_key(Scope::Issue, "Batman", Some("2011"), None, Some("1"));
        assert_ne!(annual, regular);
        ensure_alias(
            &tx,
            Scope::Issue,
            &annual,
            &second,
            serde_json::json!({"variant": true}),
        )
        .await
        .unwrap();
        assert_eq!(
            resolve_by_alias(&tx, Scope::Issue, &annual)
                .await
                .unwrap()
                .unwrap()
                .external_identity_id,
            101
        );
        assert!(resolve_by_alias(&tx, Scope::Issue, &regular)
            .await
            .unwrap()
            .is_none());
        tx.commit().await.unwrap();
    }

    #[tokio::test]
    async fn ordinary_confirmation_cannot_downgrade_global_authority() {
        let (state, _guard) = state().await;
        let mut conn = db::checkout(&state).await.unwrap();
        seed_conflict(&conn).await;
        conn.execute("SELECT public.refresh_comicvine_global_mappings()", &[])
            .await
            .unwrap();
        let tx = conn.transaction().await.unwrap();
        let mapping = ensure_for_identity(
            &tx,
            Scope::Issue,
            "2001",
            100,
            "user_confirmed",
            serde_json::json!({"reader": 2}),
        )
        .await
        .unwrap();
        assert_eq!(mapping.authority, "owner_user_1");
        apply_trusted_global_correction(&tx, 100, "name", "Batman (2011) #1", 1)
            .await
            .unwrap();
        let canonical_value: String = tx
            .query_one(
                "SELECT canonical_value FROM public.comicvine_global_corrections \
                 WHERE external_identity_id = 100 AND field_name = 'name'",
                &[],
            )
            .await
            .unwrap()
            .get(0);
        assert_eq!(canonical_value, "Batman (2011) #1");
        tx.commit().await.unwrap();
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
             INSERT INTO issues (id, thread_id, issue_number, position, status, created_at, rating) \
             VALUES (20, 10, '1', 1, 'read', now(), 5), (21, 11, '1', 1, 'unread', now(), NULL); \
             INSERT INTO issue_external_identity_mappings \
                (id, issue_id, external_identity_id, status, evidence_source, evidence_json, created_at, updated_at) \
             VALUES (30, 20, 100, 'confirmed', 'owner', '{}'::json, now(), now()), \
                    (31, 21, 100, 'confirmed', 'reader', '{}'::json, now(), now());",
        )
        .await
        .unwrap();
        {
            let tx = conn.transaction().await.unwrap();
            register_issue(&tx, 1, 20, "2001", 100, "owner").await.unwrap();
            register_issue(&tx, 2, 21, "2001", 100, "reader").await.unwrap();
            tx.commit().await.unwrap();
        }
        let tx = conn.transaction().await.unwrap();
        let resolved = resolve_by_alias(&tx, Scope::Issue, &batman_alias())
            .await
            .unwrap()
            .expect("shared alias");
        assert_eq!(resolved.external_identity_id, 100);
        assert_eq!(resolved.authority, "owner_user_1");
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
        assert_eq!((owner_issue, reader_issue), (1, 0), "personal rows stay isolated");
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
             VALUES (100, 'comicvine', 'series', '4050-9', \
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
        register_series(&tx, 9, 100, "Saga").await.unwrap();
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
        assert!(!reader, "imported status stays personal after mapping goes global");
        tx.commit().await.unwrap();
    }
