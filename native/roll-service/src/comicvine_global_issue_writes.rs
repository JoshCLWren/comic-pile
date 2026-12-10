use crate::{comicvine_global_identity, db, ApiError};
use tokio_postgres::Transaction;

// ---------------------------------------------------------------------------
// Global ComicVine issue mapping writes (#6518).
// ---------------------------------------------------------------------------

pub(crate) async fn global_issue_context(
    tx: &Transaction<'_>,
    user_id: i32,
    issue_id: i32,
) -> Result<(String, String), ApiError> {
    let row = tx
        .query_one(
            "SELECT t.title, i.issue_number FROM issues i              JOIN threads t ON t.id = i.thread_id              WHERE i.id = $1 AND t.user_id = $2",
            &[&issue_id, &user_id],
        )
        .await
        .map_err(db::query_error)?;
    Ok((row.get(0), row.get(1)))
}

pub(crate) async fn identity_metadata(
    tx: &Transaction<'_>,
    identity_id: i32,
) -> Result<(Option<String>, Option<i32>), ApiError> {
    let row = tx
        .query_opt(
            "SELECT metadata_json->>'publisher',                     NULLIF(metadata_json->>'start_year', '')::integer              FROM external_identities WHERE id = $1",
            &[&identity_id],
        )
        .await
        .map_err(db::query_error)?;
    match row {
        Some(row) => Ok((row.get(0), row.get(1))),
        None => Ok((None, None)),
    }
}

pub(crate) async fn user_is_admin_tx(tx: &Transaction<'_>, user_id: i32) -> Result<bool, ApiError> {
    let row = tx
        .query_opt("SELECT is_admin FROM users WHERE id = $1", &[&user_id])
        .await
        .map_err(db::query_error)?;
    Ok(row.map(|r| r.get::<_, bool>(0)).unwrap_or(false))
}

pub(crate) async fn has_personal_confirmed_mapping(
    tx: &Transaction<'_>,
    issue_id: i32,
) -> Result<bool, ApiError> {
    let count: i64 = tx
        .query_one(
            "SELECT count(*) FROM issue_external_identity_mappings              WHERE issue_id = $1 AND status = 'confirmed'",
            &[&issue_id],
        )
        .await
        .map_err(db::query_error)?
        .get(0);
    Ok(count > 0)
}

pub(crate) async fn issue_identity_id(
    tx: &Transaction<'_>,
    comicvine_issue_id: i32,
) -> Result<i32, ApiError> {
    let external_id = comicvine_issue_id.to_string();
    let row = tx
        .query_one(
            "SELECT id FROM external_identities              WHERE provider = 'comicvine' AND entity_type = 'issue' AND external_id = $1",
            &[&external_id],
        )
        .await
        .map_err(db::query_error)?;
    Ok(row.get(0))
}

pub(crate) async fn lookup_series_mapping_id(
    tx: &Transaction<'_>,
    publisher: Option<&str>,
    thread_title: &str,
    start_year: Option<i32>,
) -> Result<Option<i32>, ApiError> {
    let series_key =
        crate::comicvine_global_identity::series_edition_key(publisher, thread_title, start_year);
    let Some(key) = series_key else {
        return Ok(None);
    };
    let row = tx
        .query_opt(
            "SELECT id FROM global_comicvine_series_mappings WHERE edition_key = $1",
            &[&key],
        )
        .await
        .map_err(db::query_error)?;
    Ok(row.map(|r| r.get(0)))
}

