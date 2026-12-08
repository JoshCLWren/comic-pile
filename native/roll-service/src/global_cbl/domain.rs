//! Domain rules and transactions for shared global CBL definitions.
//!
//! Handlers are thin: they authenticate, delegate here, and translate the
//! result into an HTTP response. All SQL is written through the shared
//! helpers in `crate::db`.

use crate::global_cbl::participation;
use crate::{auth::AuthenticatedUser, db, ApiError, AppState};
use axum::{
    extract::{Path, State},
    http::StatusCode,
    Json,
};
use std::sync::Arc;
use tokio_postgres::Transaction;

/// `GET /api/v2/globalCblDefinitions` — discovery list for the calling reader.
pub async fn list_global_cbl_definitions(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
) -> Result<Json<Vec<crate::global_cbl::api::GlobalCblDefinitionListItem>>, ApiError> {
    let conn = db::checkout(&state).await?;
    let rows = conn
        .query(
            "SELECT d.id, d.definition_key, d.name, d.description, d.mode,
                    d.updated_at::text,
                    (d.source_cbl_source_list_id IS NOT NULL) AS source_backed,
                    (
                        SELECT sl.name
                        FROM public.cbl_source_lists sl
                        JOIN public.global_cbl_definition_source_links slink
                          ON slink.cbl_source_list_id = sl.id
                         AND slink.definition_id = d.id
                        LIMIT 1
                    ) AS source_name,
                    EXISTS (
                        SELECT 1
                        FROM public.global_cbl_definition_adoptions a
                        WHERE a.definition_id = d.id
                          AND a.user_id = $1
                    ) AS adopted_by_me
             FROM public.global_cbl_definitions d
             ORDER BY lower(d.name), d.id",
            &[&user.id()],
        )
        .await
        .map_err(db::query_error)?;
    Ok(Json(
        rows.iter()
            .map(|row| crate::global_cbl::api::GlobalCblDefinitionListItem {
                id: row.get(0),
                definition_key: row.get(1),
                name: row.get(2),
                description: row.get(3),
                mode: row.get(4),
                updated_at: row.get(5),
                source_backed: row.get(6),
                source_name: row.get(7),
                adopted_by_me: row.get(8),
            })
            .collect(),
    ))
}

/// `GET /api/v2/globalCblDefinitions/{definition_id}` — full definition detail.
pub async fn get_global_cbl_definition(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Path(definition_id): Path<i32>,
) -> Result<Json<crate::global_cbl::api::GlobalCblDefinitionDetail>, ApiError> {
    let conn = db::checkout(&state).await?;
    let row = conn
        .query_opt(
            "SELECT d.id, d.definition_key, d.name, d.description, d.mode,
                    d.authority_user_id, d.updated_at::text,
                    a.id AS my_adoption_id,
                    a.custom_cbl_list_id AS my_adoption_list_id,
                    a.adopted_at::text AS my_adoption_adopted_at
             FROM public.global_cbl_definitions d
             LEFT JOIN public.global_cbl_definition_adoptions a
               ON a.definition_id = d.id AND a.user_id = $2
             WHERE d.id = $1",
            &[&definition_id, &user.id()],
        )
        .await
        .map_err(db::query_error)?;
    let Some(row) = row else {
        return Err(ApiError::NotFound("Definition not found".to_string()));
    };

    let entries = load_definition_entries(&conn, definition_id, user.id()).await?;
    let source_links = load_definition_source_links(&conn, definition_id).await?;

    let my_adoption =
        row.get::<_, Option<i32>>(7)
            .map(|_| crate::global_cbl::api::GlobalCblAdoptionView {
                id: row.get(7),
                custom_cbl_list_id: row.get(8),
                adopted_at: row.get(9),
            });

    Ok(Json(crate::global_cbl::api::GlobalCblDefinitionDetail {
        id: row.get(0),
        definition_key: row.get(1),
        name: row.get(2),
        description: row.get(3),
        mode: row.get(4),
        authority_user_id: row.get(5),
        my_adoption,
        revision: row.get(6),
        entries,
        source_links,
    }))
}

/// `POST /api/v2/globalCblDefinitions/{definition_id}/adoptions`
pub async fn adopt_global_cbl_definition(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Path(definition_id): Path<i32>,
    Json(_request): Json<crate::global_cbl::api::AdoptGlobalCblDefinitionRequest>,
) -> Result<
    (
        StatusCode,
        Json<crate::global_cbl::api::AdoptGlobalCblDefinitionResponse>,
    ),
    ApiError,
