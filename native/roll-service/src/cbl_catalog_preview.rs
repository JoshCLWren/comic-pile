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
/// never takes a slot from a later real one. Rows only join when the stored
/// content hash still matches the page row's hash, so a refresh that replaces
/// the entries under the same list id cannot lend its facts to the old row.
fn preview_sql() -> String {
    let cover = typed_cover_sql("ci.cover_image_url");
    format!(
        "WITH page AS (
             SELECT DISTINCT list_id, content_hash
             FROM unnest($1::int[], $2::text[]) AS input(list_id, content_hash)
         ), current_page AS (
             SELECT p.list_id
             FROM page p
             JOIN cbl_source_lists l
               ON l.id = p.list_id AND l.content_hash = p.content_hash
         ), years AS (
             SELECT e.list_id,
                    min(e.publication_year) AS year_start,
                    max(e.publication_year) AS year_end
             FROM cbl_source_entries e
             JOIN current_page p ON p.list_id = e.list_id
             GROUP BY e.list_id
         ), art AS (
             SELECT DISTINCT ON (e.list_id, c.cover)
                    e.list_id, e.position, e.id, e.series_name, e.issue_number, c.cover
             FROM cbl_source_entries e
             JOIN current_page p ON p.list_id = e.list_id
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
         FROM current_page p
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
        entry_count: Some(row.get(7)),
        content_hash: row.get(5),
        revision_sha: row.get(6),
        preview_covers: Vec::new(),
        year_start: None,
        year_end: None,
    }
}

