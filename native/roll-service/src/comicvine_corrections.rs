//! Authoritative ComicVine identity corrections and import reuse (#6518).
//!
//! The manual correction routes and import/reuse paths share one canonical
//! operation for global ComicVine mappings. Only an authenticated admin with
//! `users.can_edit_comicvine` may create, confirm, replace or unlink an
//! authoritative mapping. A lower numeric user id has higher authority:
//! an editor may revise their own decision or override a higher id, while
//! user 1 wins. Rows with missing decision provenance are trusted legacy
//! decisions and only user 1 may replace or unlink them.
//!
//! A reader without edit authority may still attach a personal copy to an
//! existing confirmed global identity. That path reuses the canonical mapping
//! without provider calls, reconfirmation or a new authoritative write.

mod series;

pub use series::{attach_series_identity, global_series_thread, link_reused_issue_mappings};

use tokio_postgres::Transaction;

use crate::comicvine_global_identity as gid;
use crate::comicvine_matching::normalize_issue_label;
use crate::{db, ApiError};

const CORRECTION_LOCK_CLASS: i32 = 699001;
const CORRECTION_LOCK_ID: i32 = 2;

/// A personal issue attached to a canonical global identity.
pub struct AttachedIssue {
    pub identity_id: i32,
    pub external_id: String,
    /// True when the confirmed global mapping already existed and was reused.
    pub reused_global: bool,
}

fn permission_denied() -> ApiError {
    ApiError::Forbidden("ComicVine edit permission required".to_owned())
}

fn lower_authority_denied() -> ApiError {
    ApiError::Forbidden(
        "A higher-authority editor owns this ComicVine identity decision".to_owned(),
    )
}

fn confirmed_conflict() -> ApiError {
    ApiError::BadRequest("issue already has a confirmed comicvine identity".to_owned())
}

/// Whether `actor` may replace a decision last made by `previous`.
/// Missing provenance is a trusted legacy decision: only user 1 may replace it.
pub fn may_override(previous: Option<i32>, actor: i32) -> bool {
    match previous {
        Some(previous) => actor <= previous,
        None => actor == 1,
    }
}

pub(super) async fn lock_corrections(tx: &Transaction<'_>) -> Result<(), ApiError> {
    tx.execute(
        "SELECT pg_advisory_xact_lock($1, $2)",
        &[&CORRECTION_LOCK_CLASS, &CORRECTION_LOCK_ID],
    )
    .await
    .map_err(db::query_error)?;
    Ok(())
}

/// Whether the user is an enabled admin with ComicVine edit authority.
pub async fn is_editor(tx: &Transaction<'_>, user_id: i32) -> Result<bool, ApiError> {
    let row = tx
        .query_opt(
            "SELECT is_admin AND can_edit_comicvine FROM users WHERE id = $1",
            &[&user_id],
        )
        .await
        .map_err(db::query_error)?;
    Ok(row.is_some_and(|row| row.get::<_, bool>(0)))
}

/// Require an authenticated admin with `can_edit_comicvine`.
pub async fn require_editor(tx: &Transaction<'_>, user_id: i32) -> Result<(), ApiError> {
    if !is_editor(tx, user_id).await? {
        return Err(permission_denied());
    }
    Ok(())
}

async fn ensure_issue_identity(
    tx: &Transaction<'_>,
    comicvine_issue_id: i32,
) -> Result<(i32, String), ApiError> {
    let external_id = comicvine_issue_id.to_string();
    let external_url = format!("https://comicvine.gamespot.com/issue/4000-{comicvine_issue_id}/");
    let row = tx
        .query_one(
            "INSERT INTO external_identities \
                (provider, entity_type, external_id, external_url, metadata_json, created_at, updated_at) \
             VALUES ('comicvine', 'issue', $1, $2, '{}'::json, now(), now()) \
             ON CONFLICT ON CONSTRAINT uq_external_identity_provider_entity \
             DO UPDATE SET external_url = EXCLUDED.external_url \
             RETURNING id",
            &[&external_id, &external_url],
        )
        .await
        .map_err(db::query_error)?;
    Ok((row.get(0), external_id))
}

async fn check_issue_conflict(
    tx: &Transaction<'_>,
    issue_id: i32,
    identity_id: i32,
) -> Result<(), ApiError> {
    let conflicting = tx
        .query_opt(
            "SELECT m.id FROM issue_external_identity_mappings m \
             JOIN external_identities e ON e.id = m.external_identity_id \
             WHERE m.issue_id = $1 AND m.status = 'confirmed' \
               AND m.external_identity_id <> $2 AND e.provider = 'comicvine' \
             LIMIT 1",
            &[&issue_id, &identity_id],
        )
        .await
        .map_err(db::query_error)?;
    if conflicting.is_some() {
        return Err(confirmed_conflict());
    }
    Ok(())
}

