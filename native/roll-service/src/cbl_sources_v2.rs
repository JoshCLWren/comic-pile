//! Canonical owner-authenticated CBL source catalog resource (#5712, #5713).
//!
//! `GET /api/v2/cblSources` serves discovery and folder browse via `filter`,
//! `order_by`, `page_size` and `page_token`; `/{source_id}` is the read-only Get
//! and `/api/v2/cblOccurrences` resolves exact Comic Vine issue occurrences.
//! `POST /api/v2/cblSources:compare` (AIP-136 custom method) ranks shared sources
//! by distinct coverage and relative order for input Comic Vine issue IDs.
//! There is no `browse`, `by-*` or `issue-identity` action path, same-path v1
//! port or feature flag. Only shared catalog tables and public external
//! identities are read, so no private reader list can leak.
//!
//! `page_token` is an opaque cursor replay-checked against the filter, ordering,
//! page size and limit before it can affect an offset.

use crate::issue_identity;
use crate::{auth::AuthenticatedUser, cbl_catalog, db, ApiError, AppState};
use std::sync::Arc;

mod filter;
pub(crate) mod loaders;
pub mod openapi;
#[cfg(test)]
mod tests;

use axum::{
    extract::{Path, Query, State},
    Json,
};
use filter::{
    encode_cursor, occurrence_cursor, order_by_sql, page_offset, parse_bounded_int,
    parse_nonnegative_int, parse_occurrence_filter, parse_order_by, parse_source_filter,
    source_cursor, OccurrencePageCursor, SourceFilter, SourcePageCursor, DEFAULT_PAGE_SIZE,
    MAX_OCCURRENCE_PAGE_SIZE, MAX_PAGE_SIZE,
};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// One root-through-folder breadcrumb.
pub use cbl_catalog::CBLBreadcrumb;
/// One item in a shared catalog page. Field-for-field identical to the
/// discovery item the browser already renders.
pub use cbl_catalog::CBLCatalogListItem;
/// One immediate child folder of a shared catalog folder.
pub use cbl_catalog::CBLSourceFolder;

/// One bounded page of the shared source collection.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct ListCblSourcesResponse {
    pub scope: String,
    pub folder: String,
    pub query: Option<String>,
    pub breadcrumbs: Vec<CBLBreadcrumb>,
    pub folders: Vec<CBLSourceFolder>,
    pub items: Vec<CBLCatalogListItem>,
    /// Echoed effective page, kept for the browser's deep-linkable position.
    pub page: i64,
    pub page_size: i64,
    /// Full match total for the applied folder/search scope, not this page.
    pub total: i64,
    /// Whole active shared-catalog total, independent of folder or search.
    pub catalog_total: i64,
    pub total_pages: i64,
    pub has_next: bool,
    pub has_previous: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_page_token: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub previous_page_token: Option<String>,
}

