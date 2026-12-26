//! Set-based keyset page queries for the canonical CBL source catalog (#7605).
//!
//! One count statement and one bounded keyset page statement per request; no
//! per-row lookups and no OFFSET skips.

use super::filter::{SourceFilter, SourcePageCursor};
use super::CBLCatalogListItem;
use crate::{cbl_catalog, db, ApiError};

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
pub(super) struct SourcePage {
    pub(super) items: Vec<CBLCatalogListItem>,
    pub(super) total: i64,
    pub(super) catalog_total: i64,
    pub(super) has_more: bool,
}

/// Sort key of one served row, in exactly the order the SQL orders by.
pub(super) fn source_key(item: &CBLCatalogListItem, order_by: &str) -> Vec<String> {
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
pub(super) async fn query_source_page(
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
                .map_err(|_| super::filter::bad_page_token())?,
        ));
    }
    params.push(SourceParam::BigInt(page_size.saturating_add(1)));
    let limit_index = params.len();
    let sql = format!(
        "SELECT l.id, l.name, l.source_path, s.repository AS source_repository,
                l.declared_issue_count, l.content_hash, l.revision_sha,
                (SELECT COUNT(*)::int FROM cbl_source_entries e WHERE e.list_id = l.id) AS entry_count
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
    let mut items: Vec<CBLCatalogListItem> = rows.iter().map(crate::cbl_catalog_preview::map_item).collect();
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
pub(super) async fn query_source_page_at_page(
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
