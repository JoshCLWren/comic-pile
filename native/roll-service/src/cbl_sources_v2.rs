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

use crate::{auth::AuthenticatedUser, cbl_catalog, db, issue_identity, ApiError, AppState};
use crate::issue_identity::{
    CblSourceComparisonMatch, CblSourceComparisonResponse, normalize_comparison_ids,
    ValidationErrorItem,
};
use std::collections::{HashMap, HashSet};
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
use std::sync::Arc;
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

/// Request for comparing shared CBL sources by Comic Vine issue IDs.
#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct CblSourceCompareRequest {
    /// Comic Vine issue IDs to match against shared source lists.
    pub comicvine_issue_ids: Vec<String>,
}

/// Query parameters for the compare endpoint.
#[derive(Debug, Deserialize)]
pub struct CblSourceCompareQueryParams {
    /// Maximum number of candidate sources to return (1-100, default 50).
    #[serde(default)]
    pub limit: Option<String>,
}

/// `POST /api/v2/cblSources:compare` — AIP-136 custom method for ranking shared sources.
///
/// Ranks shared CBL source lists by their coverage and order agreement with the
/// provided Comic Vine issue IDs. No Roll automatic gating is performed from this comparison.
#[instrument(skip(state, _auth, _payload))]
pub async fn compare_cbl_sources_v2(
    State(state): State<Arc<AppState>>,
    _auth: AuthenticatedUser,
    Query(params): Query<CblSourceCompareQueryParams>,
    Json(payload): Json<CblSourceCompareRequest>,
) -> Result<Json<CblSourceComparisonResponse>, ApiError> {
    let limit = match parse_int("limit", params.limit.as_deref(), 50, 1, 100) {
        Ok(limit) => limit,
        Err(errors) => return Err(ApiError::Unprocessable(serde_json::json!({"detail": errors}))),
    };

    if payload.comicvine_issue_ids.is_empty() {
        return Err(ApiError::Unprocessable(serde_json::json!({
            "detail": [{
                "type": "too_short",
                "loc": ["body", "comicvine_issue_ids"],
                "msg": "List should have at least 1 item after validation, not 0",
                "input": [],
                "ctx": {"field_type": "List", "min_length": 1, "actual_length": 0}
            }]
        })));
    }
    if payload.comicvine_issue_ids.len() > 1000 {
        return Err(ApiError::Unprocessable(serde_json::json!({
            "detail": [{
                "type": "too_long",
                "loc": ["body", "comicvine_issue_ids"],
                "msg": "List should have at most 1000 items after validation, not more",
                "input": [],
                "ctx": {
                    "field_type": "List",
                    "max_length": 1000,
                    "actual_length": payload.comicvine_issue_ids.len()
                }
            }]
        })));
    }

    let input_ids = match normalize_comparison_ids(payload.comicvine_issue_ids) {
        Ok(ids) => ids,
        Err(errors) => return Err(ApiError::Unprocessable(serde_json::json!({"detail": errors}))),
    };

    if input_ids.is_empty() {
        return Ok(Json(CblSourceComparisonResponse {
            comicvine_issue_ids: vec![],
            input_total: 0,
            candidates_total: 0,
            candidates: vec![],
        }));
    }

    let conn = db::checkout(&state).await?;
    compare_cbl_sources_v2_inner(&conn, &input_ids, limit as i64).await
}