> {
    let mut conn = db::checkout(&state).await?;
    let tx = conn
        .build_transaction()
        .isolation_level(tokio_postgres::IsolationLevel::ReadCommitted)
        .start()
        .await
        .map_err(db::query_error)?;

    // Lock the canonical definition first: concurrent adoptions and edits for
    // the same definition then serialize deterministically.
    let (_authority_user_id, definition_name, definition_mode) =
        participation::lock_definition(&tx, definition_id).await?;

    // Idempotent: a reader may adopt a definition once.
    let existing = adoption_for_user(&tx, definition_id, user.id()).await?;
    if existing.is_some() {
        tx.rollback().await.map_err(db::query_error)?;
        return Err(ApiError::Conflict(
            "Reader already adopted this definition".to_string(),
        ));
    }

    // Personal participation list for this adoption. Authored metadata is
    // authoritative and re-applied by the projection below.
    let mode = validate_mode(Some(&definition_mode))?;
    let list_row = tx
        .query_one(
            "INSERT INTO public.custom_cbl_lists
               (user_id, name, description, mode, created_at, updated_at)
             VALUES ($1,$2,$3,$4,NOW(),NOW())
             RETURNING id, created_at::text, updated_at::text",
            &[&user.id(), &definition_name, &Option::<String>::None, &mode],
        )
        .await
        .map_err(db::query_error)?;
    let custom_cbl_list_id: i32 = list_row.get(0);

    // The adoption record itself.
    let adoption_row = tx
        .query_one(
            "INSERT INTO public.global_cbl_definition_adoptions
               (definition_id, user_id, custom_cbl_list_id, adopted_at)
             VALUES ($1,$2,$3,NOW())
             RETURNING id, adopted_at::text",
            &[&definition_id, &user.id(), &custom_cbl_list_id],
        )
        .await
        .map_err(db::query_error)?;
    let adoption_id: i32 = adoption_row.get(0);
    let adopted_at: String = adoption_row.get(1);

    // Participation projection: map authored entries to the reader's own
    // issues and record unresolved entries as durable reader-specific pending
    // references. Every adopter is re-synchronized in deterministic order, which
    // preserves each reader's personal skipped/overlap state.
    participation::sync_definition_into_adoptions(&tx, definition_id).await?;
    let (mapped_count, unresolved_count) =
        participation::participation_counts(&tx, custom_cbl_list_id).await?;

    tx.commit().await.map_err(db::query_error)?;

    Ok((
        StatusCode::CREATED,
        Json(crate::global_cbl::api::AdoptGlobalCblDefinitionResponse {
            definition_id,
            adoption: crate::global_cbl::api::GlobalCblAdoptionView {
                id: adoption_id,
                custom_cbl_list_id,
                adopted_at,
            },
            participation: crate::global_cbl::api::GlobalCblParticipationView {
                definition_id,
                adoption_id,
                custom_cbl_list_id,
                mapped_entry_count: mapped_count,
                unresolved_count,
            },
        }),
    ))
}

/// `DELETE /api/v2/globalCblDefinitions/{definition_id}/adoptions`
pub async fn remove_global_cbl_adoption(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Path(definition_id): Path<i32>,
) -> Result<Json<crate::global_cbl::api::RemoveGlobalCblAdoptionResponse>, ApiError> {
    let mut conn = db::checkout(&state).await?;
    let tx = conn
        .build_transaction()
        .isolation_level(tokio_postgres::IsolationLevel::ReadCommitted)
        .start()
        .await
        .map_err(db::query_error)?;

    // Lock the definition so a concurrent edit cannot re-project this list
    // between removal and commit.
    participation::lock_definition(&tx, definition_id).await?;

    let adoption = adoption_for_user(&tx, definition_id, user.id()).await?;
    let Some(adoption) = adoption else {
        tx.rollback().await.map_err(db::query_error)?;
        return Err(ApiError::NotFound("Adoption not found".to_string()));
    };
    let custom_cbl_list_id: i32 = adoption.custom_cbl_list_id;

    // Undo the reader's participation projection, then the adoption and list.
    participation::unproject_from_list(&tx, custom_cbl_list_id).await?;
    tx.execute(
        "DELETE FROM public.custom_cbl_lists WHERE id = $1 AND user_id = $2",
        &[&custom_cbl_list_id, &user.id()],
    )
    .await
    .map_err(db::query_error)?;
    tx.execute(
        "DELETE FROM public.global_cbl_definition_adoptions WHERE id = $1",
        &[&adoption.id],
    )
    .await
    .map_err(db::query_error)?;

    tx.commit().await.map_err(db::query_error)?;
    Ok(Json(
        crate::global_cbl::api::RemoveGlobalCblAdoptionResponse {
            definition_id,
            removed: true,
        },
    ))
}

