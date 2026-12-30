//! Ambient gallery: bounded, reader-owned cover reference pool.
//!
//! `GET /api/v2/ambientCovers` returns a bounded page of stored cover
//! references for issues the viewer has read or rated. It is read-only, owner
//! scoped by construction, independent of the creator leaderboard, and needs
//! no migrations, provider calls, per-issue reads, or cover binary downloads.
//! Every request runs a single set-backed SQL statement against durable rows.

use crate::{auth::AuthenticatedUser, db, ApiError, AppState};
use axum::{
    extract::{Query, State},
    Json,
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use utoipa::ToSchema;

mod filters;
#[cfg(test)]
mod index_path_tests;
mod openapi;
mod sql;

pub use openapi::AmbientCoverPoolApi;

use filters::{encode_cursor, normalize};

/// Maximum references returned on one page.
pub const MAX_PAGE: i64 = 64;
/// Default references returned on one page.
pub const DEFAULT_PAGE: i64 = 24;

/// Query contract for `GET /api/v2/ambientCovers`.
#[derive(Debug, Default, Deserialize)]
pub struct CoverPoolQuery {
    /// Maximum references per page, clamped to `1..=64`.
    pub limit: Option<i64>,
    /// Stable shuffle seed. Defaults to zero; continuation inherits its seed.
    pub seed: Option<u64>,
    /// Opaque continuation cursor from an earlier page.
    pub page_token: Option<String>,
}

/// One compact cover reference: a distinct owned issue and its normalized URL.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct CoverRef {
    pub issue_id: i32,
    pub issue_number: String,
    /// Stored provider cover URL, normalized by the shared cover projection.
    pub image_url: String,
}

/// Response for `GET /api/v2/ambientCovers`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct CoverPoolResponse {
    pub items: Vec<CoverRef>,
    pub next_page_token: Option<String>,
}

/// `GET /api/v2/ambientCovers` — bounded page of owner-scoped cover refs.
pub async fn cover_pool(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Query(query): Query<CoverPoolQuery>,
) -> Result<Json<CoverPoolResponse>, ApiError> {
    let normalized = normalize(&query)?;
    // Fetch one extra row so continuation is proven, not guessed. The reader
    // never sees the extra row.
    let fetch_limit = normalized.limit + 1;
    let mut connection = db::checkout(&state).await?;
    // The planner prices this multi-CTE cover pool above its real cost, so a
    // production-shaped library can trigger JIT compilation and blow the 10s
    // request deadline (#8294). `SET LOCAL` keeps the setting inside this read
    // transaction, so it never reaches the pooled connection.
    let transaction = connection.transaction().await.map_err(db::query_error)?;
    transaction
        .batch_execute("SET LOCAL jit = off")
        .await
        .map_err(db::query_error)?;
    let rows = transaction
        .query(
            &*sql::COVER_POOL_SQL,
            &[
                &user.id(),
                &normalized.after_id,
                &fetch_limit,
                &normalized.seed.to_string(),
            ],
        )
        .await
        .map_err(db::query_error)?;
    transaction.commit().await.map_err(db::query_error)?;

    let has_more = rows.len() > normalized.limit as usize;
    let items: Vec<CoverRef> = rows
        .iter()
        .take(normalized.limit as usize)
        .map(|row| CoverRef {
            issue_id: row.get("issue_id"),
            issue_number: row.get("issue_number"),
            image_url: row.get("image_url"),
        })
        .collect();
    let next_page_token = if has_more && !items.is_empty() {
        Some(encode_cursor(
            normalized.seed,
            items[items.len() - 1].issue_id,
        ))
    } else {
        None
    };
    Ok(Json(CoverPoolResponse {
        items,
        next_page_token,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_limit_is_clamped_to_the_bounded_range() {
        let query = CoverPoolQuery {
            limit: Some(i64::MAX),
            ..CoverPoolQuery::default()
        };
        assert_eq!(normalize(&query).unwrap().limit, MAX_PAGE);
        let query = CoverPoolQuery {
            limit: Some(-5),
            ..CoverPoolQuery::default()
        };
        assert_eq!(normalize(&query).unwrap().limit, 1);
        let query = CoverPoolQuery::default();
        assert_eq!(normalize(&query).unwrap().limit, DEFAULT_PAGE);
    }

    #[test]
    fn contract_publishes_compact_ref_fields_only() {
        let document = serde_json::to_value(crate::openapi::canonical_openapi()).unwrap();
        let schema = &document["components"]["schemas"]["CoverRef"];
        let properties = schema["properties"].as_object().unwrap();
        for name in ["issue_id", "issue_number", "image_url"] {
            assert!(
                properties.get(name).is_some(),
                "missing {name} in cover ref contract"
            );
        }
        let required: Vec<&str> = schema["required"]
            .as_array()
            .map(|items| items.iter().filter_map(serde_json::Value::as_str).collect())
            .unwrap_or_default();
        assert_eq!(required, &["issue_id", "issue_number", "image_url"]);
    }
}
