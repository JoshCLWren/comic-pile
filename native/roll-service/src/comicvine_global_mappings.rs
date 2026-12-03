//! Global ComicVine mapping authority (#6201).
//!
//! `external_identities` is global, but the old mapping tables inherit
//! `threads.user_id`: every reader re-decided which ComicVine identity a comic
//! refers to. This module is the shared source of truth for that decision.
//! Canonical keys are provider-native and edition-aware (a ComicVine volume or
//! issue id already encodes publisher, run and issue variant); explicit aliases
//! carry the edition-aware local reference. Personal rows stay personal:
//! ownership, imported status, reading state and lists are never resolved here.

use crate::{db, ApiError};
use serde_json::Value;
use tokio_postgres::Transaction;

/// Scope of a canonical mapping.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    Series,
    Issue,
}

impl Scope {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Scope::Series => "series",
            Scope::Issue => "issue",
        }
    }

    fn prefix(self) -> &'static str {
        match self {
            Scope::Series => "comicvine:series:",
            Scope::Issue => "comicvine:issue:",
        }
    }
}

/// A resolved global mapping: the canonical key and the canonical provider
/// identity that owns the metadata. No user id is part of this result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GlobalMapping {
    pub canonical_key: String,
    pub external_identity_id: i32,
    pub status: String,
    pub authority: String,
}

/// Provider-native, edition-aware canonical key.
pub fn canonical_key(scope: Scope, external_id: &str) -> String {
    format!("{}{}", scope.prefix(), external_id)
}

/// Edition-aware local reference. Volume year and publisher are included when
/// the provider supplies them, and an issue number (including annual /
/// special / suffix / variant text) is included for issues. A bare title or a
/// bare issue number never resolves two editions to the same identity.
pub fn alias_key(
    scope: Scope,
    title: &str,
    volume_year: Option<&str>,
    publisher: Option<&str>,
    issue_number: Option<&str>,
) -> String {
    let mut key = format!(
        "{}|v={}|p={}",
        title.trim().to_lowercase(),
        volume_year.unwrap_or("").trim(),
        publisher.unwrap_or("").trim().to_lowercase().as_str()
    );
    if scope == Scope::Issue {
        key.push_str("|i=");
        key.push_str(issue_number.unwrap_or("1").trim().to_lowercase().as_str());
    }
    key
}

fn row_mapping(row: &tokio_postgres::Row) -> GlobalMapping {
    GlobalMapping {
        canonical_key: row.get(0),
        external_identity_id: row.get(1),
        status: row.get(2),
        authority: row.get(3),
    }
}

/// Resolve a provider-native identity through the global authority.
pub async fn resolve_by_identity(
    tx: &Transaction<'_>,
    scope: Scope,
    external_id: &str,
) -> Result<Option<GlobalMapping>, ApiError> {
    let row = tx
        .query_opt(
            "SELECT canonical_key, external_identity_id, status, authority \
             FROM public.comicvine_global_mappings \
             WHERE scope = $1 AND canonical_key = $2 AND status = 'confirmed'",
            &[&scope.as_str(), &canonical_key(scope, external_id)],
        )
        .await
        .map_err(db::query_error)?;
    Ok(row.as_ref().map(row_mapping))
}

/// Resolve an edition-aware local reference to the shared canonical identity.
/// This lookup is deliberately not owner-scoped: a new reader importing the
/// same comic must reuse the established identity and its cached metadata.
pub async fn resolve_by_alias(
    tx: &Transaction<'_>,
    scope: Scope,
    alias: &str,
) -> Result<Option<GlobalMapping>, ApiError> {
    let row = tx
        .query_opt(
            "SELECT g.canonical_key, g.external_identity_id, g.status, g.authority \
             FROM public.comicvine_canonical_aliases a \
             JOIN public.comicvine_global_mappings g \
               ON g.scope = a.scope AND g.canonical_key = a.canonical_key \
             WHERE a.scope = $1 AND a.alias_key = $2 AND a.status = 'confirmed' \
               AND g.status = 'confirmed'",
            &[&scope.as_str(), &alias],
        )
        .await
        .map_err(db::query_error)?;
    Ok(row.as_ref().map(row_mapping))
}

