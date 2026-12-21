//! Shared catalog loaders behind the canonical v2 CBL reads (#5712).
//!
//! Ownership-free: only shared catalog tables are read, never reader-owned
//! lists, so no private list can leak through either response.

use crate::{issue_identity, ApiError};
use issue_identity::DbExec;
use issue_identity::{
    public_cbl_repository, public_cbl_source_path, public_cbl_source_ref, CblComicvineOccurrence,
    CblComicvineOccurrencePage, CblSourceEntryDetail, CblSourceListDetail,
};

/// One position in the total order of shared Comic Vine occurrences:
/// `(list_name, source_path, list_id, position)`. `(list_id, position)` is
/// unique in `cbl_source_entries`, so the key is total without the entry id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct OccurrencePosition {
    pub list_name: String,
    pub source_path: String,
    pub list_id: i32,
    pub position: i32,
}

/// Load one active shared source list and one bounded keyset page of its
/// ordered occurrences. `from_position` is an inclusive lower bound on
/// `cbl_source_entries.position`, which is unique per list. Shared by the
/// retained v1 path and the canonical v2 Get (#5712, #7605).
/// Ownership-free: only the shared catalog tables are read, never a reader-owned
/// list, so no private list can leak through either path.
pub(crate) async fn load_cbl_source_detail(
    pool: &deadpool_postgres::Object,
    list_id: i32,
    from_position: i64,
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

    let from_position_i32 = i32::try_from(from_position).unwrap_or(i32::MAX);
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
          AND cse.position >= $3
        ORDER BY cse.position ASC, cse.id ASC
        LIMIT $2
        "#,
            &[&list_id, &limit, &from_position_i32],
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
        entries_offset: i32::try_from(from_position).unwrap_or(i32::MAX),
        entries_limit: limit as i32,
        entries,
    })
}

/// Load one keyset page of active shared source occurrences that hold one exact
/// Comic Vine issue identity, plus the position of the last served row when a
/// further page exists. Shared by the retained v1 path and the canonical v2
/// `/cblOccurrences` List (#5712, #7605). The subquery matches the persisted
/// external identity by provider and entity type, so a coincidental string
/// match from another provider can never leak into the result.
pub(crate) async fn load_cbl_comicvine_occurrences(
    pool: &deadpool_postgres::Object,
    comicvine_issue_id: &str,
    after: Option<&OccurrencePosition>,
    limit: i64,
) -> Result<(CblComicvineOccurrencePage, Option<OccurrencePosition>), ApiError> {
    let after_name = after.map(|value| value.list_name.clone());
    let after_path = after.map(|value| value.source_path.clone());
    let after_list = after.map(|value| value.list_id);
    let after_position = after.map(|value| value.position);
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
          AND ($2::text IS NULL OR
               (csl.name, csl.source_path, csl.id, cse.position) >
               ($2::text, $3::text, $4::int, $5::int))
        ORDER BY csl.name ASC, csl.source_path ASC, csl.id ASC,
                 cse.position ASC, cse.id ASC
        LIMIT $6
        "#,
            &[
                &comicvine_issue_id,
                &after_name,
                &after_path,
                &after_list,
                &after_position,
                &limit.saturating_add(1),
            ],
        )
        .await
        .map_err(|error| {
            tracing::error!(
                error_kind = crate::error_kind(&error),
                "CBL comicvine lookup failed"
            );
            ApiError::Internal("CBL comicvine lookup failed".to_string())
        })?;

    let has_more = rows.len() > limit as usize;
    let rows = &rows[..rows.len().min(limit as usize)];
    let next = if has_more {
        rows.last().map(|row| OccurrencePosition {
            list_name: row.get(1),
            source_path: row.get(2),
            list_id: row.get(0),
            position: row.get(5),
        })
    } else {
        None
    };

    let occurrences = rows
        .iter()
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

    Ok((
        CblComicvineOccurrencePage {
            comicvine_issue_id: comicvine_issue_id.to_string(),
            occurrences_total: occurrences_total as i32,
            lists_total: lists_total as i32,
            // Deprecated compatibility echo: the position this page resumed
            // after. Paging itself is the opaque cursor returned alongside.
            occurrences_offset: after
                .map(|value| value.position.saturating_add(1))
                .unwrap_or(0),
            occurrences_limit: limit as i32,
            occurrences,
        },
        next,
    ))
}
