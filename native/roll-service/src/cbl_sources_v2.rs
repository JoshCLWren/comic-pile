//! Canonical owner-authenticated CBL source catalog resource (#5712).
//! List supports discovery and folder browse; Get and exact Comic Vine occurrence
//! lookup are read-only. Only shared catalog tables and public external
//! identities are read, so no private reader list can leak.
//!
//! `page_token` is an opaque keyset cursor replay-checked against the filter,
//! ordering and page size before it can select a page.

use crate::{auth::AuthenticatedUser, cbl_catalog, db, issue_identity, ApiError, AppState};
mod compare;
mod filter;
pub(crate) mod loaders;
pub mod openapi;
mod plan_preview;
pub use compare::*;
pub use plan_preview::*;
#[cfg(test)]
mod tests;

use axum::{
    extract::{Path, Query, State},
    Json,
};
use filter::{
    encode_cursor, occurrence_cursor, parse_bounded_int, parse_nonnegative_int,
    parse_occurrence_filter, parse_order_by, parse_source_filter, source_cursor,
    OccurrencePageCursor, SourceFilter, SourcePageCursor, DEFAULT_PAGE_SIZE,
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

/// One bound SQL parameter of a catalog page statement.
enum SourceParam {
    Text(String),
    OptText(Option<String>),
    Int(i32),
    BigInt(i64),
}

impl SourceParam {
    fn as_sql(&self) -> &(dyn tokio_postgres::types::ToSql + Sync) {
        match self {
            SourceParam::Text(value) => value,
            SourceParam::OptText(value) => value,
            SourceParam::Int(value) => value,
            SourceParam::BigInt(value) => value,
        }
    }
}

/// One keyset page: rows plus the totals the response still reports.
struct SourcePage {
    items: Vec<CBLCatalogListItem>,
    total: i64,
    catalog_total: i64,
    has_more: bool,
}

/// Sort key of one served row, in exactly the order the SQL orders by.
fn source_key(item: &CBLCatalogListItem, order_by: &str) -> Vec<String> {
    match order_by {
        "path" => vec![
            item.source_path.clone(),
            item.name.clone(),
            item.id.to_string(),
        ],
        _ => vec![
            item.name.clone(),
            item.source_path.clone(),
            item.id.to_string(),
        ],
    }
}

/// Set-based page query: one count statement and one bounded keyset page
/// statement, no per-row lookups. The `FILTER` clause yields the full match
/// total and the whole active catalog total in the same round trip.
async fn query_source_page(
    conn: &deadpool_postgres::Object,
    filter: &SourceFilter,
    order_by: &str,
    page_size: i64,
    cursor: Option<&SourcePageCursor>,
) -> Result<SourcePage, ApiError> {
    let (count_sql, count_params): (&str, Vec<SourceParam>) = match filter {
        SourceFilter::All => (
            "SELECT COUNT(*)::bigint, COUNT(*)::bigint
             FROM cbl_source_lists l
             WHERE l.active IS TRUE",
            Vec::new(),
        ),
        SourceFilter::Search(term) => (
            "SELECT COUNT(*) FILTER (
                        WHERE l.name ILIKE $1 ESCAPE '\\'
                           OR l.source_path ILIKE $1 ESCAPE '\\'
                    )::bigint AS total,
                    COUNT(*)::bigint AS catalog_total
             FROM cbl_source_lists l
             WHERE l.active IS TRUE",
            vec![SourceParam::Text(format!(
                "%{}%",
                cbl_catalog::escape_like(term)
            ))],
        ),
        SourceFilter::Folder(folder) => {
            let (folder_like, prefix_len): (Option<String>, i32) = if folder.is_empty() {
                (None, 0)
            } else {
                (
                    Some(format!("{}/%", cbl_catalog::escape_like(folder))),
                    folder.chars().count() as i32 + 1,
                )
            };
            (
                "SELECT COUNT(*) FILTER (
                            WHERE ($1::text IS NULL OR l.source_path LIKE $1 ESCAPE '\\')
                              AND strpos(substr(l.source_path, $2::int + 1), '/') = 0
                        )::bigint AS total,
                        COUNT(*)::bigint AS catalog_total
                 FROM cbl_source_lists l
                 WHERE l.active IS TRUE",
                vec![SourceParam::OptText(folder_like), SourceParam::Int(prefix_len)],
            )
        }
    };

    let count_bindings: Vec<&(dyn tokio_postgres::types::ToSql + Sync)> =
        count_params.iter().map(SourceParam::as_sql).collect();
    let count_row = conn
        .query_one(count_sql, &count_bindings)
        .await
        .map_err(db::query_error)?;
    let total: i64 = count_row.get(0);
    let catalog_total: i64 = count_row.get(1);

    let mut params: Vec<SourceParam> = match filter {
        SourceFilter::All => Vec::new(),
        SourceFilter::Search(term) => vec![SourceParam::Text(format!(
            "%{}%",
            cbl_catalog::escape_like(term)
        ))],
        SourceFilter::Folder(folder) => {
            let (folder_like, prefix_len): (Option<String>, i32) = if folder.is_empty() {
                (None, 0)
            } else {
                (
                    Some(format!("{}/%", cbl_catalog::escape_like(folder))),
                    folder.chars().count() as i32 + 1,
                )
            };
            vec![SourceParam::OptText(folder_like), SourceParam::Int(prefix_len)]
        }
    };
    let mut where_sql = String::from("WHERE l.active IS TRUE");
    match filter {
        SourceFilter::All => {}
        SourceFilter::Search(_) => {
            where_sql.push_str(
                " AND (l.name ILIKE $1 ESCAPE '\\' OR l.source_path ILIKE $1 ESCAPE '\\')",
            );
        }
        SourceFilter::Folder(_) => {
            where_sql.push_str(
                " AND ($1::text IS NULL OR l.source_path LIKE $1 ESCAPE '\\') \
                  AND strpos(substr(l.source_path, $2::int + 1), '/') = 0",
            );
        }
    }

    let backwards = cursor.is_some_and(|value| value.d);
    let order_sql = match (order_by, backwards) {
        ("path", false) => "l.source_path ASC, l.name ASC, l.id ASC",
        ("path", true) => "l.source_path DESC, l.name DESC, l.id DESC",
        (_, false) => "l.name ASC, l.source_path ASC, l.id ASC",
        (_, true) => "l.name DESC, l.source_path DESC, l.id DESC",
    };
    if let Some(cursor) = cursor {
        let first = params.len() + 1;
        let second = first + 1;
        let third = first + 2;
        let columns = match order_by {
            "path" => "l.source_path, l.name, l.id",
            _ => "l.name, l.source_path, l.id",
        };
        let operator = if backwards { "<" } else { ">" };
        where_sql.push_str(&format!(
            " AND ({columns}) {operator} (${first}::text, ${second}::text, ${third}::int)"
        ));
        params.push(SourceParam::Text(cursor.k[0].clone()));
        params.push(SourceParam::Text(cursor.k[1].clone()));
        // `source_cursor` already validated this value parses.
        params.push(SourceParam::Int(
            cursor.k[2]
                .parse()
                .map_err(|_| filter::bad_page_token())?,
        ));
    }
    params.push(SourceParam::BigInt(page_size.saturating_add(1)));
    let limit_index = params.len();
    let sql = format!(
        "SELECT l.id, l.name, l.source_path, s.repository AS source_repository,
                l.declared_issue_count, l.content_hash, l.revision_sha
         FROM cbl_source_lists l
         JOIN cbl_sources s ON s.id = l.source_id
         {where_sql}
         ORDER BY {order_sql}
         LIMIT ${limit_index}::bigint"
    );
    let bindings: Vec<&(dyn tokio_postgres::types::ToSql + Sync)> =
        params.iter().map(SourceParam::as_sql).collect();
    let rows = conn
        .query(&sql, &bindings)
        .await
        .map_err(db::query_error)?;
    let mut items: Vec<CBLCatalogListItem> = rows.iter().map(cbl_catalog::map_item).collect();
    if backwards {
        items.reverse();
    }
    let has_more = items.len() > page_size as usize;
    if backwards && has_more {
        // The extra row is the one before the requested page; drop it so the
        // page stays adjacent to the cursor.
        items.remove(0);
    }
    items.truncate(page_size as usize);
    Ok(SourcePage {
        items,
        total,
        catalog_total,
        has_more,
    })
}

