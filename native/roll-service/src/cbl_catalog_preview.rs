//! Shared-catalog preview facts for CBL source list rows (#7359).
//!
//! Discover rows need recognizable covers and a year range before a reader
//! opens a list. Both come from shared catalog data only, so every reader sees
//! the same values and the list response stays ownership-free:
//!
//! * covers: the stored ComicVine cover of each matched catalog issue, up to
//!   [`MAX_PREVIEW_COVERS`] distinct safe images per list, in source order;
//! * years: the earliest and latest declared publication year.
//!
//! One set-based statement serves a whole page. There is no per-row lookup,
//! no catalog-wide hydration and no provider call. A list without matched art
//! or without publication years gets an empty strip or no range. Nothing is
//! filled in or repeated to fill a slot.

use crate::cbl_catalog::CBLCatalogListItem;
use crate::issue_cover::typed_cover_sql;
use serde::Serialize;
use std::collections::HashMap;
use utoipa::ToSchema;

/// Most covers a row shows. The strip never repeats an image to fill slots.
pub const MAX_PREVIEW_COVERS: usize = 3;

/// One shared-catalog cover for a source list row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct CBLPreviewCover {
    /// Position in the source list, starting at 1, of the first entry with this image.
    pub position: i32,
    /// Series name the source list declares for that entry.
    pub series_name: String,
    /// Issue number the source list declares for that entry.
    pub issue_number: String,
    /// Stored provider cover. Only safe URLs reach the response.
    pub cover_image_url: String,
}

/// Preview facts for one list.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct ListPreview {
    pub(crate) covers: Vec<CBLPreviewCover>,
    pub(crate) year_start: Option<i32>,
    pub(crate) year_end: Option<i32>,
}

/// The statement for one page. Each distinct image keeps its earliest
/// position, so a cover shared by two entries appears once. The safe-URL
/// predicate drops unsafe or empty values before ranking, so an unsafe image
/// never takes a slot from a later real one.
fn preview_sql() -> String {
    let cover = typed_cover_sql("ci.cover_image_url");
    format!(
        "WITH page AS (
             SELECT DISTINCT unnest($1::int[]) AS list_id
         ), years AS (
             SELECT e.list_id,
                    min(e.publication_year) AS year_start,
                    max(e.publication_year) AS year_end
             FROM cbl_source_entries e
             JOIN page p ON p.list_id = e.list_id
             GROUP BY e.list_id
         ), art AS (
             SELECT DISTINCT ON (e.list_id, c.cover)
                    e.list_id, e.position, e.id, e.series_name, e.issue_number, c.cover
             FROM cbl_source_entries e
             JOIN page p ON p.list_id = e.list_id
             JOIN comicvine_issues ci ON ci.external_identity_id = e.external_issue_identity_id
             CROSS JOIN LATERAL (SELECT {cover} AS cover) c
             WHERE c.cover IS NOT NULL
             ORDER BY e.list_id, c.cover, e.position, e.id
         ), ranked AS (
             SELECT art.*,
                    row_number() OVER (
                        PARTITION BY art.list_id ORDER BY art.position, art.id
                    ) AS rank
             FROM art
         )
         SELECT p.list_id, y.year_start, y.year_end,
                r.position, r.series_name, r.issue_number, r.cover
         FROM page p
         LEFT JOIN years y ON y.list_id = p.list_id
         LEFT JOIN ranked r ON r.list_id = p.list_id AND r.rank <= {MAX_PREVIEW_COVERS}
         ORDER BY p.list_id, r.rank"
    )
}

/// Build one served catalog row. Preview facts start empty and
/// [`attach_previews`] fills them for the whole page.
pub(crate) fn map_item(row: &tokio_postgres::Row) -> CBLCatalogListItem {
    let repository: String = row.get(3);
    CBLCatalogListItem {
        id: row.get(0),
        name: row.get(1),
        source_path: row.get(2),
        source_repository: crate::cbl_catalog::public_cbl_repository(&repository),
        declared_issue_count: row.get(4),
        content_hash: row.get(5),
        revision_sha: row.get(6),
        preview_covers: Vec::new(),
        year_start: None,
        year_end: None,
    }
}

/// Read preview facts for the given lists with one bounded statement.
pub(crate) async fn read_previews(
    conn: &deadpool_postgres::Object,
    list_ids: &[i32],
) -> Result<HashMap<i32, ListPreview>, tokio_postgres::Error> {
    let mut previews: HashMap<i32, ListPreview> = HashMap::new();
    if list_ids.is_empty() {
        return Ok(previews);
    }
    let rows = conn.query(&preview_sql(), &[&list_ids]).await?;
    for row in rows {
        let preview = previews.entry(row.get(0)).or_default();
        preview.year_start = row.get(1);
        preview.year_end = row.get(2);
        let position: Option<i32> = row.get(3);
        let cover: Option<String> = row.get(6);
        if let (Some(position), Some(cover_image_url)) = (position, cover) {
            preview.covers.push(CBLPreviewCover {
                position,
                series_name: row.get(4),
                issue_number: row.get(5),
                cover_image_url,
            });
        }
    }
    Ok(previews)
}

/// Copy preview facts onto served rows. A row with no facts keeps its empty
/// defaults.
pub(crate) fn apply_previews(items: &mut [CBLCatalogListItem], previews: &HashMap<i32, ListPreview>) {
    for item in items {
        if let Some(preview) = previews.get(&item.id) {
            item.preview_covers = preview.covers.clone();
            item.year_start = preview.year_start;
            item.year_end = preview.year_end;
        }
    }
}

/// Read and attach preview facts for one served page.
pub(crate) async fn attach_previews(
    conn: &deadpool_postgres::Object,
    items: &mut [CBLCatalogListItem],
) -> Result<(), tokio_postgres::Error> {
    let ids: Vec<i32> = items.iter().map(|item| item.id).collect();
    let previews = read_previews(conn, &ids).await?;
    apply_previews(items, &previews);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: i32) -> CBLCatalogListItem {
        CBLCatalogListItem {
            id,
            name: format!("List {id}"),
            source_path: format!("List {id}.cbl"),
            source_repository: "CBL source".into(),
            declared_issue_count: None,
            content_hash: "h".into(),
            revision_sha: "r".into(),
            preview_covers: Vec::new(),
            year_start: None,
            year_end: None,
        }
    }

    #[test]
    fn rows_without_facts_keep_empty_defaults() {
        let mut items = vec![item(1), item(2)];
        let mut previews = HashMap::new();
        previews.insert(
            1,
            ListPreview {
                covers: vec![CBLPreviewCover {
                    position: 0,
                    series_name: "Green Lantern".into(),
                    issue_number: "1".into(),
                    cover_image_url: "https://example.test/gl1.jpg".into(),
                }],
                year_start: Some(2004),
                year_end: Some(2013),
            },
        );
        apply_previews(&mut items, &previews);
        assert_eq!(items[0].preview_covers.len(), 1);
        assert_eq!((items[0].year_start, items[0].year_end), (Some(2004), Some(2013)));
        assert!(items[1].preview_covers.is_empty());
        assert_eq!((items[1].year_start, items[1].year_end), (None, None));
    }

    #[test]
    fn statement_caps_covers_and_filters_unsafe_urls() {
        let sql = preview_sql();
        assert!(sql.contains(&format!("r.rank <= {MAX_PREVIEW_COVERS}")));
        assert!(sql.contains("DISTINCT ON (e.list_id, c.cover)"));
        assert!(sql.contains("WHERE c.cover IS NOT NULL"));
    }
}
