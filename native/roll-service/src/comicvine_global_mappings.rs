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
        volume_year.unwrap_or("").trim().to_lowercase(),
        publisher.unwrap_or("").trim().to_lowercase()
    );
    if scope == Scope::Issue {
        key.push_str("|i=");
        key.push_str(issue_number.unwrap_or("1").trim().to_lowercase().as_str());
    }
    key
}

/// Read a provider text field that may be a string, a number, or a nested
/// `{ "name": ... }` object (`publisher` is an object in ComicVine payloads).
fn metadata_text(metadata: &Value, keys: &[&str]) -> Option<String> {
    for key in keys {
        let Some(value) = metadata.get(*key) else {
            continue;
        };
        let text = match value {
            Value::String(text) => text.clone(),
            Value::Number(number) => number.to_string(),
            Value::Object(_) => value
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            _ => continue,
        };
        if !text.trim().is_empty() {
            return Some(text);
        }
    }
    None
}

/// Volume/run year from whichever shape the provider metadata carries:
/// explicit `volume_year`, ComicVine's `start_year`, or `volume.start_year`
/// on an issue payload.
fn edition_year(metadata: &Value) -> Option<String> {
    metadata_text(metadata, &["volume_year", "year", "start_year"]).or_else(|| {
        metadata
            .get("volume")
            .and_then(|volume| metadata_text(volume, &["start_year", "year"]))
    })
}

/// Publisher name, accepting both the string form and `{ "name": ... }`.
fn edition_publisher(metadata: &Value) -> Option<String> {
    metadata_text(metadata, &["publisher"])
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

/// Link an edition-aware local reference to the canonical identity. The insert
/// is atomic: an existing alias is updated only when it already points at the
/// same canonical key. Returns `false` when a competing confirmation already
/// owns the alias, so the caller can retain the evidence as an explicit
/// conflict instead of silently remapping it.
pub async fn ensure_alias(
    tx: &Transaction<'_>,
    scope: Scope,
    alias: &str,
    canonical: &GlobalMapping,
    provenance: Value,
) -> Result<bool, ApiError> {
    let linked = tx
        .query_opt(
            "INSERT INTO public.comicvine_canonical_aliases \
                (scope, alias_key, canonical_key, provenance_json) \
             VALUES ($1, $2, $3, $4) \
             ON CONFLICT (scope, alias_key) DO UPDATE \
             SET provenance_json = public.comicvine_canonical_aliases.provenance_json || EXCLUDED.provenance_json, \
                 updated_at = now() \
             WHERE public.comicvine_canonical_aliases.canonical_key = EXCLUDED.canonical_key \
             RETURNING canonical_key",
            &[
                &scope.as_str(),
                &alias,
                &canonical.canonical_key,
                &provenance,
            ],
        )
        .await
        .map_err(db::query_error)?;
    Ok(linked.is_some())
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
            "SELECT t.title, i.issue_number, ei.metadata_json, sm.metadata_json \
             FROM issues i \
             JOIN threads t ON t.id = i.thread_id \
             JOIN external_identities ei ON ei.id = $2 \
             LEFT JOIN LATERAL ( \
                 SELECT se.metadata_json \
                 FROM thread_external_series_mappings sm2 \
                 JOIN external_identities se ON se.id = sm2.external_identity_id \
                 WHERE sm2.thread_id = i.thread_id AND sm2.status = 'confirmed' \
                 ORDER BY sm2.id LIMIT 1 \
             ) sm ON true \
             WHERE i.id = $1",
            &[&issue_id, &identity_id],
        )
        .await
        .map_err(db::query_error)?;
    if let Some(row) = row {
        let title: String = row.get(0);
        let number: Option<String> = row.get(1);
        let issue_metadata: Value = row.get(2);
        let series_metadata: Option<Value> = row.get(3);
        let year = edition_year(&issue_metadata)
            .or_else(|| series_metadata.as_ref().and_then(edition_year));
        let publisher = edition_publisher(&issue_metadata)
            .or_else(|| series_metadata.as_ref().and_then(edition_publisher));
        // Never mint an alias from a title or issue number alone: without a
        // volume/run year and publisher, two distinct editions of the same
        // title would collapse onto one canonical identity.
        let (Some(volume_year), Some(publisher)) = (year, publisher) else {
            return Ok(());
        };
        if volume_year.trim().is_empty() || publisher.trim().is_empty() {
            return Ok(());
        }
        let alias = alias_key(
            Scope::Issue,
            &title,
            Some(&volume_year),
            Some(&publisher),
            number.as_deref(),
        );
        if !ensure_alias(tx, Scope::Issue, &alias, &canonical, provenance).await? {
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
    Ok(())
}

/// Register a confirmed series import in the global authority (#6201).
///
/// The canonical key is provider-native (the ComicVine volume id), so two
/// volumes that share a title never merge. An alias is minted only when the
/// shared identity carries genuine edition coordinates (volume year and
/// publisher); without them a title-only alias would collapse unrelated runs
/// and is deliberately refused. A competing confirmation is retained as an
/// unresolved conflict instead of being silently dropped.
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
            "SELECT metadata_json FROM public.external_identities WHERE id = $1",
            &[&identity_id],
        )
        .await
        .map_err(db::query_error)?;
    let Some(row) = row else {
        return Ok(());
    };
    let metadata: Value = row.get(0);
    let (Some(volume_year), Some(publisher)) =
        (edition_year(&metadata), edition_publisher(&metadata))
    else {
        return Ok(());
    };
    if volume_year.trim().is_empty() || publisher.trim().is_empty() {
        return Ok(());
    }

    let alias = alias_key(
        Scope::Series,
        series_name,
        Some(&volume_year),
        Some(&publisher),
        None,
    );
    if !ensure_alias(tx, Scope::Series, &alias, &canonical, provenance).await? {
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
    Ok(())
}