struct IssueParts {
    publisher_key: String,
    volume_key: String,
    issue_number_key: String,
    edition_key: String,
    series_mapping_id: Option<i32>,
}

async fn issue_parts(
    tx: &Transaction<'_>,
    identity_id: i32,
    external_id: &str,
) -> Result<IssueParts, ApiError> {
    let row = tx
        .query_one(
            "SELECT COALESCE(e.metadata_json #>> '{publisher,name}', e.metadata_json->>'publisher', ''), \
                    COALESCE(e.metadata_json #>> '{volume,id}', ''), \
                    COALESCE(e.metadata_json->>'issue_number', '') \
             FROM external_identities e \
             WHERE e.id = $1 AND e.provider = 'comicvine' AND e.entity_type = 'issue'",
            &[&identity_id],
        )
        .await
        .map_err(db::query_error)?;
    let publisher: String = row.get(0);
    let volume_id: String = row.get(1);
    let issue_number: String = row.get(2);
    let series_mapping_id = if volume_id.is_empty() {
        None
    } else {
        tx.query_opt(
            "SELECT id FROM global_comicvine_series_mappings \
             WHERE identity_key = $1 AND status = 'confirmed'",
            &[&gid::comicvine_series_identity_key(&volume_id)],
        )
        .await
        .map_err(db::query_error)?
        .map(|row| row.get::<_, i32>(0))
    };
    Ok(IssueParts {
        publisher_key: gid::publisher_key(Some(&publisher)),
        volume_key: volume_id,
        issue_number_key: normalize_issue_label(&issue_number).canonical,
        edition_key: format!("issue-edition:comicvine:{external_id}"),
        series_mapping_id,
    })
}

async fn attach_personal_issue(
    tx: &Transaction<'_>,
    issue_id: i32,
    identity_id: i32,
    evidence_source: &str,
) -> Result<(), ApiError> {
    tx.execute(
        "INSERT INTO issue_external_identity_mappings \
            (issue_id, external_identity_id, status, evidence_source, evidence_json, \
             confidence, rejection_reason, created_at, updated_at) \
         VALUES ($1, $2, 'confirmed', $3, '{}'::json, 1.0, NULL, now(), now()) \
         ON CONFLICT ON CONSTRAINT uq_issue_external_identity_mapping \
         DO UPDATE SET status = 'confirmed', evidence_source = EXCLUDED.evidence_source, \
                       confidence = 1.0, rejection_reason = NULL, updated_at = now()",
        &[&issue_id, &identity_id, &evidence_source],
    )
    .await
    .map_err(db::query_error)?;
    Ok(())
}

pub(super) async fn upsert_global_issue_confirmed(
    tx: &Transaction<'_>,
    actor: i32,
    identity_id: i32,
    external_id: &str,
    evidence_source: &str,
) -> Result<i32, ApiError> {
    let identity_key = gid::comicvine_issue_identity_key(external_id);
    if let Some(existing) = tx
        .query_opt(
            "SELECT decided_by_user_id FROM global_comicvine_issue_mappings \
             WHERE identity_key = $1 FOR UPDATE",
            &[&identity_key],
        )
        .await
        .map_err(db::query_error)?
    {
        if !may_override(existing.get(0), actor) {
            return Err(lower_authority_denied());
        }
    }
    let parts = issue_parts(tx, identity_id, external_id).await?;
    let row = tx
        .query_one(
            "INSERT INTO global_comicvine_issue_mappings \
                (identity_key, external_identity_id, edition_key, series_mapping_id, \
                 publisher_key, volume_key, issue_number_key, status, provenance_source, \
                 confidence, evidence_json, decided_by_user_id, decided_at, created_at, updated_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, 'confirmed', $8, 1.0, '{}'::jsonb, $9, now(), now(), now()) \
             ON CONFLICT (identity_key) DO UPDATE SET \
               series_mapping_id = COALESCE(EXCLUDED.series_mapping_id, global_comicvine_issue_mappings.series_mapping_id), \
               status = 'confirmed', \
               provenance_source = EXCLUDED.provenance_source, \
               confidence = 1.0, \
               decided_by_user_id = EXCLUDED.decided_by_user_id, \
               decided_at = now(), \
               updated_at = now() \
             RETURNING id",
            &[
                &identity_key,
                &identity_id,
                &parts.edition_key,
                &parts.series_mapping_id,
                &parts.publisher_key,
                &parts.volume_key,
                &parts.issue_number_key,
                &evidence_source,
                &actor,
            ],
        )
        .await
        .map_err(db::query_error)?;
    Ok(row.get(0))
}

