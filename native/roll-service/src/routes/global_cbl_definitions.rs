//! Route registration for the `global_cbl_definitions` family.
//!
//! Same-path native Rust handlers for the shared global CBL definition layer,
//! exposing the reconciliation view that tracks definition adoptions, conflicts,
//! unresolved references, and migration snapshots for all Reading Lists.
//!
//! API version is not implementation language; see AGENTS.md.

use axum::{
    extract::State,
    http::StatusCode,
    response::Json,
};
use serde::Serialize;
use std::sync::Arc;
use tracing::instrument;

use crate::{
    auth::AuthenticatedUser, db::checkout, ApiError, AppState,
};

// ============================================================================
// Response schemas
// ============================================================================

/// Reconciliation entry for a single custom CBL list.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct GlobalCBLDefinitionReconciliation {
    /// The custom CBL list ID.
    pub custom_cbl_list_id: i32,
    /// The user ID who owns the list.
    pub user_id: i32,
    /// The legacy list name.
    pub legacy_name: String,
    /// The shared definition ID (if adopted).
    pub definition_id: Option<i32>,
    /// The definition key (unique identifier).
    pub definition_key: String,
    /// The definition name.
    pub definition_name: String,
    /// The definition mode ('loose' or 'strict').
    pub definition_mode: String,
    /// The source CBL source list ID, if applicable.
    pub source_cbl_source_list_id: Option<i32>,
    /// The source revision SHA.
    pub source_revision_sha: Option<String>,
    /// The source content hash.
    pub source_content_hash: Option<String>,
    /// Whether this list is the authority list for its definition key.
    pub is_authority_list: bool,
    /// Whether an equivalent definition conflict exists.
    pub has_conflict: bool,
    /// Count of unresolved references for this definition.
    pub unresolved_reference_count: i64,
    /// The migration snapshot ID, if applicable.
    pub migration_snapshot_id: Option<i32>,
}

/// Query parameters for filtering the reconciliation view.
#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct ReconcileQueryParams {
    /// Filter by definition key prefix (e.g., "source_list:500").
    #[serde(default)]
    pub definition_key: Option<String>,
    /// Filter by definition mode ('loose' or 'strict').
    #[serde(default)]
    pub mode: Option<String>,
    /// Filter by whether the list is the authority.
    #[serde(default)]
    pub is_authority: Option<bool>,
}

/// Handler that returns the global CBL definition reconciliation view.
#[instrument(skip(state, _auth))]
pub async fn get_global_cbl_definition_reconciliation(
    State(state): State<Arc<AppState>>,
    _auth: AuthenticatedUser,
    Query(params): Query<ReconcileQueryParams>,
) -> Result<Json<Vec<GlobalCBLDefinitionReconciliation>>, ApiError> {
    let pool = checkout(&state).await?;

    let base_sql = r#"
    SELECT
        l.id AS custom_cbl_list_id,
        l.user_id,
        l.name AS legacy_name,
        a.definition_id,
        d.definition_key,
        d.name AS definition_name,
        d.mode AS definition_mode,
        d.source_cbl_source_list_id,
        d.source_revision_sha,
        d.source_content_hash,
        (d.authority_custom_cbl_list_id = l.id) AS is_authority_list,
        EXISTS (
            SELECT 1
            FROM public.global_cbl_definition_conflicts c
            WHERE c.losing_custom_cbl_list_id = l.id
        ) AS has_conflict,
        (
            SELECT COUNT(*)
            FROM public.global_cbl_definition_unresolved_references ur
            WHERE ur.definition_id = a.definition_id
        ) AS unresolved_reference_count,
        s.id AS migration_snapshot_id
    FROM public.custom_cbl_lists l
    LEFT JOIN public.global_cbl_definition_adoptions a
        ON a.custom_cbl_list_id = l.id
    LEFT JOIN public.global_cbl_definitions d
        ON d.id = a.definition_id
    LEFT JOIN public.global_cbl_migration_snapshots s
        ON s.custom_cbl_list_id = l.id
    WHERE TRUE
    "#;

    let mut final_sql = base_sql.to_string();
    let mut params: Vec<&(dyn tokio_postgres::types::ToSql + Sync)> = Vec::new();

    if let Some(ref key) = params.definition_key {
        final_sql.push_str(" AND d.definition_key LIKE $1 ");
        params.push((&*format!("%{}%", key.as_str() + "%")) as &dyn tokio_postgres::types::ToSql + Sync);
    }
    if let Some(ref mode) = params.mode {
        final_sql.push_str(" AND d.mode = $2 ");
        params.push(mode.as_str() as &dyn tokio_postgres::types::ToSql + Sync);
    }
    if let Some(is_auth) = params.is_authority {
        if *is_auth {
            final_sql.push_str(" AND d.authority_custom_cbl_list_id = l.id ");
        } else {
            final_sql.push_str(" AND d.authority_custom_cbl_list_id IS DISTINCT FROM l.id ");
        }
    }

    let rows = pool.query(&final_sql, &*params).await.map_err(|error| {
        tracing::error!(
            error_kind = crate::error_kind(&error),
            "global CBL definition reconciliation failed"
        );
        ApiError::Internal("Global CBL definition reconciliation failed".to_string())
    })?;

    let items: Vec<GlobalCBLDefinitionReconciliation> = rows
        .into_iter()
        .map(|row| GlobalCBLDefinitionReconciliation {
            custom_cbl_list_id: row.get(0),
            user_id: row.get(1),
            legacy_name: row.get(2),
            definition_id: row.get(3),
            definition_key: row.get(4),
            definition_name: row.get(5),
            definition_mode: row.get(6),
            source_cbl_source_list_id: row.get(7),
            source_revision_sha: row.get(8),
            source_content_hash: row.get(9),
            is_authority_list: row.get(10),
            has_conflict: row.get(11),
            unresolved_reference_count: row.get(12),
            migration_snapshot_id: row.get(13),
        })
        .collect();

    Ok(Json(items))
}

//! Inner router mounting the global CBL definitions routes.
pub(crate) fn mount(router: axum::Router<Arc<AppState>>) -> axum::Router<Arc<AppState>> {
    router.route(
        "/api/v2/global-cbl-definitions/reconciliation",
        axum::routing::get(get_global_cbl_definition_reconciliation),
    )
}