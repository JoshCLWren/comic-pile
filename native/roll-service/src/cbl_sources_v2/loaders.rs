//! Shared catalog loaders behind the canonical v2 CBL reads (#5712).
//!
//! Ownership-free: only shared catalog tables are read, never reader-owned
//! lists, so no private list can leak through either response.

use super::filter::{encode_cursor, order_by_sql, SourceFilter, SourcePageCursor};
use crate::cbl_catalog::CBLCatalogListItem;
use crate::{cbl_catalog, db, issue_identity, ApiError};
use issue_identity::DbExec;
use issue_identity::{
    public_cbl_repository, public_cbl_source_path, public_cbl_source_ref, CblComicvineOccurrence,
    CblComicvineOccurrencePage, CblSourceEntryDetail, CblSourceListDetail,
};

/// Load one active shared source list and one bounded page of its ordered
/// occurrences. Shared by the retained v1 path and the canonical v2 Get (#5712).
/// Ownership-free: only the shared catalog tables are read, never a reader-owned
/// list, so no private list can leak through either path.
pub(crate) async fn load_cbl_source_detail(
    pool: &deadpool_postgres::Object,
    list_id: i32,
    offset: i64,
    limit: i64,
) -> Result<CblSourceListDetail, ApiError> {
    let list_row = pool
        .run_query_opt(
            r#"
        SELECT csl.id, csl.name, csl.source_path, cs.repository,
               csl.declared_issue_count, csl.content_hash, csl.revision_sha
        FROM cbl_source_lists csl
        JOIN cbl_sources cs ON cs.id = csl.source_id
        WHERE csl.id = $1 AND csl.active = true
        "#,
            &[&list_id],
        )
        .await
        .map_err(|error| {
            tracing::error!(
                error_kind = crate::error_kind(&error),
                "CBL source list load failed"
            );
            ApiError::Internal("CBL source list load failed".to_string())
        })?
        .ok_or_else(|| ApiError::NotFound("CBL source list not found".to_string()))?;

    let id: i32 = list_row.get(0);
    let name: String = list_row.get(1);
    let raw_source_path: String = list_row.get(2);
    let repository: String = list_row.get(3);
    let declared_issue_count: Option<i32> = list_row.get(4);
    let content_hash: String = list_row.get(5);
    let revision_sha: String = list_row.get(6);

    let source_path = public_cbl_source_path(&raw_source_path);
    let source_repository = public_cbl_repository(&repository);
    let source_ref = public_cbl_source_ref(&repository, &raw_source_path);

    let entries_rows = pool
        .run_query(
            r#"
        SELECT cse.position, cse.series_name, cse.issue_number,
               cse.volume_year, cse.publication_year,
               ei.external_id, ev.external_id
        FROM cbl_source_entries cse
        LEFT JOIN external_identities ei
               ON ei.id = cse.external_issue_identity_id
              AND ei.provider = 'comicvine' AND ei.entity_type = 'issue'
        LEFT JOIN external_identities ev
               ON ev.id = cse.external_series_identity_id
              AND ev.provider = 'comicvine' AND ev.entity_type = 'series'
        WHERE cse.list_id = $1
        ORDER BY cse.position ASC, cse.id ASC
        LIMIT $2 OFFSET $3
        "#,
            &[&list_id, &limit, &offset],
        )
        .await
        .map_err(|error| {
            tracing::error!(
                error_kind = crate::error_kind(&error),
                "CBL source entries load failed"
            );
            ApiError::Internal("CBL source entries load failed".to_string())
        })?;

    let entries = entries_rows
        .into_iter()
        .map(|row| CblSourceEntryDetail {
            position: row.get(0),
            series_name: row.get(1),
            issue_number: row.get(2),
            volume_year: row.get(3),
            publication_year: row.get(4),
            comicvine_issue_id: row.get(5),
            comicvine_volume_id: row.get(6),
        })
        .collect();

    let total_count: i64 = pool
        .run_query_one(
            "SELECT COUNT(*) FROM cbl_source_entries WHERE list_id = $1",
            &[&list_id],
        )
        .await
        .map_err(|error| {
            tracing::error!(
                error_kind = crate::error_kind(&error),
                "CBL source entries count failed"
            );
            ApiError::Internal("CBL source entries count failed".to_string())
        })?
        .get(0);

    Ok(CblSourceListDetail {
        id,
        name,
        source_path,
        source_repository,
        source_ref,
        declared_issue_count,
        content_hash,
        revision_sha,
        entries_total: total_count as i32,
        entries_offset: offset as i32,
        entries_limit: limit as i32,
        entries,
    })
}