/// Upper bound on the legacy page-only cursor walk. New cursors carry a key and
/// never walk; this only serves tokens issued before #7605 shipped.
const MAX_LEGACY_PAGE_WALK: i64 = 10_000;

/// Resolve a legacy page-number token (no key) by walking keyset pages from the
/// start. Each step is an index range seek, never a row-count scan.
async fn query_source_page_at_page(
    conn: &deadpool_postgres::Object,
    filter: &SourceFilter,
    order_by: &str,
    page_size: i64,
    requested_page: i64,
) -> Result<SourcePage, ApiError> {
    let target = requested_page.clamp(1, MAX_LEGACY_PAGE_WALK);
    let mut cursor: Option<SourcePageCursor> = None;
    for step in 1..=target {
        let result = query_source_page(conn, filter, order_by, page_size, cursor.as_ref()).await?;
        if step == target {
            return Ok(result);
        }
        let Some(last) = result.items.last().map(|item| source_key(item, order_by)) else {
            return Ok(result);
        };
        cursor = Some(SourcePageCursor {
            k: last,
            f: filter.canonical(),
            o: order_by.to_string(),
            s: page_size,
            p: step + 1,
            d: false,
        });
    }
    Ok(SourcePage {
        items: Vec::new(),
        total: 0,
        catalog_total: 0,
        has_more: false,
    })
}