/// Read preview facts for the given page rows with one bounded statement.
/// A row whose stored content hash changed since the page read gets no facts.
pub(crate) async fn read_previews(
    conn: &deadpool_postgres::Object,
    items: &[CBLCatalogListItem],
) -> Result<HashMap<i32, ListPreview>, tokio_postgres::Error> {
    let mut previews: HashMap<i32, ListPreview> = HashMap::new();
    if items.is_empty() {
        return Ok(previews);
    }
    let list_ids: Vec<i32> = items.iter().map(|item| item.id).collect();
    let content_hashes: Vec<&str> = items
        .iter()
        .map(|item| item.content_hash.as_str())
        .collect();
    let rows = conn
        .query(&preview_sql(), &[&list_ids, &content_hashes])
        .await?;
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
pub(crate) fn apply_previews(
    items: &mut [CBLCatalogListItem],
    previews: &HashMap<i32, ListPreview>,
) {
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
    let previews = read_previews(conn, items).await?;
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
            entry_count: None,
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
                    position: 1,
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
        assert_eq!(
            (items[0].year_start, items[0].year_end),
            (Some(2004), Some(2013))
        );
        assert!(items[1].preview_covers.is_empty());
        assert_eq!((items[1].year_start, items[1].year_end), (None, None));
    }

    #[test]
    fn statement_caps_covers_and_filters_unsafe_urls() {
        let sql = preview_sql();
        assert!(sql.contains(&format!("r.rank <= {MAX_PREVIEW_COVERS}")));
        assert!(sql.contains("DISTINCT ON (e.list_id, c.cover)"));
        assert!(sql.contains("WHERE c.cover IS NOT NULL"));
        assert!(sql.contains("l.content_hash = p.content_hash"));
    }

    #[tokio::test]
    async fn stale_page_row_never_gets_replacement_revision_facts() {
        let _admin = crate::test_support::required_test_admin_url();
        let state = crate::test_support::test_state(2)
            .await
            .expect("disposable PostgreSQL required");
        let _guard = crate::test_support::reset_for_test(&state).await;
        let conn = crate::db::checkout(&state).await.unwrap();
        conn.batch_execute(
            "INSERT INTO cbl_sources (id, repository, revision_sha, synced_at, created_at, updated_at)
             VALUES (1, 'JoshCLWren/CBL-ReadingLists', 'rev-1', NOW(), NOW(), NOW());
             INSERT INTO cbl_source_lists
               (id, source_id, source_path, name, declared_issue_count, content_hash,
                revision_sha, active, created_at, updated_at)
             VALUES (1, 1, 'DC/Green Lantern.cbl', 'Green Lantern', 1, 'h-old', 'rev-1', TRUE, NOW(), NOW());
             INSERT INTO external_identities
               (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
             SELECT n, 'comicvine', 'issue', '5000-' || n, '{}'::json, NOW(), NOW()
             FROM generate_series(1, 2) n;
             UPDATE comicvine_issues ci SET cover_image_url = v.url
             FROM (VALUES
               (1, 'https://comicvine.test/old-1.jpg'),
               (2, 'https://comicvine.test/new-2.jpg')
             ) AS v(id, url)
             WHERE ci.external_identity_id = v.id;
             INSERT INTO cbl_source_entries
               (id, list_id, \"position\", series_name, issue_number, volume_year,
                publication_year, external_issue_identity_id, created_at)
             VALUES
               (1, 1, 1, 'Old Title', '1', 2004, 2004, 1, NOW());",
        )
        .await
        .unwrap();

        // The page query reads the old revision's row.
        let old_rows = conn
            .query(
                "SELECT l.id, l.name, l.source_path, s.repository AS source_repository,
                        l.declared_issue_count, l.content_hash, l.revision_sha,
                        (SELECT COUNT(*)::int FROM cbl_source_entries e WHERE e.list_id = l.id) AS entry_count
                 FROM cbl_source_lists l
                 JOIN cbl_sources s ON s.id = l.source_id
                 WHERE l.id = 1",
                &[],
            )
            .await
            .unwrap();
        let mut old_items: Vec<CBLCatalogListItem> = old_rows.iter().map(map_item).collect();

        // A refresh replaces the entries and hash under the same list id.
        conn.batch_execute(
            "UPDATE cbl_source_lists
             SET content_hash = 'h-new', revision_sha = 'rev-2', updated_at = NOW()
             WHERE id = 1;
             DELETE FROM cbl_source_entries WHERE list_id = 1;
             INSERT INTO cbl_source_entries
               (id, list_id, \"position\", series_name, issue_number, volume_year,
                publication_year, external_issue_identity_id, created_at)
             VALUES
               (2, 1, 1, 'New Title', '2', 2010, 2010, 2, NOW());",
        )
        .await
        .unwrap();

        attach_previews(&conn, &mut old_items).await.unwrap();
        assert_eq!(old_items[0].entry_count, Some(1));
        assert!(
            old_items[0].preview_covers.is_empty(),
            "{:?}",
            old_items[0].preview_covers
        );
        assert_eq!(
            (old_items[0].year_start, old_items[0].year_end),
            (None, None)
        );

        // A fresh read of the new revision does get its own facts.
        let new_rows = conn
            .query(
                "SELECT l.id, l.name, l.source_path, s.repository AS source_repository,
                        l.declared_issue_count, l.content_hash, l.revision_sha,
                        (SELECT COUNT(*)::int FROM cbl_source_entries e WHERE e.list_id = l.id) AS entry_count
                 FROM cbl_source_lists l
                 JOIN cbl_sources s ON s.id = l.source_id
                 WHERE l.id = 1",
                &[],
            )
            .await
            .unwrap();
        let mut new_items: Vec<CBLCatalogListItem> = new_rows.iter().map(map_item).collect();
        attach_previews(&conn, &mut new_items).await.unwrap();
        assert_eq!(new_items[0].entry_count, Some(1));
        assert_eq!(new_items[0].preview_covers.len(), 1);
        assert_eq!(
            new_items[0].preview_covers[0].cover_image_url,
            "https://comicvine.test/new-2.jpg"
        );
        assert_eq!(
            (new_items[0].year_start, new_items[0].year_end),
            (Some(2010), Some(2010))
        );
    }
}
