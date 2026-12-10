//! Remove/unlink path for manual ComicVine identity writes (#6518).
//!
//! Kept beside the confirm/correct writer so each module stays below the
//! source-size limit. The operation retires only this issue's canonical
//! edition row, never another edition's mapping that happens to share the
//! provider identity.

use super::global_writes::{
    issue_edition, load_issue_mapping_by_edition, load_issue_mapping_by_id,
    lock_issue_mapping_scopes, mapping_evidence, may_write_mapping, GlobalIssueWrite,
};
use crate::{auth::identity, db, ApiError};
use tokio_postgres::Transaction;

/// Remove/unlink one issue's canonical global mapping. The row becomes
/// `unresolved` with provenance so a later reader can re-confirm it; the
/// identity and its provider metadata stay intact. Another reader's trusted
/// confirmed row is never unlinked by an ordinary user: their personal
/// unlink still succeeds, but the shared mapping is left alone.
pub async fn unlink_global_issue_mapping(
    tx: &Transaction<'_>,
    user_id: i32,
    issue_id: i32,
    external_identity_id: i32,
    external_id: &str,
) -> Result<GlobalIssueWrite, ApiError> {
    let Some(edition) = issue_edition(tx, issue_id, external_identity_id).await? else {
        return Ok(GlobalIssueWrite::Skipped);
    };
    lock_issue_mapping_scopes(tx, &edition.edition_key, external_id).await?;
    let local_reference: Option<i32> = tx
        .query_one(
            "SELECT global_issue_mapping_id FROM issues WHERE id = $1 FOR UPDATE",
            &[&issue_id],
        )
        .await
        .map_err(db::query_error)?
        .get(0);
    let by_reference = match local_reference {
        Some(id) => load_issue_mapping_by_id(tx, id).await?,
        None => None,
    };
    let by_edition = load_issue_mapping_by_edition(tx, &edition.edition_key).await?;
    let Some(row) = by_edition.or(by_reference) else {
        return Ok(GlobalIssueWrite::Skipped);
    };
    let admin = identity::is_admin(tx, user_id).await?;
    // Only this issue's canonical edition row is unlinked. A cross-edition
    // reference (the same provider identity backing another edition) is left
    // alone so one reader's personal unlink never retires another edition's
    // canonical mapping.
    if row.edition_key == edition.edition_key && may_write_mapping(&row, user_id, admin) {
        let evidence = mapping_evidence("user_unlinked", user_id, None);
        tx.execute(
            "UPDATE global_comicvine_issue_mappings \
             SET status = 'unresolved', provenance_source = $2, confidence = NULL, \
                 evidence_json = $3::jsonb, updated_at = now() \
             WHERE id = $1",
            &[&row.id, &"user_unlinked", &evidence],
        )
        .await
        .map_err(db::query_error)?;
    }
    // The personal issue no longer claims a canonical identity, whether or not
    // the shared row was retired.
    tx.execute(
        "UPDATE issues SET global_issue_mapping_id = NULL WHERE id = $1",
        &[&issue_id],
    )
    .await
    .map_err(db::query_error)?;
    Ok(GlobalIssueWrite::Applied)
}
