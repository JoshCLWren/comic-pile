//! Issue identity helpers used by the ComicVine correction authority (#6518).

use tokio_postgres::Transaction;

use crate::{db, ApiError};

pub(super) fn permission_denied() -> ApiError {
    ApiError::Forbidden("ComicVine edit permission required".to_owned())
}

pub(super) fn lower_authority_denied() -> ApiError {
    ApiError::Forbidden(
        "A higher-authority editor owns this ComicVine identity decision".to_owned(),
    )
}

fn confirmed_conflict() -> ApiError {
    ApiError::BadRequest("issue already has a confirmed comicvine identity".to_owned())
}

pub(super) async fn ensure_issue_identity(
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

pub(super) async fn check_issue_conflict(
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

pub(super) async fn attach_personal_issue(
    tx: &Transaction<'_>,
    issue_id: i32,
    identity_id: i32,
    evidence_source: &str,
) -> Result<(), ApiError> {
    tx.execute(
        "INSERT INTO issue_external_identity_mappings \
            (issue_id, external_identity_id, status, evidence_source, \
             confidence, rejection_reason, created_at, updated_at) \
         VALUES ($1, $2, 'confirmed', $3, 1.0, NULL, now(), now()) \
         ON CONFLICT ON CONSTRAINT uq_issue_external_identity_mapping \
         DO UPDATE SET status = 'confirmed', evidence_source = EXCLUDED.evidence_source, \
                       confidence = 1.0, rejection_reason = NULL, updated_at = now()",
        &[&issue_id, &identity_id, &evidence_source],
    )
    .await
    .map_err(db::query_error)?;
    Ok(())
}

pub(super) async fn finish_issue_confirmation(
    tx: &Transaction<'_>,
    issue_id: i32,
    identity_id: i32,
    mapping_id: i32,
    evidence_source: &str,
) -> Result<(), ApiError> {
    attach_personal_issue(tx, issue_id, identity_id, evidence_source).await?;
    crate::issue_identity::ensure_catalog_rows_for_confirmed_issue_mappings(
        tx,
        &[issue_id],
        &[identity_id],
    )
    .await?;
    tx.execute(
        "UPDATE issues SET global_issue_mapping_id = $2 WHERE id = $1",
        &[&issue_id, &mapping_id],
    )
    .await
    .map_err(db::query_error)?;
    Ok(())
}
