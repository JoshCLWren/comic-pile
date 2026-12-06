//! Persistence row loading for canonical Reading Lists.
//!
//! Kept separate from the HTTP handlers so the list resource module stays
//! within its size ratchet while the owner-scoped row projection has one home.

use crate::{db, ApiError};

pub(crate) type ReadingListRow = (
    i32,
    String,
    Option<String>,
    String,
    String,
    String,
    i32,
    i32,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
);

pub(crate) async fn load_list(
    conn: &deadpool_postgres::Object,
    list_id: i32,
    user_id: i32,
) -> Result<Option<ReadingListRow>, ApiError> {
    let row = conn
        .query_opt(
            "SELECT l.id, l.name, l.description, l.mode, l.created_at::text, l.updated_at::text,
                    count(e.id)::int,
                    COALESCE(sl.list_version, 0), sl.source_revision_sha, sl.source_content_hash,
                    sl.selections_json::text, sl.overlap_decisions_json::text
             FROM custom_cbl_lists l
             LEFT JOIN custom_cbl_entries e ON e.list_id=l.id
             LEFT JOIN custom_cbl_source_links sl
                    ON sl.custom_cbl_list_id=l.id AND sl.user_id=l.user_id
             WHERE l.id=$1 AND l.user_id=$2
             GROUP BY l.id, sl.list_version, sl.source_revision_sha, sl.source_content_hash,
                      sl.selections_json, sl.overlap_decisions_json",
            &[&list_id, &user_id],
        )
        .await
        .map_err(db::query_error)?;
    Ok(row.map(|row| {
        (
            row.get(0),
            row.get(1),
            row.get(2),
            row.get(3),
            row.get(4),
            row.get(5),
            row.get(6),
            row.get(7),
            row.get(8),
            row.get(9),
            row.get(10),
            row.get(11),
        )
    }))
}

pub(crate) fn parse_json_or_none(value: Option<String>) -> Option<serde_json::Value> {
    value.and_then(|text| serde_json::from_str(&text).ok())
}