/// Confirm path: write/update the global issue mapping. A disagreeing
/// confirmed global mapping is preserved and a conflict record is inserted;
/// confirm never overwrites an existing confirmed global mapping.
pub(crate) async fn write_global_issue_on_confirm(
    tx: &Transaction<'_>,
    user_id: i32,
    issue_id: i32,
    external_identity_id: i32,
    comicvine_issue_id: i32,
) -> Result<(), ApiError> {
    let (thread_title, issue_number) = global_issue_context(tx, user_id, issue_id).await?;
    let (publisher, start_year) = identity_metadata(tx, external_identity_id).await?;
    let Some(edition_key) = comicvine_global_identity::issue_edition_key(
        publisher.as_deref(),
        &thread_title,
        start_year,
        &issue_number,
    ) else {
        return Ok(());
    };
    // Serialize concurrent writers for this edition.
    tx.execute(
        "SELECT pg_advisory_xact_lock(hashtext($1)::bigint)",
        &[&edition_key],
    )
    .await
    .map_err(db::query_error)?;

    let existing: Option<(i32, i32, String)> = tx
        .query_opt(
            "SELECT id, external_identity_id, status              FROM global_comicvine_issue_mappings WHERE edition_key = $1",
            &[&edition_key],
        )
        .await
        .map_err(db::query_error)?
        .map(|r| (r.get(0), r.get(1), r.get(2)));

    let identity_key = crate::comicvine_global_identity::comicvine_issue_identity_key(
        &comicvine_issue_id.to_string(),
    );
    let publisher_key = crate::comicvine_global_identity::publisher_key(publisher.as_deref());
    let volume_key = crate::comicvine_global_identity::volume_run_key(&thread_title, start_year);
    let issue_number_key = crate::comicvine_global_identity::issue_number_key(&issue_number);
    let series_mapping_id =
        lookup_series_mapping_id(tx, publisher.as_deref(), &thread_title, start_year).await?;

    if let Some((existing_id, existing_ext, existing_status)) = existing {
        if existing_ext != external_identity_id {
            // Record competing evidence; preserve the winning mapping.
            tx.execute(
                "INSERT INTO global_comicvine_mapping_conflicts                     (mapping_kind, edition_key, winning_issue_mapping_id,                      competing_identity_key, competing_external_identity_id, reason,                      evidence_json, resolved_at, created_at)                  VALUES ('issue', $1, $2, $3, $4, 'conflicting_confirmation',                          '{}'::jsonb, NULL, now())                  ON CONFLICT (mapping_kind, edition_key, competing_identity_key) DO NOTHING",
                &[
                    &edition_key,
                    &existing_id,
                    &identity_key,
                    &external_identity_id,
                ],
            )
            .await
            .map_err(db::query_error)?;
        }
        // Do not overwrite a confirmed global mapping on confirm.
        if existing_status != "confirmed" {
            tx.execute(
                "UPDATE global_comicvine_issue_mappings                  SET identity_key = $2, external_identity_id = $3,                      series_mapping_id = COALESCE($4, series_mapping_id),                      publisher_key = $5, volume_key = $6, issue_number_key = $7,                      status = 'confirmed', provenance_source = 'user_confirmed',                      confidence = 1.0, updated_at = now()                  WHERE id = $1",
                &[
                    &existing_id,
                    &identity_key,
                    &external_identity_id,
                    &series_mapping_id,
                    &publisher_key,
                    &volume_key,
                    &issue_number_key,
                ],
            )
            .await
            .map_err(db::query_error)?;
        }
    } else {
        tx.execute(
            "INSERT INTO global_comicvine_issue_mappings                 (identity_key, external_identity_id, edition_key, series_mapping_id,                  publisher_key, volume_key, issue_number_key, status,                  provenance_source, confidence, evidence_json, created_at, updated_at)              VALUES ($1, $2, $3, $4, $5, $6, $7, 'confirmed',                      'user_confirmed', 1.0, '{}'::jsonb, now(), now())              ON CONFLICT (external_identity_id) DO UPDATE SET                  edition_key = EXCLUDED.edition_key,                  identity_key = EXCLUDED.identity_key,                  updated_at = now()",
            &[
                &identity_key,
                &external_identity_id,
                &edition_key,
                &series_mapping_id,
                &publisher_key,
                &volume_key,
                &issue_number_key,
            ],
        )
        .await
        .map_err(db::query_error)?;
    }

    // Link the personal issue to the canonical global mapping.
    let mapping_id: i32 = tx
        .query_one(
            "SELECT id FROM global_comicvine_issue_mappings WHERE edition_key = $1",
            &[&edition_key],
        )
        .await
        .map_err(db::query_error)?
        .get(0);
    tx.execute(
        "UPDATE issues SET global_issue_mapping_id = $1 WHERE id = $2",
        &[&mapping_id, &issue_id],
    )
    .await
    .map_err(db::query_error)?;
    Ok(())
}