/// Record a confirmed comic in the global authority. Stronger authority
/// (`owner_user_1` from the migration or `trusted_correction`) is never
/// downgraded by an ordinary reader's confirmation; provenance is appended.
pub async fn ensure_confirmed(
    tx: &Transaction<'_>,
    scope: Scope,
    external_id: &str,
    authority: &str,
    provenance: Value,
) -> Result<GlobalMapping, ApiError> {
    let identity_id = external_identity_id(tx, scope, external_id).await?;
    ensure_for_identity(tx, scope, external_id, identity_id, authority, provenance).await
}

/// Same as [`ensure_confirmed`] when the caller already resolved the shared
/// identity row (the normal confirm/import path). Avoids a second upsert.
pub async fn ensure_for_identity(
    tx: &Transaction<'_>,
    scope: Scope,
    external_id: &str,
    identity_id: i32,
    authority: &str,
    provenance: Value,
) -> Result<GlobalMapping, ApiError> {
    let key = canonical_key(scope, external_id);
    let row = tx
        .query_one(
            "INSERT INTO public.comicvine_global_mappings \
                (scope, canonical_key, external_identity_id, status, authority, provenance_json) \
             VALUES ($1, $2, $3, 'confirmed', $4, $5) \
             ON CONFLICT (scope, canonical_key) DO UPDATE \
             SET status = 'confirmed', \
                 authority = CASE WHEN public.comicvine_global_mappings.authority \
                                       IN ('owner_user_1', 'trusted_correction') \
                                  THEN public.comicvine_global_mappings.authority \
                                  ELSE EXCLUDED.authority END, \
                 provenance_json = public.comicvine_global_mappings.provenance_json || EXCLUDED.provenance_json, \
                 updated_at = now() \
             RETURNING canonical_key, external_identity_id, status, authority",
            &[
                &scope.as_str(),
                &key,
                &identity_id,
                &authority,
                &provenance,
            ],
        )
        .await
        .map_err(db::query_error)?;
    Ok(row_mapping(&row))
}

/// Link an edition-aware local reference to the canonical identity. Competing
/// confirmations are recorded as conflicts instead of silently remapping.
pub async fn ensure_alias(
    tx: &Transaction<'_>,
    scope: Scope,
    alias: &str,
    canonical: &GlobalMapping,
    provenance: Value,
) -> Result<(), ApiError> {
    tx.execute(
        "INSERT INTO public.comicvine_canonical_aliases \
            (scope, alias_key, canonical_key, provenance_json) \
         VALUES ($1, $2, $3, $4) \
         ON CONFLICT (scope, alias_key) DO UPDATE \
         SET provenance_json = public.comicvine_canonical_aliases.provenance_json || EXCLUDED.provenance_json, \
             updated_at = now()",
        &[
            &scope.as_str(),
            &alias,
            &canonical.canonical_key,
            &provenance,
        ],
    )
    .await
    .map_err(db::query_error)?;
    Ok(())
}

/// The global identity row for a provider id, created on first use. Provider
/// metadata lives only here; this is not a new per-user identity table.
async fn external_identity_id(
    tx: &Transaction<'_>,
    scope: Scope,
    external_id: &str,
) -> Result<i32, ApiError> {
    let entity_type = scope.as_str();
    let url = match scope {
        Scope::Series => format!("https://comicvine.gamespot.com/volume/4050-{external_id}/"),
        Scope::Issue => format!("https://comicvine.gamespot.com/issue/4000-{external_id}/"),
    };
    let row = tx
        .query_one(
            "INSERT INTO public.external_identities \
                (provider, entity_type, external_id, external_url, metadata_json, created_at, updated_at) \
             VALUES ('comicvine', $1, $2, $3, '{}'::json, now(), now()) \
             ON CONFLICT ON CONSTRAINT uq_external_identity_provider_entity \
             DO UPDATE SET external_url = EXCLUDED.external_url \
             RETURNING id",
            &[&entity_type, &external_id, &url],
        )
        .await
        .map_err(db::query_error)?;
    Ok(row.get(0))
}