/// `PATCH /api/v2/globalCblDefinitions/{definition_id}` — author-only edit
/// with optimistic concurrency on the definition revision.
pub async fn edit_global_cbl_definition(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Path(definition_id): Path<i32>,
    Json(request): Json<crate::global_cbl::api::EditGlobalCblDefinitionRequest>,
) -> Result<Json<crate::global_cbl::api::EditGlobalCblDefinitionResponse>, ApiError> {
    let mut conn = db::checkout(&state).await?;
    let tx = conn
        .build_transaction()
        .isolation_level(tokio_postgres::IsolationLevel::ReadCommitted)
        .start()
        .await
        .map_err(db::query_error)?;

    // Lock the definition first; the participation projection later locks the
    // affected readers in deterministic order.
    let (authority_user_id, current_name, current_mode) =
        participation::lock_definition(&tx, definition_id).await?;
    if authority_user_id != user.id() {
        tx.rollback().await.map_err(db::query_error)?;
        return Err(ApiError::Forbidden(
            "Only the definition author may edit".to_string(),
        ));
    }

    let current_revision: String = tx
        .query_one(
            "SELECT updated_at::text FROM public.global_cbl_definitions WHERE id = $1",
            &[&definition_id],
        )
        .await
        .map_err(db::query_error)?
        .get(0);
    let expected = request.expected_revision.as_deref().unwrap_or("");
    if expected.is_empty() || expected != current_revision {
        tx.rollback().await.map_err(db::query_error)?;
        return Err(ApiError::Conflict("Stale expected revision".to_string()));
    }

    let name = request
        .name
        .as_deref()
        .map(validate_name)
        .transpose()?
        .unwrap_or_else(|| current_name.clone());
    let description = request.description;
    let mode = request
        .mode
        .as_deref()
        .map(|m| validate_mode(Some(m)))
        .transpose()?
        .unwrap_or_else(|| current_mode.clone());

    let row = tx
        .query_one(
            "UPDATE public.global_cbl_definitions
             SET name = $2, description = $3, mode = $4, updated_at = clock_timestamp()
             WHERE id = $1
             RETURNING id, name, description, mode, updated_at::text",
            &[&definition_id, &name, &description, &mode],
        )
        .await
        .map_err(db::query_error)?;

    // Propagate authored name, description, mode, order, checkpoints and gates
    // into every adopter's personal list, preserving personal skipped/overlap
    // state.
    participation::sync_definition_into_adoptions(&tx, definition_id).await?;

    tx.commit().await.map_err(db::query_error)?;

    Ok(Json(
        crate::global_cbl::api::EditGlobalCblDefinitionResponse {
            id: row.get(0),
            name: row.get(1),
            description: row.get(2),
            mode: row.get(3),
            revision: row.get(4),
        },
    ))
}

// ---------------------------------------------------------------------------
// Domain helpers
// ---------------------------------------------------------------------------

fn validate_name(name: &str) -> Result<String, ApiError> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 200 {
        return Err(ApiError::BadRequest(
            "Definition name must be between 1 and 200 characters".to_string(),
        ));
    }
    Ok(name.to_string())
}

fn validate_mode(mode: Option<&str>) -> Result<String, ApiError> {
    match mode.unwrap_or("loose") {
        "strict" => Ok("strict".to_string()),
        "loose" => Ok("loose".to_string()),
        other => Err(ApiError::BadRequest(format!(
            "mode must be strict or loose, got {other:?}"
        ))),
    }
}