/// Replace path: overwrite the global mapping with the new identity (correction),
/// recording a conflict for the previous identity. Caller must enforce authority.
pub(crate) async fn write_global_issue_on_replace(
    tx: &Transaction<'_>,
    user_id: i32,
    issue_id: i32,
    old_external_identity_id: Option<i32>,
    new_external_identity_id: i32,
    comicvine_issue_id: i32,
) -> Result<(), ApiError> {
    let (thread_title, issue_number) = global_issue_context(tx, user_id, issue_id).await?;
    let (publisher, start_year) = identity_metadata(tx, new_external_identity_id).await?;
    let Some(edition_key) = comicvine_global_identity::issue_edition_key(
        publisher.as_deref(),
        &thread_title,
        start_year,
        &issue_number,
    ) else {
        return Ok(());
    };
    tx.execute(
        "SELECT pg_advisory_xact_lock(hashtext($1)::bigint)",
        &[&edition_key],
    )
    .await
    .map_err(db::query_error)?;

    let existing: Option<(i32, i32)> = tx
        .query_opt(
            "SELECT id, external_identity_id FROM global_comicvine_issue_mappings WHERE edition_key = $1",
            &[&edition_key],
        )
        .await
        .map_err(db::query_error)?
        .map(|r| (r.get(0), r.get(1)));

    let identity_key = crate::comicvine_global_identity::comicvine_issue_identity_key(
        &comicvine_issue_id.to_string(),
    );
    let publisher_key = crate::comicvine_global_identity::publisher_key(publisher.as_deref());
    let volume_key = crate::comicvine_global_identity::volume_run_key(&thread_title, start_year);
    let issue_number_key = crate::comicvine_global_identity::issue_number_key(&issue_number);
    let series_mapping_id =
        lookup_series_mapping_id(tx, publisher.as_deref(), &thread_title, start_year).await?;

    if let Some((existing_id, existing_ext)) = existing {
        if existing_ext != new_external_identity_id {
            // Record the previous identity as competing evidence.
            let competing_identity_key = if let Some(old) = old_external_identity_id {
                // find its external id string
                old.to_string()
            } else {
                existing_ext.to_string()
            };
            // Use identity key of existing mapping's external identity.
            let existing_identity_key: String = tx
                .query_one(
                    "SELECT identity_key FROM global_comicvine_issue_mappings WHERE id = $1",
                    &[&existing_id],
                )
                .await
                .map_err(db::query_error)?
                .get(0);
            tx.execute(
                "INSERT INTO global_comicvine_mapping_conflicts                     (mapping_kind, edition_key, winning_issue_mapping_id,                      competing_identity_key, competing_external_identity_id, reason,                      evidence_json, resolved_at, created_at)                  VALUES ('issue', $1, $2, $3, $4, 'conflicting_confirmation',                          '{}'::jsonb, NULL, now())                  ON CONFLICT (mapping_kind, edition_key, competing_identity_key) DO NOTHING",
                &[
                    &edition_key,
                    &existing_id,
                    &existing_identity_key,
                    &existing_ext,
                ],
            )
            .await
            .map_err(db::query_error)?;
            let _ = competing_identity_key;
        }
        tx.execute(
            "UPDATE global_comicvine_issue_mappings              SET identity_key = $2, external_identity_id = $3,                  series_mapping_id = COALESCE($4, series_mapping_id),                  publisher_key = $5, volume_key = $6, issue_number_key = $7,                  status = 'confirmed', provenance_source = 'user_confirmed',                  confidence = 1.0, updated_at = now()              WHERE id = $1",
            &[
                &existing_id,
                &identity_key,
                &new_external_identity_id,
                &series_mapping_id,
                &publisher_key,
                &volume_key,
                &issue_number_key,
            ],
        )
        .await
        .map_err(db::query_error)?;
    } else {
        tx.execute(
            "INSERT INTO global_comicvine_issue_mappings                 (identity_key, external_identity_id, edition_key, series_mapping_id,                  publisher_key, volume_key, issue_number_key, status,                  provenance_source, confidence, evidence_json, created_at, updated_at)              VALUES ($1, $2, $3, $4, $5, $6, $7, 'confirmed',                      'user_confirmed', 1.0, '{}'::jsonb, now(), now())",
            &[
                &identity_key,
                &new_external_identity_id,
                &edition_key,
                &series_mapping_id,
                &publisher_key,
                &volume_key,
                &issue_number_key,
            ],
        )
        .await
        .map_err(db::query_error)?;
    }

    let mapping_id: i32 = tx
        .query_one(
            "SELECT id FROM global_comicvine_issue_mappings WHERE edition_key = $1",
            &[&edition_key],
        )
        .await
        .map_err(db::query_error)?
        .get(0);
    tx.execute(
        "UPDATE issues SET global_issue_mapping_id = $1 WHERE id = $2",
        &[&mapping_id, &issue_id],
    )
    .await
    .map_err(db::query_error)?;
    Ok(())
}

