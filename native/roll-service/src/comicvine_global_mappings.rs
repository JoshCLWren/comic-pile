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

/// A resolved confirmed ComicVine identity for a locally owned issue, read
/// through the shared global authority (canonical alias -> global mapping ->
/// external identity). Ownership (`threads.user_id`) is checked here, so
/// callers consume the shared decision instead of re-deciding identity from
/// personal evidence rows (#6201).
pub struct ResolvedComicVineIdentity {
    pub external_identity_id: i32,
    pub external_id: String,
    pub metadata_json: Option<Value>,
}

/// Resolve the currently confirmed ComicVine issue identity for an owned
/// issue through the global alias layer. The edition-aware issue alias is
/// recomputed from the owned thread's local reference (title, volume year,
/// publisher, issue number) and resolved against the shared canonical mapping,
/// so the provider lookup is gated by the shared authority instead of a
/// per-user mapping read. One bounded lookup, no per-user source of truth.
pub async fn resolve_confirmed_comicvine_identity(
    conn: &deadpool_postgres::Object,
    user_id: i32,
    issue_id: i32,
) -> Result<Option<ResolvedComicVineIdentity>, ApiError> {
    let row = conn
        .query_opt(CONFIRMED_ISSUE_IDENTITY_SQL, &[&user_id, &issue_id])
        .await
        .map_err(db::query_error)?;
    resolved_from_row(row)
}

/// Transactional twin of [`resolve_confirmed_comicvine_identity`] for the
/// hydration write-time recheck, which runs inside a transaction.
pub async fn resolve_confirmed_comicvine_identity_in_tx(
    tx: &Transaction<'_>,
    user_id: i32,
    issue_id: i32,
) -> Result<Option<ResolvedComicVineIdentity>, ApiError> {
    let row = tx
        .query_opt(CONFIRMED_ISSUE_IDENTITY_SQL, &[&user_id, &issue_id])
        .await
        .map_err(db::query_error)?;
    resolved_from_row(row)
}

fn resolved_from_row(
    row: Option<tokio_postgres::Row>,
) -> Result<Option<ResolvedComicVineIdentity>, ApiError> {
    let Some(row) = row else {
        return Ok(None);
    };
    Ok(Some(ResolvedComicVineIdentity {
        external_identity_id: row.get(0),
        external_id: row.get(1),
        metadata_json: row
            .get::<_, Option<String>>(2)
            .and_then(|text| serde_json::from_str(&text).ok()),
    }))
}

/// Shared lookup: owned issue -> edition-aware issue alias -> confirmed global
/// mapping -> shared external identity + cached metadata. The alias keeps
/// distinct editions apart and the ownership check keeps the answer scoped to
/// the requesting user without a second identity decision.
pub const CONFIRMED_ISSUE_IDENTITY_SQL: &str = "SELECT g.external_identity_id, e.external_id, e.metadata_json::text \
     FROM public.comicvine_canonical_aliases a \
     JOIN public.comicvine_global_mappings g \
       ON g.scope = a.scope AND g.canonical_key = a.canonical_key \
     JOIN public.external_identities e \
       ON e.id = g.external_identity_id \
      AND e.provider = 'comicvine' AND e.entity_type = 'issue' \
     JOIN public.issues i ON i.id = $2 \
     JOIN public.threads t ON t.id = i.thread_id AND t.user_id = $1 \
     JOIN public.thread_external_series_mappings m \
       ON m.thread_id = t.id AND m.status = 'confirmed' \
     JOIN public.external_identities se \
       ON se.id = m.external_identity_id \
      AND se.provider = 'comicvine' AND se.entity_type = 'series' \
     WHERE a.scope = 'issue' \
       AND a.status = 'confirmed' \
       AND g.status = 'confirmed' \
       AND a.alias_key = (lower(btrim(t.title)) || '|v=' || \
             btrim(COALESCE(se.metadata_json ->> 'volume_year', se.metadata_json ->> 'year', '')) || \
             '|p=' || lower(btrim(COALESCE(se.metadata_json ->> 'publisher', ''))) || \
             '|i=' || lower(btrim(COALESCE(i.issue_number, '1')))) \
     ORDER BY g.external_identity_id \
     LIMIT 1";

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

/// Record an authorized correction on the shared canonical identity. The
/// ordinary owner correction path stays personal; only a trusted correction
/// (the owner-1 evidence the migration treats as authoritative) writes here,
/// so no ordinary reader can overwrite the global value. Raw provider
/// `metadata_json` is deliberately untouched: its exact JSON text is part of
/// the frozen Python-parity `provider_value` contract.
pub async fn apply_trusted_global_correction(
    tx: &Transaction<'_>,
    external_identity_id: i32,
    field_name: &str,
    canonical_value: &str,
    updated_by: i32,
) -> Result<(), ApiError> {
    tx.execute(
        "INSERT INTO public.comicvine_global_corrections \
            (external_identity_id, field_name, canonical_value, updated_by) \
         VALUES ($1, $2, $3, $4) \
         ON CONFLICT (external_identity_id, field_name) DO UPDATE \
         SET canonical_value = EXCLUDED.canonical_value, \
             updated_by = EXCLUDED.updated_by, \
             reverted_at = NULL, updated_at = now()",
        &[
            &external_identity_id,
            &field_name,
            &canonical_value,
            &updated_by,
        ],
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
         VALUES ($1, $2, $3, 'unresolved', \
                 jsonb_build_object('external_id', $4::text, 'user_id', $5::int)) \
         ON CONFLICT (scope, alias_key, reason) DO UPDATE \
         SET evidence_json = public.comicvine_mapping_conflicts.evidence_json || EXCLUDED.evidence_json, \
             updated_at = now()",
        &[&scope.as_str(), &alias, &reason, &external_id, &user_id],
    )
    .await
    .map_err(db::query_error)?;
    Ok(())
}