async fn finish_issue_confirmation(
    tx: &Transaction<'_>,
    issue_id: i32,
    identity_id: i32,
    mapping_id: i32,
    evidence_source: &str,
) -> Result<(), ApiError> {
    attach_personal_issue(tx, issue_id, identity_id, evidence_source).await?;
    tx.execute(
        "UPDATE issues SET global_issue_mapping_id = $2 WHERE id = $1",
        &[&issue_id, &mapping_id],
    )
    .await
    .map_err(db::query_error)?;
    Ok(())
}

/// Admin-only confirm of an issue identity. Writes the global mapping and the
/// reader's personal link in the caller's transaction.
pub async fn confirm_issue_identity(
    tx: &Transaction<'_>,
    actor: i32,
    issue_id: i32,
    comicvine_issue_id: i32,
    evidence_source: &str,
) -> Result<String, ApiError> {
    require_editor(tx, actor).await?;
    lock_corrections(tx).await?;
    let (identity_id, external_id) = ensure_issue_identity(tx, comicvine_issue_id).await?;
    check_issue_conflict(tx, issue_id, identity_id).await?;
    let mapping_id =
        upsert_global_issue_confirmed(tx, actor, identity_id, &external_id, evidence_source).await?;
    finish_issue_confirmation(tx, issue_id, identity_id, mapping_id, evidence_source).await?;
    Ok(external_id)
}

/// Admin-only replace: rejects the old confirmed personal mapping after the
/// authority check, then confirms the new identity in the same transaction.
pub async fn replace_issue_identity(
    tx: &Transaction<'_>,
    actor: i32,
    issue_id: i32,
    comicvine_issue_id: i32,
    reason: &str,
) -> Result<String, ApiError> {
    require_editor(tx, actor).await?;
    lock_corrections(tx).await?;
    for existing in tx
        .query(
            "SELECT g.decided_by_user_id \
             FROM issue_external_identity_mappings m \
             JOIN external_identities e ON e.id = m.external_identity_id \
             LEFT JOIN global_comicvine_issue_mappings g \
               ON g.identity_key = 'identity:comicvine:issue:' || e.external_id \
             WHERE m.issue_id = $1 AND m.status = 'confirmed' AND e.provider = 'comicvine'",
            &[&issue_id],
        )
        .await
        .map_err(db::query_error)?
    {
        let decided_by: Option<i32> = existing.get(0);
        if !may_override(decided_by, actor) {
            return Err(lower_authority_denied());
        }
    }
    tx.execute(
        "UPDATE issue_external_identity_mappings m \
         SET status = 'rejected', rejection_reason = $2, updated_at = now() \
         FROM external_identities e \
         WHERE m.external_identity_id = e.id AND m.issue_id = $1 \
           AND m.status = 'confirmed' AND e.provider = 'comicvine'",
        &[&issue_id, &reason],
    )
    .await
    .map_err(db::query_error)?;
    let (identity_id, external_id) = ensure_issue_identity(tx, comicvine_issue_id).await?;
    let mapping_id = upsert_global_issue_confirmed(
        tx,
        actor,
        identity_id,
        &external_id,
        "user_confirmed",
    )
    .await?;
    finish_issue_confirmation(tx, issue_id, identity_id, mapping_id, "user_confirmed").await?;
    Ok(external_id)
}

