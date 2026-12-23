//! Adoption lifecycle for global CBL definitions (#6288): adopt creates
//! only the caller's participation; removing an adoption deletes only that
//! participation. Lock order: definition (FOR SHARE), then the per-reader
//! advisory lock, then participation rows.

use crate::{
    auth::AuthenticatedUser,
    db,
    global_cbl::{
        domain::load_snapshot_for_participation,
        participation::{lock_reader, seed_participation},
    },
    reading_list::{graph_preflight, list_from_row, load_entries},
    ApiError, AppState,
};
use axum::http::StatusCode;
use std::sync::Arc;
use tokio_postgres::Transaction;

/// Result of an adopt call: the participation list projected in-transaction.
pub(crate) struct AdoptionOutcome {
    pub adoption_id: i32,
    pub already_adopted: bool,
    pub participation: crate::reading_list::ReadingList,
}

fn not_found() -> ApiError {
    ApiError::NotFound("Global CBL definition not found".to_string())
}

async fn load_participation_in_tx(
    tx: &Transaction<'_>,
    user_id: i32,
    list_id: i32,
) -> Result<crate::reading_list::ReadingList, ApiError> {
    let row = tx
        .query_one(
            concat!(
                r#"SELECT l.id, l.name, l.description, l.mode, l.created_at::text, l.updated_at::text,
                      (SELECT count(*)::int FROM custom_cbl_entries e WHERE e.list_id = l.id),
                      COALESCE(sl.list_version, 0), sl.source_revision_sha,
                      sl.source_content_hash, "#,
                include_str!("../source_link_selections_text.sql"),
                ", ",
                include_str!("../source_link_overlap_text.sql"),
                r#"
               FROM custom_cbl_lists l
               LEFT JOIN custom_cbl_source_links sl
                      ON sl.custom_cbl_list_id = l.id AND sl.user_id = l.user_id
               WHERE l.id = $1 AND l.user_id = $2"#
            ),
            &[&list_id, &user_id],
        )
        .await
        .map_err(db::query_error)?;
    let tuple = (
        row.get(0),
        row.get(1),
        row.get(2),
        row.get(3),
        row.get(4),
        row.get(5),
        row.get(6),
        row.get(7),
        row.get(8),
        row.get(9),
        row.get(10),
        row.get(11),
    );
    let entries = load_entries(tx, list_id).await?;
    let pending_row = tx
        .query_one(
            "SELECT count(*)::int FROM global_cbl_definition_unresolved_references ur \
             JOIN mapping_evidence me ON me.unresolved_reference_id = ur.id \
             WHERE ur.custom_cbl_list_id = $1 AND me.scope = 'adopter_participation'",
            &[&list_id],
        )
        .await
        .map_err(db::query_error)?;
    let pending: i32 = pending_row.get(0);
    let warnings = if pending > 0 {
        vec![format!(
            "{pending} definition entr{} could not be mapped to your issues and {} recorded as pending references",
            if pending == 1 { "y" } else { "ies" },
            if pending == 1 { "is" } else { "are" }
        )]
    } else {
        Vec::new()
    };
    Ok(list_from_row(tuple, user_id, entries, warnings))
}

