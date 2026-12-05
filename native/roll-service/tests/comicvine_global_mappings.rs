#![allow(clippy::unwrap_used, clippy::expect_used)]
//! DB-backed migration and authority regressions for the global ComicVine
//! mapping layer (#6201). Requires `RUST_ROLL_TEST_DATABASE_URL`.

use comicpile_roll_service::{
    comicvine_global_mappings::{
        alias_key, apply_trusted_global_correction, canonical_key, ensure_alias,
        ensure_for_identity, resolve_by_alias, resolve_by_identity, GlobalMapping, Scope,
    },
    db, test_support, AppState,
};
use deadpool_postgres::Object;

#[test]
fn canonical_keys_are_edition_aware_and_scope_separated() {
    assert_eq!(
        canonical_key(Scope::Series, "4050-7"),
        "comicvine:series:4050-7"
    );
    assert_eq!(
        canonical_key(Scope::Issue, "4000-9"),
        "comicvine:issue:4000-9"
    );
    assert_ne!(
        canonical_key(Scope::Series, "7"),
        canonical_key(Scope::Issue, "7")
    );
}

#[test]
fn alias_keys_keep_editions_and_issue_variants_distinct() {
    let base = alias_key(Scope::Series, " Batman ", Some("2011"), Some("DC"), None);
    let other_volume = alias_key(Scope::Series, "Batman", Some("1940"), Some("DC"), None);
    let issue = alias_key(
        Scope::Issue,
        "Batman",
        Some("2011"),
        Some("DC"),
        Some(" 1 "),
    );
    let annual = alias_key(
        Scope::Issue,
        "Batman",
        Some("2011"),
        Some("DC"),
        Some("1 Annual"),
    );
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
    assert_ne!(
        no_volume,
        alias_key(Scope::Series, "Batman", Some("2011"), None, None)
    );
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

/// Exact derived-state snapshot: every authoritative field and all evidence,
/// excluding only generated ids and timestamps. Aggregate counts alone cannot
/// detect a stale authority or a remapped alias (#6201 review F5).
async fn global_snapshot(conn: &Object) -> serde_json::Value {
    conn.query_one(
        "SELECT jsonb_build_object( \
            'mappings', (SELECT jsonb_agg(to_jsonb(m) - 'id' - 'created_at' - 'updated_at' \
                          ORDER BY m.canonical_key) FROM public.comicvine_global_mappings m), \
            'aliases', (SELECT jsonb_agg(to_jsonb(a) - 'id' - 'created_at' - 'updated_at' \
                         ORDER BY a.alias_key) FROM public.comicvine_canonical_aliases a), \
            'conflicts', (SELECT jsonb_agg(to_jsonb(c) - 'id' - 'created_at' - 'updated_at' \
                           ORDER BY c.alias_key, c.reason) FROM public.comicvine_mapping_conflicts c))",
        &[],
    )
    .await
    .unwrap()
    .get(0)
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
    let before = global_snapshot(&conn).await;
    conn.execute("SELECT public.refresh_comicvine_global_mappings()", &[])
        .await
        .unwrap();
    let after = global_snapshot(&conn).await;
    assert_eq!(
        before, after,
        "repeatable backfill must converge on exact canonical keys, authority and evidence"
    );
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
async fn agreeing_confirmations_share_one_alias_without_a_conflict() {
    let (state, _guard) = state().await;
    let mut conn = db::checkout(&state).await.unwrap();
    conn.batch_execute(
            "INSERT INTO users (id, username, created_at) VALUES \
                (1, 'owner', now()), (2, 'reader', now()); \
             INSERT INTO external_identities \
                (id, provider, entity_type, external_id, metadata_json, created_at, updated_at) \
             VALUES (100, 'comicvine', 'issue', '2001', '{\"volume_year\":\"2011\",\"publisher\":\"DC\"}'::json, now(), now()); \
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
                (30, 20, 100, 'confirmed', 'reader', '{}'::json, now(), now()), \
                (31, 21, 100, 'confirmed', 'owner', '{}'::json, now(), now());",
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
        .expect("agreeing confirmations share an alias");
    assert_eq!(resolved.external_identity_id, 100);
    assert_eq!(resolved.authority, "owner_user_1");
    let conflicts: i64 = tx
        .query_one(
            "SELECT count(*) FROM public.comicvine_mapping_conflicts",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(conflicts, 0, "agreement must not create conflict evidence");
    let mappings: i64 = tx
        .query_one(
            "SELECT count(*) FROM public.comicvine_global_mappings \
                 WHERE scope = 'issue'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(mappings, 1, "one canonical identity for both readers");
    tx.commit().await.unwrap();
}

#[tokio::test]
async fn missing_edition_coordinates_never_mint_a_title_only_alias() {
    let (state, _guard) = state().await;
    let mut conn = db::checkout(&state).await.unwrap();
    conn.batch_execute(
            "INSERT INTO users (id, username, created_at) VALUES (1, 'owner', now()); \
             INSERT INTO external_identities \
                (id, provider, entity_type, external_id, metadata_json, created_at, updated_at) \
             VALUES (100, 'comicvine', 'issue', '2001', '{}'::json, now(), now()); \
             INSERT INTO threads \
                (id, user_id, title, issues_remaining, queue_position, status, created_at, is_test, is_blocked) \
             VALUES (11, 1, 'Batman', 1, 1, 'active', now(), false, false); \
             INSERT INTO issues (id, thread_id, issue_number, position, status, created_at) \
             VALUES (21, 11, '1', 1, 'read', now()); \
             INSERT INTO issue_external_identity_mappings \
                (id, issue_id, external_identity_id, status, evidence_source, evidence_json, created_at, updated_at) \
             VALUES (31, 21, 100, 'confirmed', 'owner', '{}'::json, now(), now());",
        )
        .await
        .unwrap();
    conn.execute("SELECT public.refresh_comicvine_global_mappings()", &[])
        .await
        .unwrap();
    let tx = conn.transaction().await.unwrap();
    assert!(
        resolve_by_alias(&tx, Scope::Issue, &batman_alias())
            .await
            .unwrap()
            .is_none(),
        "a title and issue number alone must never merge editions"
    );
    let canonical = resolve_by_identity(&tx, Scope::Issue, "2001")
        .await
        .unwrap()
        .expect("the provider-native identity still exists");
    assert_eq!(canonical.external_identity_id, 100);
    let aliases: i64 = tx
        .query_one(
            "SELECT count(*) FROM public.comicvine_canonical_aliases \
                 WHERE scope = 'issue'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(aliases, 0);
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