/// One bounded page of exact Comic Vine occurrences in the shared catalog.
#[derive(Debug, Serialize, ToSchema)]
pub struct ListCblOccurrencesResponse {
    pub comicvine_issue_id: String,
    pub occurrences_total: i64,
    pub lists_total: i64,
    pub occurrences_offset: i64,
    pub occurrences_limit: i64,
    pub occurrences: Vec<issue_identity::CblComicvineOccurrence>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_page_token: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct ListCblSourcesQuery {
    /// `folder=<path>` browses the shared folder tree; `q=<term>` or a bare
    /// term searches names and source paths across the whole shared catalog.
    pub filter: Option<String>,
    /// Stable ordering: `name` (default) or `path`.
    pub order_by: Option<String>,
    pub page_size: Option<String>,
    pub page_token: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct GetCblSourceQuery {
    pub offset: Option<String>,
    pub limit: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct ListCblOccurrencesQuery {
    /// `comicvine_issue_id=<id>` or a bare Comic Vine issue id.
    pub filter: Option<String>,
    pub page_size: Option<String>,
    pub page_token: Option<String>,
    /// Retained bounded paging for deep occurrence sets.
    pub offset: Option<String>,
    pub limit: Option<String>,
}

/// Set-based page query: one count statement and one bounded page statement,
/// no per-row lookups. The `FILTER` clause yields the full match total and the
/// whole active catalog total in the same round trip.
async fn query_source_page(
    conn: &deadpool_postgres::Object,
    filter: &SourceFilter,
    order_by: &str,
    page_size: i64,
    offset: i64,
) -> Result<(Vec<CBLCatalogListItem>, i64, i64), ApiError> {
    match filter {
        SourceFilter::All => {
            let count_row = conn
                .query_one(
                    "SELECT COUNT(*)::bigint, COUNT(*)::bigint
                     FROM cbl_source_lists l
                     WHERE l.active IS TRUE",
                    &[],
                )
                .await
                .map_err(db::query_error)?;
            let total: i64 = count_row.get(0);
            let catalog_total: i64 = count_row.get(1);
            let sql = format!(
                "SELECT l.id, l.name, l.source_path, s.repository AS source_repository,
                        l.declared_issue_count, l.content_hash, l.revision_sha
                 FROM cbl_source_lists l
                 JOIN cbl_sources s ON s.id = l.source_id
                 WHERE l.active IS TRUE
                 ORDER BY {}
                 LIMIT $1::bigint OFFSET $2::bigint",
                order_by_sql(order_by)
            );
            let rows = conn
                .query(&sql, &[&page_size, &offset])
                .await
                .map_err(db::query_error)?;
            Ok((
                rows.iter().map(cbl_catalog::map_item).collect(),
                total,
                catalog_total,
            ))
        }
        SourceFilter::Search(term) => {
            let pattern = format!("%{}%", cbl_catalog::escape_like(term));
            let count_row = conn
                .query_one(
                    "SELECT COUNT(*) FILTER (
                                WHERE l.name ILIKE $1 ESCAPE '\\'
                                   OR l.source_path ILIKE $1 ESCAPE '\\'
                            )::bigint AS total,
                            COUNT(*)::bigint AS catalog_total
                     FROM cbl_source_lists l
                     WHERE l.active IS TRUE",
                    &[&pattern],
                )
                .await
                .map_err(db::query_error)?;
            let total: i64 = count_row.get(0);
            let catalog_total: i64 = count_row.get(1);
            let sql = format!(
                "SELECT l.id, l.name, l.source_path, s.repository AS source_repository,
                        l.declared_issue_count, l.content_hash, l.revision_sha
                 FROM cbl_source_lists l
                 JOIN cbl_sources s ON s.id = l.source_id
                 WHERE l.active IS TRUE
                   AND (l.name ILIKE $1 ESCAPE '\\' OR l.source_path ILIKE $1 ESCAPE '\\')
                 ORDER BY {}
                 LIMIT $2::bigint OFFSET $3::bigint",
                order_by_sql(order_by)
            );
            let rows = conn
                .query(&sql, &[&pattern, &page_size, &offset])
                .await
                .map_err(db::query_error)?;
            Ok((
                rows.iter().map(cbl_catalog::map_item).collect(),
                total,
                catalog_total,
            ))
        }
        SourceFilter::Folder(folder) => {
            let (folder_like, prefix_len): (Option<String>, i32) = if folder.is_empty() {
                (None, 0)
            } else {
                (
                    Some(format!("{}/%", cbl_catalog::escape_like(folder))),
                    folder.chars().count() as i32 + 1,
                )
            };
            let count_row = conn
                .query_one(
                    "SELECT COUNT(*) FILTER (
                                WHERE ($1::text IS NULL OR l.source_path LIKE $1 ESCAPE '\\')
                                  AND strpos(substr(l.source_path, $2::int + 1), '/') = 0
                            )::bigint AS total,
                            COUNT(*)::bigint AS catalog_total
                     FROM cbl_source_lists l
                     WHERE l.active IS TRUE",
                    &[&folder_like, &prefix_len],
                )
                .await
                .map_err(db::query_error)?;
            let total: i64 = count_row.get(0);
            let catalog_total: i64 = count_row.get(1);
            let sql = format!(
                "SELECT l.id, l.name, l.source_path, s.repository AS source_repository,
                        l.declared_issue_count, l.content_hash, l.revision_sha
                 FROM cbl_source_lists l
                 JOIN cbl_sources s ON s.id = l.source_id
                 WHERE l.active IS TRUE
                   AND ($1::text IS NULL OR l.source_path LIKE $1 ESCAPE '\\')
                   AND strpos(substr(l.source_path, $2::int + 1), '/') = 0
                 ORDER BY {}
                 LIMIT $3::bigint OFFSET $4::bigint",
                order_by_sql(order_by)
            );
            let rows = conn
                .query(&sql, &[&folder_like, &prefix_len, &page_size, &offset])
                .await
                .map_err(db::query_error)?;
            Ok((
                rows.iter().map(cbl_catalog::map_item).collect(),
                total,
                catalog_total,
            ))
        }
    }
}

/// `GET /api/v2/cblSources` — AIP-132 List over discovery and folder browse.
pub async fn list_cbl_sources(
    _user: AuthenticatedUser,
    State(state): State<Arc<AppState>>,
    Query(query): Query<ListCblSourcesQuery>,
) -> Result<Json<ListCblSourcesResponse>, ApiError> {
    let filter = parse_source_filter(query.filter.as_deref())?;
    let order_by = parse_order_by(query.order_by.as_deref())?;
    let page_size = parse_bounded_int(
        "page_size",
        query.page_size.as_deref(),
        DEFAULT_PAGE_SIZE,
        MAX_PAGE_SIZE,
    )?;
    let cursor = source_cursor(query.page_token.as_deref(), &filter, &order_by, page_size)?;
    let requested_page = cursor.as_ref().map_or(1, |value| value.p);

    let conn = db::checkout(&state).await?;

    let (folders, scope, response_folder, response_query, response_breadcrumbs) = match &filter {
        SourceFilter::All => (
            Vec::new(),
            "search".to_string(),
            String::new(),
            None,
            cbl_catalog::breadcrumbs(""),
        ),
        SourceFilter::Search(term) => (
            Vec::new(),
            "search".to_string(),
            String::new(),
            Some(term.clone()),
            cbl_catalog::breadcrumbs(""),
        ),
        SourceFilter::Folder(folder) => {
            let summary = cbl_catalog::read_folder(&conn, folder.as_str())
                .await
                .map_err(db::query_error)?;
            if !folder.is_empty() && summary.folders.is_empty() && summary.direct_list_count == 0 {
                return Err(ApiError::NotFound(format!(
                    "CBL folder not found: {folder}"
                )));
            }
            (
                summary.folders,
                "folder".to_string(),
                folder.clone(),
                None,
                cbl_catalog::breadcrumbs(folder.as_str()),
            )
        }
    };

    let (items, total, catalog_total) = query_source_page(
        &conn,
        &filter,
        &order_by,
        page_size,
        page_offset(requested_page, page_size)?,
    )
    .await?;

    let total_pages = if total == 0 {
        0
    } else {
        (total + page_size - 1) / page_size
    };
    let effective_page = if total > 0 && requested_page > total_pages {
        total_pages
    } else {
        requested_page
    };
    // Re-read the clamped page: an out-of-range token must return the last real
    // page, never an empty slice with a contradictory page indicator.
    let items = if effective_page != requested_page {
        query_source_page(
            &conn,
            &filter,
            &order_by,
            page_size,
            page_offset(effective_page, page_size)?,
        )
        .await?
        .0
    } else {
        items
    };

    let next_page_token = (effective_page < total_pages).then(|| {
        encode_cursor(&SourcePageCursor {
            p: effective_page + 1,
            f: filter.canonical(),
            o: order_by.clone(),
            s: page_size,
        })
    });
    let previous_page_token = (effective_page > 1).then(|| {
        encode_cursor(&SourcePageCursor {
            p: effective_page - 1,
            f: filter.canonical(),
            o: order_by.clone(),
            s: page_size,
        })
    });

    Ok(Json(ListCblSourcesResponse {
        scope,
        folder: response_folder,
        query: response_query,
        breadcrumbs: response_breadcrumbs,
        folders,
        items,
        page: effective_page,
        page_size,
        total,
        catalog_total,
        total_pages,
        has_next: effective_page < total_pages,
        has_previous: effective_page > 1,
        next_page_token,
        previous_page_token,
    }))
}

/// `GET /api/v2/cblSources/{source_id}` — AIP-121 standard Get.
pub async fn get_cbl_source(
    _user: AuthenticatedUser,
    State(state): State<Arc<AppState>>,
    Path(source_id): Path<i32>,
    Query(query): Query<GetCblSourceQuery>,
) -> Result<Json<issue_identity::CblSourceListDetail>, ApiError> {
    let offset = parse_nonnegative_int("offset", query.offset.as_deref(), 0)?;
    let limit = parse_bounded_int(
        "limit",
        query.limit.as_deref(),
        1000,
        issue_identity::MAX_ENTRIES_LIMIT,
    )?;
    let conn = db::checkout(&state).await?;
    Ok(Json(
        loaders::load_cbl_source_detail(&conn, source_id, offset, limit).await?,
    ))
}

/// `GET /api/v2/cblOccurrences` — bounded exact Comic Vine issue lookup.
pub async fn list_cbl_occurrences(
    _user: AuthenticatedUser,
    State(state): State<Arc<AppState>>,
    Query(query): Query<ListCblOccurrencesQuery>,
) -> Result<Json<ListCblOccurrencesResponse>, ApiError> {
    let issue_id = parse_occurrence_filter(query.filter.as_deref())?;
    let page_size = parse_bounded_int(
        "page_size",
        query.page_size.as_deref(),
        50,
        MAX_OCCURRENCE_PAGE_SIZE,
    )?;
    let limit = parse_bounded_int(
        "limit",
        query.limit.as_deref(),
        page_size,
        MAX_OCCURRENCE_PAGE_SIZE,
    )?;
    let cursor = occurrence_cursor(query.page_token.as_deref(), &issue_id, page_size, limit)?;
    let offset = match cursor {
        Some(value) => value.o,
        None => parse_nonnegative_int("offset", query.offset.as_deref(), 0)?,
    };

    let conn = db::checkout(&state).await?;
    let page = loaders::load_cbl_comicvine_occurrences(&conn, &issue_id, offset, limit).await?;
    let next_page_token =
        (page.occurrences_total as i64 > offset.saturating_add(limit)).then(|| {
            encode_cursor(&OccurrencePageCursor {
                o: offset.saturating_add(limit),
                s: page_size,
                l: limit,
                f: issue_id.clone(),
            })
        });

    Ok(Json(ListCblOccurrencesResponse {
        comicvine_issue_id: page.comicvine_issue_id,
        occurrences_total: page.occurrences_total as i64,
        lists_total: page.lists_total as i64,
        occurrences_offset: page.occurrences_offset as i64,
        occurrences_limit: page.occurrences_limit as i64,
        occurrences: page.occurrences,
        next_page_token,
    }))
}

/// `POST /api/v2/cblSources:compare` — AIP-136 custom method for ranking shared sources.
///
/// Ranks shared CBL source lists by their coverage and order agreement with the
/// provided Comic Vine issue IDs. No Roll automatic gating is performed from this comparison.
#[tracing::instrument(skip(state, _auth, payload))]
pub async fn compare_cbl_sources_v2(
    State(state): State<Arc<AppState>>,
    _auth: AuthenticatedUser,
    Query(params): Query<issue_identity::CompareQueryParams>,
    Json(payload): Json<issue_identity::CblSourceComparisonRequest>,
) -> Result<Json<issue_identity::CblSourceComparisonResponse>, ApiError> {
    // Same logic as v1 compare_cbl_sources, delegating to compute_source_comparison.
    let limit = match parse_int("limit", params.limit.as_deref(), 50, 1, 100) {
        Ok(limit) => limit,
        Err(errors) => {
            return Err(ApiError::Unprocessable(
                serde_json::json!({"detail": errors}).to_string(),
            ))
        }
    };

    if payload.comicvine_issue_ids.is_empty() {
        return Err(ApiError::Unprocessable(
            serde_json::json!({"detail": [
                {
                    "error_type": "too_short",
                    "loc": ["body", "comicvine_issue_ids"],
                    "msg": "List should have at least 1 item after validation, not 0",
                    "input": [],
                    "ctx": {"field_type": "List", "min_length": 1, "actual_length": 0}
                }
            ]})
            .to_string(),
        ));
    }
    if payload.comicvine_issue_ids.len() > 1000 {
        return Err(ApiError::Unprocessable(serde_json::json!({"detail": [
            {
                "error_type": "too_long",
                "loc": ["body", "comicvine_issue_ids"],
                "msg": "List should have at most 1000 items after validation, not more",
                "input": [],
                "ctx": {"field_type": "List", "max_length": 1000, "actual_length": payload.comicvine_issue_ids.len()}
            }
        ]}).to_string()));
    }

    let input_ids = match issue_identity::normalize_comparison_ids(payload.comicvine_issue_ids) {
        Ok(ids) => ids,
        Err(errors) => {
            return Err(ApiError::Unprocessable(
                serde_json::json!({"detail": errors}).to_string(),
            ))
        }
    };

    if input_ids.is_empty() {
        return Ok(Json(issue_identity::CblSourceComparisonResponse {
            comicvine_issue_ids: vec![],
            input_total: 0,
            candidates_total: 0,
            candidates: vec![],
        }));
    }

    let pool = db::checkout(&state).await?;
    let comparison = issue_identity::compute_source_comparison(&pool, &input_ids, limit)
        .await
        .map_err(|error| match error {
            issue_identity::IdentityError::Api(api_error) => api_error,
            issue_identity::IdentityError::Validation(errors) => {
                ApiError::Unprocessable(serde_json::json!({"detail": errors}).to_string())
            }
        })?;

    Ok(Json(comparison))
}

/// Helper function to parse bounded integers with error details.
fn parse_int(
    field: &str,
    raw: Option<&str>,
    default: i64,
    ge: i64,
    le: i64,
) -> Result<i64, Vec<crate::issue_identity::ValidationErrorItem>> {
    let Some(raw) = raw else {
        return Ok(default);
    };
    let parsed = match raw.parse::<i64>() {
        Ok(parsed) => parsed,
        Err(_) => {
            let mut errors = Vec::new();
            if !raw.is_empty() && raw.chars().all(|c| c.is_ascii_digit() || c == '-') {
                if raw.parse::<i64>().map(|v| v > le).unwrap_or(true) {
                    errors.push(crate::issue_identity::ValidationErrorItem {
                        error_type: "less_than_equal".to_string(),
                        loc: vec!["query".to_string(), field.to_string()],
                        msg: format!("Input should be less than or equal to {le}"),
                        input: serde_json::Value::String(raw.to_string()),
                        ctx: Some(serde_json::json!({"le": le})),
                    });
                }
            } else {
                errors.push(crate::issue_identity::ValidationErrorItem {
                    error_type: "int_parsing".to_string(),
                    loc: vec!["query".to_string(), field.to_string()],
                    msg: "Input should be a valid integer, unable to parse string as an integer"
                        .to_string(),
                    input: serde_json::Value::String(raw.to_string()),
                    ctx: None,
                });
            }
            return Err(errors);
        }
    };
    if parsed < ge {
        return Err(vec![crate::issue_identity::ValidationErrorItem {
            error_type: "greater_than_equal".to_string(),
            loc: vec!["query".to_string(), field.to_string()],
            msg: format!("Input should be greater than or equal to {ge}"),
            input: serde_json::Value::String(raw.to_string()),
            ctx: Some(serde_json::json!({"ge": ge})),
        }]);
    }
    if parsed > le {
        return Err(vec![crate::issue_identity::ValidationErrorItem {
            error_type: "less_than_equal".to_string(),
            loc: vec!["query".to_string(), field.to_string()],
            msg: format!("Input should be less than or equal to {le}"),
            input: serde_json::Value::String(raw.to_string()),
            ctx: Some(serde_json::json!({"le": le})),
        }]);
    }
    Ok(parsed)
}

/// Documentation-only Compare operation.
#[utoipa::path(
    post,
    path = "/api/v2/cblSources:compare",
    tag = "cbl-sources",
    request_body = issue_identity::CblSourceComparisonRequest,
    params(
        ("limit" = Option<String>, Query, description = "Bounded result limit (1-100, default 50)")
    ),
    responses(
        (status = 200, description = "Ranked candidate sources with comparison metrics", body = issue_identity::CblSourceComparisonResponse),
        (status = 400, description = "Invalid limit parameter"),
        (status = 401, description = "Not authenticated"),
        (status = 422, description = "Invalid comicvine_issue_ids"),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
pub fn compare_cbl_sources_documentation() {}

/// Documentation-only List operation for the canonical source collection.
#[utoipa::path(
    get,
    path = "/api/v2/cblSources",
    tag = "cbl-sources",
    params(
        ("filter" = Option<String>, Query, description = "folder=<path> browse, q=<term>/bare term search, or all for the whole catalog"),
        ("order_by" = Option<String>, Query, description = "Stable ordering: name (default) or path"),
        ("page_size" = Option<String>, Query, description = "Bounded page size (1-100, default 50)"),
        ("page_token" = Option<String>, Query, description = "Opaque continuation cursor")
    ),
    responses(
        (status = 200, description = "One bounded page of shared CBL sources", body = ListCblSourcesResponse),
        (status = 400, description = "Invalid filter, ordering or token"),
        (status = 401, description = "Not authenticated"),
        (status = 404, description = "Folder not found"),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
pub fn list_cbl_sources_documentation() {}

/// Documentation-only standard Get operation.
#[utoipa::path(
    get,
    path = "/api/v2/cblSources/{source_id}",
    tag = "cbl-sources",
    params(
        ("source_id" = i32, Path, description = "Shared catalog source list id"),
        ("offset" = Option<String>, Query, description = "Ordered entry offset"),
        ("limit" = Option<String>, Query, description = "Bounded entry limit (1-2000, default 1000)")
    ),
    responses(
        (status = 200, description = "One read-only shared source list", body = issue_identity::CblSourceListDetail),
        (status = 400, description = "Invalid paging parameter"),
        (status = 401, description = "Not authenticated"),
        (status = 404, description = "Source not found"),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
pub fn get_cbl_source_documentation() {}

/// Documentation-only occurrence List operation.
#[utoipa::path(
    get,
    path = "/api/v2/cblOccurrences",
    tag = "cbl-sources",
    params(
        ("filter" = Option<String>, Query, description = "comicvine_issue_id=<id> or a bare Comic Vine issue id"),
        ("page_size" = Option<String>, Query, description = "Bounded page size (1-200, default 50)"),
        ("page_token" = Option<String>, Query, description = "Opaque continuation cursor"),
        ("offset" = Option<String>, Query, description = "Retained bounded occurrence offset"),
        ("limit" = Option<String>, Query, description = "Bounded occurrence limit")
    ),
    responses(
        (status = 200, description = "Exact Comic Vine issue occurrences", body = ListCblOccurrencesResponse),
        (status = 400, description = "Invalid filter or token"),
        (status = 401, description = "Not authenticated"),
        (status = 422, description = "Missing Comic Vine issue id"),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
pub fn list_cbl_occurrences_documentation() {}