/// The caller's adoption of a definition, if any.
async fn adoption_for_user(
    tx: &Transaction<'_>,
    definition_id: i32,
    user_id: i32,
) -> Result<Option<crate::global_cbl::api::GlobalCblAdoptionView>, ApiError> {
    let row = tx
        .query_opt(
            "SELECT id, custom_cbl_list_id, adopted_at::text
             FROM public.global_cbl_definition_adoptions
             WHERE definition_id = $1 AND user_id = $2",
            &[&definition_id, &user_id],
        )
        .await
        .map_err(db::query_error)?;
    Ok(
        row.map(|row| crate::global_cbl::api::GlobalCblAdoptionView {
            id: row.get(0),
            custom_cbl_list_id: row.get(1),
            adopted_at: row.get(2),
        }),
    )
}

/// Load authored entries of a definition resolved against the calling reader's
/// own issues, flagging unresolved references.
async fn load_definition_entries(
    conn: &deadpool_postgres::Object,
    definition_id: i32,
    user_id: i32,
) -> Result<Vec<crate::global_cbl::api::GlobalCblDefinitionEntry>, ApiError> {
    let rows = conn
        .query(
            "SELECT
                 e.position,
                 m.reader_issue_id,
                 e.external_issue_identity_id,
                 COALESCE(i.issue_number, ur.issue_number) AS issue_number,
                 COALESCE(t.title, ur.series_name) AS series_name,
                 e.is_checkpoint, e.checkpoint_target_issue_ids::text, e.gate
             FROM public.global_cbl_definition_entries e
             LEFT JOIN LATERAL (
                 SELECT COALESCE(
                     (
                         SELECT map.issue_id
                         FROM public.issue_external_identity_mappings map
                         JOIN public.issues mi ON mi.id = map.issue_id
                         JOIN public.threads mt ON mt.id = mi.thread_id
                         WHERE e.external_issue_identity_id IS NOT NULL
                           AND map.external_identity_id = e.external_issue_identity_id
                           AND map.status = 'confirmed'
                           AND mt.user_id = $2
                         ORDER BY map.id
                         LIMIT 1
                     ),
                     (
                         SELECT own.id
                         FROM public.issues own
                         JOIN public.threads ot ON ot.id = own.thread_id
                         WHERE own.id = e.issue_id
                           AND ot.user_id = $2
                         LIMIT 1
                     )
                 ) AS reader_issue_id
             ) m ON TRUE
             LEFT JOIN public.issues i ON i.id = m.reader_issue_id
             LEFT JOIN public.threads t ON t.id = i.thread_id
             LEFT JOIN LATERAL (
                 SELECT ur.issue_number, ur.series_name
                 FROM public.global_cbl_definition_unresolved_references ur
                 WHERE ur.definition_id = e.definition_id
                   AND ur.position = e.position
                 ORDER BY ur.id
                 LIMIT 1
             ) ur ON TRUE
             WHERE e.definition_id = $1
             ORDER BY e.position, e.id",
            &[&definition_id, &user_id],
        )
        .await
        .map_err(db::query_error)?;
    Ok(rows
        .iter()
        .map(|row| crate::global_cbl::api::GlobalCblDefinitionEntry {
            position: row.get(0),
            issue_id: row.get(1),
            external_issue_identity_id: row.get(2),
            series_name: row.get(4),
            issue_number: row.get(3),
            is_checkpoint: row.get(5),
            checkpoint_target_issue_ids: serde_json::from_str::<Vec<i32>>(&row.get::<_, String>(6))
                .unwrap_or_default(),
            gate: row.get(7),
            resolved: row.get::<_, Option<i32>>(1).is_some(),
        })
        .collect())
}

async fn load_definition_source_links(
    conn: &deadpool_postgres::Object,
    definition_id: i32,
) -> Result<Vec<crate::global_cbl::api::GlobalCblDefinitionSourceLink>, ApiError> {
    let rows = conn
        .query(
            "SELECT cbl_source_list_id, source_revision_sha, source_content_hash
             FROM public.global_cbl_definition_source_links
             WHERE definition_id = $1
             ORDER BY cbl_source_list_id",
            &[&definition_id],
        )
        .await
        .map_err(db::query_error)?;
    Ok(rows
        .iter()
        .map(
            |row| crate::global_cbl::api::GlobalCblDefinitionSourceLink {
                cbl_source_list_id: row.get(0),
                source_revision_sha: row.get(1),
                source_content_hash: row.get(2),
            },
        )
        .collect())
}