/// Internal implementation for CBL source comparison.
async fn compare_cbl_sources_v2_inner(
    conn: &deadpool_postgres::Object,
    input_ids: &[String],
    limit: i64,
) -> Result<Json<CblSourceComparisonResponse>, ApiError> {
    use serde_json::Value as JsonValue;
    
    let input_ids_vec = input_ids.to_vec();
    
    // Candidate coverage rows: active lists containing at least one exact input identity.
    let coverage_rows = conn
        .query(
            r#"
        WITH matched AS (
            SELECT DISTINCT cse.list_id
            FROM cbl_source_entries cse
            JOIN external_identities ei ON ei.id = cse.external_issue_identity_id
            WHERE ei.provider = 'comicvine'
              AND ei.entity_type = 'issue'
              AND ei.external_id = ANY($1::text[])
        )
        SELECT csl.id, csl.name, csl.source_path, cs.repository, csl.revision_sha,
               csl.declared_issue_count,
               COUNT(cse.id)::int AS entries_total,
               COUNT(DISTINCT iei.id)::int AS distinct_source_issues
        FROM cbl_source_lists csl
        JOIN cbl_sources cs ON cs.id = csl.source_id
        JOIN cbl_source_entries cse ON cse.list_id = csl.id
        LEFT JOIN external_identities iei
               ON iei.id = cse.external_issue_identity_id
              AND iei.provider = 'comicvine' AND iei.entity_type = 'issue'
        WHERE csl.active = true
          AND csl.id IN (SELECT list_id FROM matched)
        GROUP BY csl.id, cs.id
        ORDER BY csl.name ASC, csl.id ASC
        "#,
            &[&input_ids_vec],
        )
        .await
        .map_err(|error| {
            tracing::error!(
                error_kind = crate::error_kind(&error),
                "CBL compare coverage failed"
            );
            ApiError::Internal("CBL compare failed".to_string())
        })?;

    let list_ids: Vec<i32> = coverage_rows.iter().map(|r| r.get(0)).collect();
    let mut rows_by_list: HashMap<i32, Vec<(i32, String)>> = HashMap::new();
    if !list_ids.is_empty() {
        let matched_rows = conn
            .query(
                r#"
            SELECT cse.list_id, cse.position, ei.external_id
            FROM cbl_source_entries cse
            JOIN external_identities ei ON ei.id = cse.external_issue_identity_id
            WHERE ei.provider = 'comicvine'
              AND ei.entity_type = 'issue'
              AND cse.list_id = ANY($1::int[])
              AND ei.external_id = ANY($2::text[])
            ORDER BY cse.list_id ASC, cse.position ASC, cse.id ASC
            "#,
                &[&list_ids, &input_ids_vec],
            )
            .await
            .map_err(|error| {
                tracing::error!(
                    error_kind = crate::error_kind(&error),
                    "CBL compare matches failed"
                );
                ApiError::Internal("CBL compare failed".to_string())
            })?;
        for row in matched_rows {
            rows_by_list
                .entry(row.get(0))
                .or_default()
                .push((row.get(1), row.get(2)));
        }
    }

    let input_total = input_ids_vec.len() as i32;
    let input_position: HashMap<&str, usize> = input_ids_vec
        .iter()
        .enumerate()
        .map(|(i, id)| (id.as_str(), i))
        .collect();

    let mut comparisons: Vec<CblSourceComparisonMatch> = Vec::new();
    for row in &coverage_rows {
        let list_id: i32 = row.get(0);
        let list_name: String = row.get(1);
        let raw_source_path: String = row.get(2);
        let repository: String = row.get(3);
        let revision_sha: String = row.get(4);
        let declared_issue_count: Option<i32> = row.get(5);
        let entries_total: i32 = row.get(6);
        let distinct_source_issues: i32 = row.get(7);

        let matched = rows_by_list.get(&list_id).cloned().unwrap_or_default();
        let mut matched_seen: HashSet<String> = HashSet::new();
        let mut matched_distinct: Vec<String> = Vec::new();
        for (_, id) in &matched {
            if matched_seen.insert(id.clone()) {
                matched_distinct.push(id.clone());
            }
        }
        let matched_input_ids: Vec<String> = input_ids_vec
            .iter()
            .filter(|id| matched_seen.contains(*id))
            .cloned()
            .collect();
        let missing_input_ids: Vec<String> = input_ids_vec
            .iter()
            .filter(|id| !matched_seen.contains(*id))
            .cloned()
            .collect();
        let matched_count = matched_input_ids.len() as i32;
        let input_coverage = if input_total > 0 {
            matched_count as f64 / input_total as f64
        } else {
            0.0
        };
        let source_coverage = if distinct_source_issues > 0 {
            matched_count as f64 / distinct_source_issues as f64
        } else {
            0.0
        };

        let mut positions: Vec<usize> = Vec::new();
        for id in &matched_distinct {
            if let Some(p) = input_position.get(id.as_str()) {
                positions.push(*p);
            }
        }
        let mut pair_count = 0i32;
        let mut disagreement_count = 0i32;
        for i in 0..positions.len() {
            for j in (i + 1)..positions.len() {
                pair_count += 1;
                if positions[i] > positions[j] {
                    disagreement_count += 1;
                }
            }
        }
        let order_agreement = if pair_count == 0 {
            1.0
        } else {
            1.0 - (disagreement_count as f64 / pair_count as f64)
        };
        let score = ((55.0 * input_coverage) + (25.0 * source_coverage) + (20.0 * order_agreement))
            .round() as i32;
        let order_status = if matched_count < 2 {
            "not_comparable"
        } else if disagreement_count > 0 {
            "reordered"
        } else {
            "same_order"
        };

        comparisons.push(CblSourceComparisonMatch {
            list_id,
            list_name,
            source_path: cbl_catalog::public_cbl_source_path(&raw_source_path),
            source_repository: cbl_catalog::public_cbl_repository(&repository),
            source_ref: cbl_catalog::public_cbl_source_ref(&repository, &raw_source_path),
            revision_sha,
            declared_issue_count,
            entries_total,
            distinct_source_issues,
            matched_input_count: matched_count,
            input_total,
            matched_occurrence_count: matched.len() as i32,
            duplicate_match_count: std::cmp::max(0, matched.len() as i32 - matched_count),
            source_only_issue_count: std::cmp::max(0, distinct_source_issues - matched_count),
            input_coverage_percentage: (100.0 * input_coverage).round() as i32,
            source_coverage_percentage: (100.0 * source_coverage).round() as i32,
            order_status: order_status.to_string(),
            order_pair_count: pair_count,
            order_disagreement_count: disagreement_count,
            matched_input_ids,
            missing_input_ids,
            score,
        });
    }

    comparisons.sort_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then(b.matched_input_count.cmp(&a.matched_input_count))
            .then(b.source_coverage_percentage.cmp(&a.source_coverage_percentage))
            .then(a.list_name.cmp(&b.list_name))
            .then(a.list_id.cmp(&b.list_id))
    });
    let candidates_total = comparisons.len() as i32;
    comparisons.truncate(limit as usize);

    Ok(Json(CblSourceComparisonResponse {
        comicvine_issue_ids: input_ids_vec,
        input_total,
        candidates_total,
        candidates: comparisons,
    }))
}