/// Load every active shared source occurrence that holds one exact Comic Vine
/// issue identity. Shared by the retained v1 path and the canonical v2
/// `/cblOccurrences` List (#5712). The subquery matches the persisted external
/// identity by provider and entity type, so a coincidental string match from
/// another provider can never leak into the result.
pub(crate) async fn load_cbl_comicvine_occurrences(
    pool: &deadpool_postgres::Object,
    comicvine_issue_id: &str,
    offset: i64,
    limit: i64,
) -> Result<CblComicvineOccurrencePage, ApiError> {
    let rows = pool
        .run_query(
            r#"
        SELECT csl.id, csl.name, csl.source_path, cs.repository, csl.revision_sha,
               cse.position, cse.series_name, cse.issue_number,
               cse.volume_year, cse.publication_year, ev.external_id
        FROM cbl_source_entries cse
        JOIN cbl_source_lists csl ON csl.id = cse.list_id
        JOIN cbl_sources cs ON cs.id = csl.source_id
        LEFT JOIN external_identities ev
               ON ev.id = cse.external_series_identity_id
              AND ev.provider = 'comicvine' AND ev.entity_type = 'series'
        WHERE csl.active = true
          AND cse.external_issue_identity_id IN (
              SELECT ei.id FROM external_identities ei
              WHERE ei.provider = 'comicvine'
                AND ei.entity_type = 'issue'
                AND ei.external_id = $1
          )
        ORDER BY csl.name ASC, csl.source_path ASC, csl.id ASC,
                 cse.position ASC, cse.id ASC
        LIMIT $2 OFFSET $3
        "#,
            &[&comicvine_issue_id, &limit, &offset],
        )
        .await
        .map_err(|error| {
            tracing::error!(
                error_kind = crate::error_kind(&error),
                "CBL comicvine lookup failed"
            );
            ApiError::Internal("CBL comicvine lookup failed".to_string())
        })?;

    let occurrences = rows
        .into_iter()
        .map(|row| {
            let raw_source_path: &str = row.get(2);
            let repository: &str = row.get(3);
            CblComicvineOccurrence {
                list_id: row.get(0),
                list_name: row.get(1),
                source_path: public_cbl_source_path(raw_source_path),
                source_repository: public_cbl_repository(repository),
                source_ref: public_cbl_source_ref(repository, raw_source_path),
                revision_sha: row.get(4),
                position: row.get(5),
                series_name: row.get(6),
                issue_number: row.get(7),
                volume_year: row.get(8),
                publication_year: row.get(9),
                comicvine_issue_id: comicvine_issue_id.to_string(),
                comicvine_volume_id: row.get(10),
            }
        })
        .collect();

    let totals = pool
        .run_query_one(
            r#"
        SELECT COUNT(cse.id), COUNT(DISTINCT csl.id)
        FROM cbl_source_entries cse
        JOIN cbl_source_lists csl ON csl.id = cse.list_id
        WHERE csl.active = true
          AND cse.external_issue_identity_id IN (
              SELECT ei.id FROM external_identities ei
              WHERE ei.provider = 'comicvine'
                AND ei.entity_type = 'issue'
                AND ei.external_id = $1
          )
        "#,
            &[&comicvine_issue_id],
        )
        .await
        .map_err(|error| {
            tracing::error!(
                error_kind = crate::error_kind(&error),
                "CBL comicvine lookup totals failed"
            );
            ApiError::Internal("CBL comicvine lookup totals failed".to_string())
        })?;

    let occurrences_total: i64 = totals.get(0);
    let lists_total: i64 = totals.get(1);

    Ok(CblComicvineOccurrencePage {
        comicvine_issue_id: comicvine_issue_id.to_string(),
        occurrences_total: occurrences_total as i32,
        lists_total: lists_total as i32,
        occurrences_offset: offset as i32,
        occurrences_limit: limit as i32,
        occurrences,
    })
}

/// Set-based page query: one count statement and one bounded page statement,
/// no per-row lookups. The `FILTER` clause yields the full match total and the
/// whole active catalog total in the same round trip.
pub(crate) async fn query_source_page(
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