/// `GET /api/v2/cblSources` — AIP-132 List over discovery and folder browse.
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

    let legacy_page_cursor = cursor.as_ref().is_some_and(|value| value.k.is_empty());
    let SourcePage {
        items,
        total,
        catalog_total,
        has_more,
    } = if legacy_page_cursor {
        query_source_page_at_page(&conn, &filter, &order_by, page_size, requested_page).await?
    } else {
        query_source_page(&conn, &filter, &order_by, page_size, cursor.as_ref()).await?
    };

    let total_pages = if total == 0 {
        0
    } else {
        (total + page_size - 1) / page_size
    };
    let backwards = cursor.as_ref().is_some_and(|value| value.d);
    let next_page_token = if (!backwards && has_more) || (backwards && !items.is_empty()) {
        items.last().map(|last| {
            encode_cursor(&SourcePageCursor {
                k: source_key(last, &order_by),
                f: filter.canonical(),
                o: order_by.clone(),
                s: page_size,
                p: requested_page + 1,
                d: false,
            })
        })
    } else {
        None
    };
    let previous_page_token = if requested_page > 1 && (!backwards || has_more) {
        items.first().map(|first| {
            encode_cursor(&SourcePageCursor {
                k: source_key(first, &order_by),
                f: filter.canonical(),
                o: order_by.clone(),
                s: page_size,
                p: requested_page - 1,
                d: true,
            })
        })
    } else {
        None
    };

    Ok(Json(ListCblSourcesResponse {
        scope,
        folder: response_folder,
        query: response_query,
        breadcrumbs: response_breadcrumbs,
        folders,
        items,
        page: requested_page,
        page_size,
        total,
        catalog_total,
        total_pages,
        has_next: next_page_token.is_some(),
        has_previous: previous_page_token.is_some(),
        next_page_token,
        previous_page_token,
    }))
}

/// `GET /api/v2/cblSources/{source_id}` — AIP-121 standard Get.
#[utoipa::path(
    get,
    path = "/api/v2/cblSources/{source_id}",
    tag = "cbl-sources",
    params(
        ("source_id" = i32, Path, description = "Shared catalog source list id"),
        ("offset" = Option<String>, Query, description = "Inclusive entry position cursor (0 starts at the beginning)"),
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
#[utoipa::path(
    get,
    path = "/api/v2/cblOccurrences",
    tag = "cbl-sources",
    params(
        ("filter" = Option<String>, Query, description = "comicvine_issue_id=<id> or a bare Comic Vine issue id"),
        ("page_size" = Option<String>, Query, description = "Bounded page size (1-200, default 50)"),
        ("page_token" = Option<String>, Query, description = "Opaque continuation cursor"),
        ("offset" = Option<String>, Query, description = "Retired; send page_token instead"),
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
    if cursor.is_none() && query.offset.as_deref().is_some_and(|value| !value.is_empty()) {
        return Err(ApiError::BadRequest(
            "offset paging is retired; continue with page_token".to_string(),
        ));
    }
    let after = match cursor.as_ref() {
        Some(value) => Some(loaders::OccurrencePosition {
            list_name: value.k[0].clone(),
            source_path: value.k[1].clone(),
            list_id: value.k[2].parse().map_err(|_| filter::bad_page_token())?,
            position: value.k[3].parse().map_err(|_| filter::bad_page_token())?,
        }),
        None => None,
    };

    let conn = db::checkout(&state).await?;
    let (page, next) =
        loaders::load_cbl_comicvine_occurrences(&conn, &issue_id, after.as_ref(), limit).await?;
    let next_page_token = next.map(|position| {
        encode_cursor(&OccurrencePageCursor {
            k: vec![
                position.list_name,
                position.source_path,
                position.list_id.to_string(),
                position.position.to_string(),
            ],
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

/// Contract registration for the canonical CBL source read and compare
/// operations, mounted from their annotated handlers so the served routes
/// and the published contract are one declaration (#6760).
pub(crate) fn contract_routes() -> utoipa_axum::router::OpenApiRouter<Arc<AppState>> {
    utoipa_axum::router::OpenApiRouter::new()
        .routes(utoipa_axum::routes!(list_cbl_sources))
        .routes(utoipa_axum::routes!(get_cbl_source))
        .routes(utoipa_axum::routes!(list_cbl_occurrences))
        .routes(utoipa_axum::routes!(compare::compare_cbl_sources))
}