/// Remove path: mark the global mapping unresolved.
pub(crate) async fn write_global_issue_on_remove(
    tx: &Transaction<'_>,
    user_id: i32,
    issue_id: i32,
    identity_id: Option<i32>,
) -> Result<(), ApiError> {
    let Some(identity_id) = identity_id else {
        return Ok(());
    };

    let (thread_title, issue_number) = global_issue_context(tx, user_id, issue_id).await?;
    let (publisher, start_year) = identity_metadata(tx, identity_id).await?;
    let Some(edition_key) = comicvine_global_identity::issue_edition_key(
        publisher.as_deref(),
        &thread_title,
        start_year,
        &issue_number,
    ) else {
        return Ok(());
    };
    tx.execute(
        "SELECT pg_advisory_xact_lock(hashtext($1)::bigint)",
        &[&edition_key],
    )
    .await
    .map_err(db::query_error)?;
    tx.execute(
        "UPDATE global_comicvine_issue_mappings          SET status = 'unresolved', confidence = NULL, updated_at = now()          WHERE edition_key = $1",
        &[&edition_key],
    )
    .await
    .map_err(db::query_error)?;
    tx.execute(
        "UPDATE issues SET global_issue_mapping_id = NULL WHERE id = $1",
        &[&issue_id],
    )
    .await
    .map_err(db::query_error)?;
    Ok(())
}

pub(crate) async fn ensure_overwrite_authority(
    tx: &Transaction<'_>,
    user_id: i32,
    issue_id: i32,
    old_identity_id: Option<i32>,
) -> Result<(), ApiError> {
    let (thread_title, issue_number) = global_issue_context(tx, user_id, issue_id)
        .await
        .unwrap_or_default();
    if thread_title.is_empty() {
        return Ok(());
    }
    let meta = if let Some(old_id) = old_identity_id {
        identity_metadata(tx, old_id).await.unwrap_or((None, None))
    } else {
        (None, None)
    };
    if let Some(edition_key) = crate::comicvine_global_identity::issue_edition_key(
        meta.0.as_deref(),
        &thread_title,
        meta.1,
        &issue_number,
    ) {
        let existing_status: Option<String> = tx
            .query_opt(
                "SELECT status FROM global_comicvine_issue_mappings WHERE edition_key = $1",
                &[&edition_key],
            )
            .await
            .map_err(db::query_error)?
            .map(|r| r.get(0));
        if existing_status.as_deref() == Some("confirmed") {
            let is_admin = user_is_admin_tx(tx, user_id).await?;
            let has_personal = has_personal_confirmed_mapping(tx, issue_id).await?;
            if !is_admin && !has_personal {
                return Err(ApiError::Forbidden(
                    "Only global mapping administrators may overwrite a trusted global mapping"
                        .to_owned(),
                ));
            }
        }
    }
    Ok(())
}