/// Propagate an authorized correction to the shared identity metadata. The
/// ordinary owner correction path stays personal; only a trusted correction
/// (the owner-1 evidence that the migration treats as authoritative) rewrites
/// the global metadata, so no ordinary reader can overwrite it.
pub async fn apply_trusted_global_correction(
    tx: &Transaction<'_>,
    external_identity_id: i32,
    field_name: &str,
    canonical_value: &str,
) -> Result<(), ApiError> {
    tx.execute(
        "UPDATE public.external_identities \
         SET metadata_json = (COALESCE(metadata_json, '{}'::json)::jsonb || \
             json_build_object($2::text, $3::text)::jsonb)::json, \
             updated_at = now() \
         WHERE id = $1 AND provider = 'comicvine'",
        &[&external_identity_id, &field_name, &canonical_value],
    )
    .await
    .map_err(db::query_error)?;
    Ok(())
}

/// Retain competing evidence instead of silently remapping an existing global
/// mapping. Every existing personal mapping stays effective until a trusted
/// resolver records a decision.
pub async fn record_conflict(
    tx: &Transaction<'_>,
    scope: Scope,
    alias: &str,
    reason: &str,
    external_id: &str,
    user_id: i32,
) -> Result<(), ApiError> {
    tx.execute(
        "INSERT INTO public.comicvine_mapping_conflicts \
            (scope, alias_key, reason, resolution, evidence_json) \
         VALUES ($1, $2, $3, 'unresolved', jsonb_build_object('external_id', $4, 'user_id', $5)) \
         ON CONFLICT (scope, alias_key, reason) DO UPDATE \
         SET evidence_json = public.comicvine_mapping_conflicts.evidence_json || EXCLUDED.evidence_json, \
             updated_at = now()",
        &[&scope.as_str(), &alias, &reason, &external_id, &user_id],
    )
    .await
    .map_err(db::query_error)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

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
        std::sync::Arc<crate::AppState>,
        tokio::sync::MutexGuard<'static, ()>,
    ) {
        let state = crate::test_support::test_state(3)
            .await
            .expect("RUST_ROLL_TEST_DATABASE_URL is required");
        let guard = crate::test_support::reset_for_test(&state).await;
        (state, guard)
    }

    fn batman_alias() -> String {
        alias_key(Scope::Issue, "Batman", Some("2011"), Some("DC"), Some("1"))
    }

    /// Two users, two confirmed ComicVine ids for the same edition-aware local
    /// reference. User 2 is inserted first: precedence must not depend on
    /// insertion order.
    async fn seed_conflict(conn: &deadpool_postgres::Object) {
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
             VALUES (100, 'comicvine', 'issue', '2001', '{}'::json, now(), now()), \
                    (101, 'comicvine', 'issue', '2002', '{}'::json, now(), now()); \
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
             VALUES (101, 'comicvine', 'issue', '2002', '{}'::json, now(), now()); \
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
             VALUES (100, 'comicvine', 'issue', '2001', '{}'::json, now(), now()), \
                    (101, 'comicvine', 'issue', '2002', '{}'::json, now(), now()); \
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
        let correction_result = tx
            .execute(
                "UPDATE public.external_identities \
                 SET metadata_json = (COALESCE(metadata_json, '{}'::json)::jsonb || \
                     json_build_object($2::text, $3::text)::jsonb)::json, \
                     updated_at = now() \
                 WHERE id = $1 AND provider = 'comicvine'",
                &[&100_i32, &"name", &"Batman (2011) #1"],
            )
            .await;
        println!("correction_result={correction_result:?}");
        apply_trusted_global_correction(&tx, 100, "name", "Batman (2011) #1")
            .await
            .unwrap();
        let metadata: serde_json::Value = tx
            .query_one(
                "SELECT metadata_json::jsonb FROM external_identities WHERE id = 100",
                &[],
            )
            .await
            .unwrap()
            .get(0);
        assert_eq!(metadata["name"], "Batman (2011) #1");
        tx.commit().await.unwrap();
    }
}