/// Admin-only unlink: marks the personal and global decisions unresolved and
/// keeps the global row's provenance so a lower-authority reimport cannot
/// silently restore the mapping.
pub async fn unlink_issue_identity(
    tx: &Transaction<'_>,
    actor: i32,
    issue_id: i32,
) -> Result<(), ApiError> {
    require_editor(tx, actor).await?;
    lock_corrections(tx).await?;
    let Some(row) = tx
        .query_opt(
            "SELECT e.id, e.external_id FROM issue_external_identity_mappings m \
             JOIN external_identities e ON e.id = m.external_identity_id \
             WHERE m.issue_id = $1 AND m.status = 'confirmed' \
               AND e.provider = 'comicvine' ORDER BY m.id LIMIT 1 FOR UPDATE OF m",
            &[&issue_id],
        )
        .await
        .map_err(db::query_error)?
    else {
        return Err(ApiError::BadRequest(format!(
            "No confirmed ComicVine identity mapping found for issue {issue_id}"
        )));
    };
    let external_id: String = row.get(1);
    let identity_key = gid::comicvine_issue_identity_key(&external_id);
    let global = tx
        .query_opt(
            "SELECT id, decided_by_user_id FROM global_comicvine_issue_mappings \
             WHERE identity_key = $1 FOR UPDATE",
            &[&identity_key],
        )
        .await
        .map_err(db::query_error)?;
    let decided_by = global
        .as_ref()
        .and_then(|row| row.get::<_, Option<i32>>(1));
    if !may_override(decided_by, actor) {
        return Err(lower_authority_denied());
    }
    if let Some(global) = global {
        let mapping_id: i32 = global.get(0);
        tx.execute(
            "UPDATE global_comicvine_issue_mappings \
             SET status = 'unresolved', updated_at = now() WHERE id = $1",
            &[&mapping_id],
        )
        .await
        .map_err(db::query_error)?;
        tx.execute(
            "UPDATE issues SET global_issue_mapping_id = NULL \
             WHERE global_issue_mapping_id = $1",
            &[&mapping_id],
        )
        .await
        .map_err(db::query_error)?;
    } else {
        // Legacy personal-only mapping: persist an unresolved global decision so a
        // lower-authority reimport cannot silently restore it.
        let identity_id: i32 = row.get(0);
        let parts = issue_parts(tx, identity_id, &external_id).await?;
        tx.execute(
            "INSERT INTO global_comicvine_issue_mappings \
                (identity_key, external_identity_id, edition_key, series_mapping_id, \
                 publisher_key, volume_key, issue_number_key, status, provenance_source, \
                 confidence, evidence_json, decided_by_user_id, decided_at, created_at, updated_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, 'unresolved', 'manual_unlink', 1.0, '{}'::jsonb, $8, now(), now(), now())",
            &[
                &identity_key,
                &identity_id,
                &parts.edition_key,
                &parts.series_mapping_id,
                &parts.publisher_key,
                &parts.volume_key,
                &parts.issue_number_key,
                &actor,
            ],
        )
        .await
        .map_err(db::query_error)?;
    }
    tx.execute(
        "UPDATE issue_external_identity_mappings m \
         SET status = 'unresolved', evidence_source = NULL, confidence = NULL, \
             updated_at = now() \
         FROM external_identities e \
         WHERE m.external_identity_id = e.id AND m.issue_id = $1 \
           AND m.status = 'confirmed' AND e.provider = 'comicvine'",
        &[&issue_id],
    )
    .await
    .map_err(db::query_error)?;
    Ok(())
}

/// Attach an issue to the exact global identity. A confirmed global mapping is
/// reused without edit permission or reconfirmation; a new or unlinked global
/// decision is only created or restored by an authorized editor.
pub async fn attach_issue_identity(
    tx: &Transaction<'_>,
    actor: i32,
    issue_id: i32,
    comicvine_issue_id: i32,
    evidence_source: &str,
) -> Result<AttachedIssue, ApiError> {
    lock_corrections(tx).await?;
    let (identity_id, external_id) = ensure_issue_identity(tx, comicvine_issue_id).await?;
    check_issue_conflict(tx, issue_id, identity_id).await?;
    let identity_key = gid::comicvine_issue_identity_key(&external_id);
    let existing = tx
        .query_opt(
            "SELECT id, status, decided_by_user_id FROM global_comicvine_issue_mappings \
             WHERE identity_key = $1 FOR UPDATE",
            &[&identity_key],
        )
        .await
        .map_err(db::query_error)?;
    if let Some(row) = existing {
        let mapping_id: i32 = row.get(0);
        let status: String = row.get(1);
        if status == "confirmed" {
            finish_issue_confirmation(tx, issue_id, identity_id, mapping_id, evidence_source)
                .await?;
            return Ok(AttachedIssue {
                identity_id,
                external_id,
                reused_global: true,
            });
        }
        if is_editor(tx, actor).await? {
            if !may_override(row.get(2), actor) {
                return Err(lower_authority_denied());
            }
            let mapping_id = upsert_global_issue_confirmed(
                tx,
                actor,
                identity_id,
                &external_id,
                evidence_source,
            )
            .await?;
            finish_issue_confirmation(tx, issue_id, identity_id, mapping_id, evidence_source)
                .await?;
            return Ok(AttachedIssue {
                identity_id,
                external_id,
                reused_global: false,
            });
        }
        // A reader without edit authority attaches a personal copy to the
        // existing (unresolved) global identity without creating or replacing
        // an authoritative decision, and without provider calls.
        attach_personal_issue(tx, issue_id, identity_id, evidence_source).await?;
        return Ok(AttachedIssue {
            identity_id,
            external_id,
            reused_global: false,
        });
    }
    // No existing global mapping: only an editor may create an authoritative
    // decision; a reader records a personal link only.
    if is_editor(tx, actor).await? {
        let mapping_id =
            upsert_global_issue_confirmed(tx, actor, identity_id, &external_id, evidence_source)
                .await?;
        finish_issue_confirmation(tx, issue_id, identity_id, mapping_id, evidence_source).await?;
    } else {
        attach_personal_issue(tx, issue_id, identity_id, evidence_source).await?;
    }
    Ok(AttachedIssue {
        identity_id,
        external_id,
        reused_global: false,
    })
}