/// Adopt a shared definition: create only the caller's participation list,
/// adoption link, and (for source-backed definitions) source link, mapped
/// to the caller's own issues. Idempotent per caller + definition: a repeat
/// adopt returns the existing participation unchanged. Lock order is
/// definition (FOR SHARE) before the per-reader advisory lock, matching the
/// edit path's definition-first order.
pub(crate) async fn adopt_definition(
    state: &Arc<AppState>,
    user: AuthenticatedUser,
    definition_id: i32,
) -> Result<AdoptionOutcome, ApiError> {
    let mut connection = db::checkout(state).await?;
    let tx = connection
        .build_transaction()
        .isolation_level(tokio_postgres::IsolationLevel::ReadCommitted)
        .start()
        .await
        .map_err(db::query_error)?;

    let header = tx
        .query_opt(
            "SELECT id, name, description, mode \
             FROM global_cbl_definitions WHERE id = $1 FOR SHARE",
            &[&definition_id],
        )
        .await
        .map_err(db::query_error)?;
    let header = header.ok_or_else(not_found)?;
    let name: String = header.get(1);
    let description: Option<String> = header.get(2);
    let definition_mode: String = header.get(3);

    lock_reader(&tx, user.id()).await?;

    let existing = tx
        .query_opt(
            "SELECT id, custom_cbl_list_id FROM global_cbl_definition_adoptions \
             WHERE definition_id = $1 AND user_id = $2 ORDER BY id LIMIT 1",
            &[&definition_id, &user.id()],
        )
        .await
        .map_err(db::query_error)?;
    if let Some(existing) = existing {
        let adoption_id: i32 = existing.get(0);
        let list_id: i32 = existing.get(1);
        let participation = load_participation_in_tx(&tx, user.id(), list_id).await?;
        tx.commit().await.map_err(db::query_error)?;
        return Ok(AdoptionOutcome {
            adoption_id,
            already_adopted: true,
            participation,
        });
    }

    // #7229: the reader's explicit preferred default governs future adoptions;
    // an unset preference keeps the #7227 contract that the definition's
    // authored mode seeds the adoption default. This runs only for a new
    // adoption: an existing personal list never reads template mode.
    let mode = crate::preferences::preferred_reading_list_mode(&tx, user.id())
        .await?
        .unwrap_or(definition_mode);

    let inserted = tx
        .query_one(
            "INSERT INTO custom_cbl_lists (user_id, name, description, mode, created_at, updated_at) \
             VALUES ($1, $2, $3, $4, NOW(), NOW()) RETURNING id",
            &[&user.id(), &name, &description, &mode],
        )
        .await
        .map_err(db::query_error)?;
    let list_id: i32 = inserted.get(0);
    let adoption = tx
        .query_one(
            "INSERT INTO global_cbl_definition_adoptions (definition_id, user_id, custom_cbl_list_id, adopted_at) \
             VALUES ($1, $2, $3, NOW()) RETURNING id",
            &[&definition_id, &user.id(), &list_id],
        )
        .await
        .map_err(db::query_error)?;
    let adoption_id: i32 = adoption.get(0);
    // Source-backed definitions carry provenance onto the participation via
    // the existing per-reader source-link contract.
    tx.execute(
        "INSERT INTO custom_cbl_source_links \
           (user_id, cbl_source_list_id, custom_cbl_list_id, source_revision_sha, \
            source_content_hash, created_at, updated_at, list_version) \
         SELECT $2, sl.cbl_source_list_id, $3, sl.source_revision_sha, \
                sl.source_content_hash, NOW(), NOW(), 0 \
         FROM global_cbl_definition_source_links sl \
         WHERE sl.definition_id = $1 ORDER BY sl.id LIMIT 1",
        &[&definition_id, &user.id(), &list_id],
    )
    .await
    .map_err(|error| {
        if error.as_db_error().and_then(|e| e.constraint())
            == Some("uq_custom_cbl_source_link_user_source")
        {
            ApiError::structured(
                StatusCode::CONFLICT,
                serde_json::json!({
                    "code": "duplicate_source",
                    "message": "This source is already in your Reading Lists."
                }),
            )
        } else {
            db::query_error(error)
        }
    })?;

    let snapshot = load_snapshot_for_participation(&tx, definition_id)
        .await?
        .ok_or_else(not_found)?;
    seed_participation(&tx, user.id(), list_id, &snapshot).await?;
    graph_preflight(&tx, user).await?;
    let participation = load_participation_in_tx(&tx, user.id(), list_id).await?;
    tx.commit().await.map_err(db::query_error)?;
    Ok(AdoptionOutcome {
        adoption_id,
        already_adopted: false,
        participation,
    })
}

/// Remove only the caller's adoption. The shared definition, its entries,
/// and every other reader's participation are untouched; the caller's
/// participation list (with its entries, overlap decisions, source link,
/// and pending references) cascades away with the adoption.
pub(crate) async fn remove_adoption(
    state: &Arc<AppState>,
    user: AuthenticatedUser,
    definition_id: i32,
    adoption_id: i32,
) -> Result<(), ApiError> {
    let mut connection = db::checkout(state).await?;
    let tx = connection
        .build_transaction()
        .isolation_level(tokio_postgres::IsolationLevel::ReadCommitted)
        .start()
        .await
        .map_err(db::query_error)?;

    let exists = tx
        .query_opt(
            "SELECT id FROM global_cbl_definitions WHERE id = $1 FOR SHARE",
            &[&definition_id],
        )
        .await
        .map_err(db::query_error)?;
    if exists.is_none() {
        return Err(not_found());
    }
    lock_reader(&tx, user.id()).await?;
    let adoption = tx
        .query_opt(
            "SELECT custom_cbl_list_id FROM global_cbl_definition_adoptions \
             WHERE id = $1 AND definition_id = $2 AND user_id = $3 FOR UPDATE",
            &[&adoption_id, &definition_id, &user.id()],
        )
        .await
        .map_err(db::query_error)?;
    let Some(adoption) = adoption else {
        return Err(ApiError::NotFound("Adoption not found".to_string()));
    };
    let list_id: i32 = adoption.get(0);
    if crate::reading_graph::write_guard::delete_list(&tx, user, list_id).await? == 0 {
        return Err(ApiError::NotFound("Adoption not found".into()));
    }
    tx.commit().await.map_err(db::query_error)?;
    Ok(())
}