fn parse_int(
    field: &str,
    raw: Option<&str>,
    default: i64,
    ge: i64,
    le: i64,
) -> Result<i64, Vec<ValidationErrorItem>> {
    let Some(raw) = raw else {
        return Ok(default);
    };
    let parsed = match raw.parse::<i64>() {
        Ok(parsed) => parsed,
        Err(_) => {
            if !raw.is_empty() && raw.chars().all(|c| c.is_ascii_digit() || c == '-') {
                return Err(vec![ValidationErrorItem {
                    error_type: "less_than_equal".to_string(),
                    loc: vec!["query".to_string(), field.to_string()],
                    msg: format!("Input should be less than or equal to {le}"),
                    input: JsonValue::String(raw.to_string()),
                    ctx: Some(serde_json::json!({"le": le})),
                }]);
            }
            return Err(vec![ValidationErrorItem {
                error_type: "int_parsing".to_string(),
                loc: vec!["query".to_string(), field.to_string()],
                msg: "Input should be a valid integer, unable to parse string as an integer".to_string(),
                input: JsonValue::String(raw.to_string()),
                ctx: None,
            }]);
        }
    };
    if parsed < ge {
        return Err(vec![ValidationErrorItem {
            error_type: "greater_than_equal".to_string(),
            loc: vec!["query".to_string(), field.to_string()],
            msg: format!("Input should be greater than or equal to {ge}"),
            input: JsonValue::String(raw.to_string()),
            ctx: Some(serde_json::json!({"ge": ge})),
        }]);
    }
    if parsed > le {
        return Err(vec![ValidationErrorItem {
            error_type: "less_than_equal".to_string(),
            loc: vec!["query".to_string(), field.to_string()],
            msg: format!("Input should be less than or equal to {le}"),
            input: JsonValue::String(raw.to_string()),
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
    request_body = CblSourceCompareRequest,
    params(
        ("limit" = Option<String>, Query, description = "Bounded result limit (1-100, default 50)")
    ),
    responses(
        (status = 200, description = "Ranked candidate sources with comparison metrics", body = CblSourceComparisonResponse),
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