/// Register a confirmed local issue mapping in the global authority (#6201).
/// The personal mapping written by `link_with_source` stays owner-scoped and
/// effective; this only records the shared decision and its edition-aware
/// alias. A competing confirmation is retained as conflict evidence rather
/// than silently remapping the canonical identity.
pub async fn register_issue(
    tx: &Transaction<'_>,
    user_id: i32,
    issue_id: i32,
    external_id: &str,
    identity_id: i32,
    evidence_source: &str,
) -> Result<(), ApiError> {
    let provenance = serde_json::json!({"issue_id": issue_id, "source": evidence_source});
    let canonical = ensure_for_identity(
        tx,
        Scope::Issue,
        external_id,
        identity_id,
        "user_confirmed",
        provenance.clone(),
    )
    .await?;
    let row = tx
        .query_opt(
            "SELECT t.title, i.issue_number, \
                    (SELECT e.metadata_json ->> 'volume_year' \
                       FROM thread_external_series_mappings sm \
                       JOIN external_identities e ON e.id = sm.external_identity_id \
                      WHERE sm.thread_id = i.thread_id AND sm.status = 'confirmed' LIMIT 1), \
                    (SELECT e.metadata_json ->> 'publisher' \
                       FROM thread_external_series_mappings sm \
                       JOIN external_identities e ON e.id = sm.external_identity_id \
                      WHERE sm.thread_id = i.thread_id AND sm.status = 'confirmed' LIMIT 1) \
             FROM issues i JOIN threads t ON t.id = i.thread_id WHERE i.id = $1",
            &[&issue_id],
        )
        .await
        .map_err(db::query_error)?;
    if let Some(row) = row {
        let title: String = row.get(0);
        let number: Option<String> = row.get(1);
        let volume_year: Option<String> = row.get(2);
        let publisher: Option<String> = row.get(3);
        let alias = alias_key(
            Scope::Issue,
            &title,
            volume_year.as_deref(),
            publisher.as_deref(),
            number.as_deref(),
        );
        if let Some(existing) = resolve_by_alias(tx, Scope::Issue, &alias).await? {
            if existing.external_identity_id != identity_id {
                return record_conflict(
                    tx,
                    Scope::Issue,
                    &alias,
                    "runtime_conflicting_confirmation",
                    external_id,
                    user_id,
                )
                .await;
            }
        }
        ensure_alias(tx, Scope::Issue, &alias, &canonical, provenance).await?;
    }
    Ok(())
}

/// Edition-aware series alias, or `None` when edition metadata is absent.
/// An ordinary confirmation must not mint an edition-unaware alias (a bare
/// title or an empty edition), because distinct volumes that share a title
/// would otherwise collapse onto one identity (#6201).
pub fn series_alias(
    title: &str,
    volume_year: Option<&str>,
    publisher: Option<&str>,
) -> Option<String> {
    let year = volume_year.map(str::trim).filter(|value| !value.is_empty());
    let publisher = publisher.map(str::trim).filter(|value| !value.is_empty());
    let (year, publisher) = (year?, publisher?);
    Some(alias_key(Scope::Series, title, Some(year), Some(publisher), None))
}

/// Register a confirmed series import in the global authority (#6201).
pub async fn register_series(
    tx: &Transaction<'_>,
    user_id: i32,
    volume_id: i32,
    identity_id: i32,
    series_name: &str,
) -> Result<(), ApiError> {
    let external_id = volume_id.to_string();
    let provenance = serde_json::json!({"source": "comicvine_series_import"});
    let canonical = ensure_for_identity(
        tx,
        Scope::Series,
        &external_id,
        identity_id,
        "user_confirmed",
        provenance.clone(),
    )
    .await?;
    let row = tx
        .query_opt(
            "SELECT e.metadata_json ->> 'volume_year' AS volume_year, \
                    e.metadata_json ->> 'publisher' AS publisher \
             FROM public.external_identities e \
             WHERE e.id = $1 AND e.provider = 'comicvine' AND e.entity_type = 'series'",
            &[&identity_id],
        )
        .await
        .map_err(db::query_error)?;
    let alias = match row {
        Some(row) => {
            let year: Option<String> = row.get(0);
            let publisher: Option<String> = row.get(1);
            series_alias(series_name, year.as_deref(), publisher.as_deref())
        }
        None => None,
    };
    let Some(alias) = alias else {
        // Edition metadata is absent: refuse to mint an edition-unaware alias
        // that could merge distinct volumes by title alone.
        return Ok(());
    };
    if let Some(existing) = resolve_by_alias(tx, Scope::Series, &alias).await? {
        if existing.external_identity_id != identity_id {
            // Surface the competing evidence instead of silently dropping it;
            // the existing effective mapping stays authoritative until a trusted
            // decision resolves the conflict.
            return record_conflict(
                tx,
                Scope::Series,
                &alias,
                "runtime_conflicting_confirmation",
                &external_id,
                user_id,
            )
            .await;
        }
    }
    ensure_alias(tx, Scope::Series, &alias, &canonical, provenance).await
}
