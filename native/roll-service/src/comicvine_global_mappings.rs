//! Global ComicVine mapping authority (#6201).
//!
//! `external_identities` is global, but the old mapping tables inherit
//! `threads.user_id`: every reader re-decided which ComicVine identity a comic
//! refers to. This module is the shared source of truth for that decision.
//! Canonical keys are provider-native and edition-aware (a ComicVine volume or
//! issue id already encodes publisher, run and issue variant); explicit aliases
//! carry the edition-aware local reference. Personal rows stay personal:
//! ownership, imported status, reading state and lists are never resolved here.
//!
//! The per-user mapping tables remain as authorization links from an owned
//! issue/thread to the canonical identity. They are never the authority that
//! decides which identity a comic is: live imports resolve this module first,
//! and confirm/replace/remove record the shared decision before or alongside
//! the personal link.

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

/// Edition-aware alias that is safe to mint at runtime: it refuses to produce
/// a key without a volume year, so a title (or title plus issue number) alone
/// can never collapse two editions or runs onto one canonical identity.
fn mintable_alias(
    scope: Scope,
    title: &str,
    volume_year: Option<&str>,
    publisher: Option<&str>,
    issue_number: Option<&str>,
) -> Option<String> {
    let title = title.trim();
    let volume_year = volume_year.map(str::trim).filter(|year| !year.is_empty());
    let volume_year = volume_year?;
    if title.is_empty() {
        return None;
    }
    let publisher = publisher.map(str::trim).filter(|name| !name.is_empty());
    Some(alias_key(
        scope,
        title,
        Some(volume_year),
        publisher,
        issue_number,
    ))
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
    let authority = if user_id == 1 {
        "owner_user_1"
    } else {
        "user_confirmed"
    };
    let canonical = ensure_for_identity(
        tx,
        Scope::Issue,
        external_id,
        identity_id,
        authority,
        provenance.clone(),
    )
    .await?;
    let row = tx
        .query_opt(
            "SELECT t.title, i.issue_number, \
                    COALESCE(e.metadata_json ->> 'volume_year', e.metadata_json ->> 'year'), \
                    e.metadata_json ->> 'publisher' \
             FROM issues i JOIN threads t ON t.id = i.thread_id \
             JOIN external_identities e ON e.id = $2 WHERE i.id = $1",
            &[&issue_id, &identity_id],
        )
        .await
        .map_err(db::query_error)?;
    if let Some(row) = row {
        let title: String = row.get(0);
        let number: Option<String> = row.get(1);
        let volume_year: Option<String> = row.get(2);
        let publisher: Option<String> = row.get(3);
        let Some(alias) = mintable_alias(
            Scope::Issue,
            &title,
            volume_year.as_deref(),
            publisher.as_deref(),
            number.as_deref(),
        ) else {
            // No edition discriminator: keep the canonical identity but never
            // mint a title/number-only alias that could merge editions.
            return Ok(());
        };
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

/// Register a confirmed series import in the global authority (#6201).
///
/// `volume_year` and `publisher` come from the provider volume; an alias is
/// only minted when the edition discriminator is available, so distinct runs
/// that share a title never collapse onto one canonical series. A competing
/// confirmation for the same edition-aware alias is retained as conflict
/// evidence instead of being silently dropped.
pub async fn register_series(
    tx: &Transaction<'_>,
    user_id: i32,
    volume_id: i32,
    identity_id: i32,
    series_name: &str,
    volume_year: Option<&str>,
    publisher: Option<&str>,
) -> Result<(), ApiError> {
    let external_id = volume_id.to_string();
    let provenance = serde_json::json!({"source": "comicvine_series_import"});
    let authority = if user_id == 1 {
        "owner_user_1"
    } else {
        "user_confirmed"
    };
    let canonical = ensure_for_identity(
        tx,
        Scope::Series,
        &external_id,
        identity_id,
        authority,
        provenance.clone(),
    )
    .await?;
    let Some(alias) = mintable_alias(Scope::Series, series_name, volume_year, publisher, None)
    else {
        // Without a volume year the series cannot be identified safely; keep
        // the canonical mapping and leave alias minting to explicit evidence.
        return Ok(());
    };
    if let Some(existing) = resolve_by_alias(tx, Scope::Series, &alias).await? {
        if existing.external_identity_id != identity_id {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runtime_alias_minting_requires_a_volume_year() {
        assert_eq!(
            mintable_alias(Scope::Series, "Batman", None, Some("DC"), None),
            None,
            "a publisher alone cannot distinguish runs"
        );
        assert_eq!(
            mintable_alias(Scope::Series, "Batman", Some("  "), Some("DC"), None),
            None
        );
        assert_eq!(
            mintable_alias(Scope::Series, "  ", Some("2011"), Some("DC"), None),
            None
        );
        assert_eq!(
            mintable_alias(Scope::Series, " Batman ", Some(" 2011 "), Some("DC"), None).as_deref(),
            Some("batman|v=2011|p=dc")
        );
        assert_ne!(
            mintable_alias(Scope::Series, "Batman", Some("2011"), Some("DC"), None),
            mintable_alias(Scope::Series, "Batman", Some("1940"), Some("DC"), None)
        );
    }
}
