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

mod issue;
#[cfg(test)]
mod rank_guard_tests;
mod series;

pub use series::{attach_series_identity, global_series_thread, link_reused_issue_mappings};

use issue::{
    attach_personal_issue, check_issue_conflict, ensure_issue_identity, finish_issue_confirmation,
    lower_authority_denied, permission_denied,
};

use tokio_postgres::Transaction;

use crate::comicvine_global_identity as gid;
use crate::comicvine_matching::normalize_issue_label;
use crate::{db, ApiError};

// The queue lock shares this class but is keyed by a positive reader id, so a
// negative sentinel can never serialize corrections against one reader's queue.
const CORRECTION_LOCK_CLASS: i32 = 699001;
const CORRECTION_LOCK_ID: i32 = -6518;

/// A personal issue attached to a canonical global identity.
pub struct AttachedIssue {
    pub identity_id: i32,
    pub external_id: String,
    /// True when the confirmed global mapping already existed and was reused.
    pub reused_global: bool,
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
    upsert_global_issue_confirmed_sql(tx, actor, identity_id, external_id, evidence_source).await
}

/// Executes the global issue mapping upsert SQL without the application-level
/// rank pre-check. Production callers use `upsert_global_issue_confirmed`,
/// which performs the pre-check first. Exposed for fixed-order tests that must
/// reach the ON CONFLICT rank predicate (#7474).
pub(super) async fn upsert_global_issue_confirmed_sql(
    tx: &Transaction<'_>,
    actor: i32,
    identity_id: i32,
    external_id: &str,
    evidence_source: &str,
) -> Result<i32, ApiError> {
    let identity_key = gid::comicvine_issue_identity_key(external_id);
    let parts = issue_parts(tx, identity_id, external_id).await?;
    // #7474: a concurrent writer can win on the other unique key; retry once.
    let row = gid::query_opt_mapping_upsert(
            tx,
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
             WHERE global_comicvine_issue_mappings.decided_by_user_id IS NULL AND EXCLUDED.decided_by_user_id = 1 \
                OR global_comicvine_issue_mappings.decided_by_user_id >= EXCLUDED.decided_by_user_id \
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
        .map_err(db::query_error)?
        .ok_or_else(lower_authority_denied)?;
    Ok(row.get(0))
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
        upsert_global_issue_confirmed(tx, actor, identity_id, &external_id, evidence_source)
            .await?;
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
    let mapping_id =
        upsert_global_issue_confirmed(tx, actor, identity_id, &external_id, "user_confirmed")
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
    let decided_by = global.as_ref().and_then(|row| row.get::<_, Option<i32>>(1));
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

#[cfg(test)]
mod tests {
    use super::*;

    /// #7378: a higher-numeric-id editor must not overwrite user 1's confirmed
    /// global issue decision; the rank-guarded ON CONFLICT keeps
    /// `decided_by_user_id` at 1 regardless of which writer commits first.
    #[tokio::test]
    async fn upsert_global_issue_confirmed_preserves_user_1_authority_under_race() {
        let state = crate::test_support::test_state(2)
            .await
            .expect("disposable PostgreSQL required");
        let _db = crate::test_support::reset_for_test(&state).await;
        let mut first = state.pool.get().await.expect("first connection");
        let mut second = state.pool.get().await.expect("second connection");

        first
            .batch_execute(
                r#"INSERT INTO users (id, username, created_at, is_admin, can_edit_comicvine) VALUES (1, 'authority-user-1', now(), true, true), (5, 'authority-user-5', now(), true, true);
                    INSERT INTO threads (id, user_id, title, issues_remaining, queue_position, status, total_issues, created_at, is_blocked, is_test, manual_creator_credits, queue_position_is_manual) VALUES (10, 1, 'Authority Race Thread', 1, 1, 'active', 1, now(), false, false, '[]', false);
                    INSERT INTO issues (id, thread_id, issue_number, status, created_at, position) VALUES (100, 10, '1', 'unread', now(), 1);
                    INSERT INTO external_identities (id, provider, entity_type, external_id, external_url, metadata_json, created_at, updated_at) VALUES (100, 'comicvine', 'issue', 'issue-100', 'https://comicvine.example/issue-100', '{"name":"Race Issue","issue_number":"1"}'::jsonb, now(), now());"#,
            )
            .await
            .expect("seed authority race fixture");

        let identity_key = "identity:comicvine:issue:issue-100";
        let _ = tokio::join!(
            async {
                let tx = first.transaction().await.expect("user 1 transaction");
                let result =
                    upsert_global_issue_confirmed(&tx, 1, 100, "issue-100", "user_confirmed").await;
                if result.is_ok() {
                    tx.commit().await.expect("user 1 commit");
                }
                result
            },
            async {
                let tx = second.transaction().await.expect("user 5 transaction");
                let result =
                    upsert_global_issue_confirmed(&tx, 5, 100, "issue-100", "user_confirmed").await;
                if result.is_ok() {
                    tx.commit().await.expect("user 5 commit");
                }
                result
            }
        );
        let decider: Option<i32> = first
            .query_one(
                "SELECT decided_by_user_id FROM global_comicvine_issue_mappings WHERE identity_key = $1",
                &[&identity_key],
            )
            .await
            .expect("query global issue decision")
            .get(0);
        assert_eq!(
            decider,
            Some(1),
            "user 1's confirmed decision must not be overwritten by a higher-id editor"
        );
    }
}
