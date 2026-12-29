//! Shared CBL catalog helpers for the canonical v2 CBL resources.
//!
//! The v1 issue-identity catalog reads (`GET /api/v1/issue-identity/cbl-sources/folders`
//! and `GET /api/v1/issue-identity/cbl-sources/browse`) are retired (#6766) and
//! return the native JSON 404. The v2 CBL routes reuse these ownership-free
//! helpers: reads only `cbl_sources` / `cbl_source_lists` and never joins
//! reader-owned tables, so results are identical for every authenticated account.

use crate::ApiError;
use axum::{
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use serde::Serialize;
use utoipa::ToSchema;

/// Python `MAX_FOLDER_LENGTH`, measured in characters.
const MAX_FOLDER_LENGTH: usize = 1000;
const ROOT_BREADCRUMB_NAME: &str = "All CBLs";
const MIRROR_NAME: &str = "CBL-ReadingLists";
const MIRROR_PATH_MARKER: &str = "/CBL-ReadingLists";
const PUBLIC_REPOSITORY: &str = "JoshCLWren/CBL-ReadingLists";
const PUBLIC_REPOSITORY_FALLBACK: &str = "CBL source";
const CATALOG_UNAVAILABLE_CODE: &str = "cbl_catalog_unavailable";
const CATALOG_UNAVAILABLE_MESSAGE: &str = "The shared CBL catalog is temporarily unavailable.";

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct CBLCatalogListItem {
    pub id: i32,
    pub name: String,
    pub source_path: String,
    pub source_repository: String,
    pub declared_issue_count: Option<i32>,
    pub entry_count: Option<i32>,
    pub content_hash: String,
    pub revision_sha: String,
    /// Up to three distinct catalog covers in source order (#7359).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub preview_covers: Vec<crate::cbl_catalog_preview::CBLPreviewCover>,
    /// Earliest declared publication year, when known.
    pub year_start: Option<i32>,
    /// Latest declared publication year, when known.
    pub year_end: Option<i32>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct CBLSourceFolder {
    pub name: String,
    pub path: String,
    pub direct_list_count: i32,
    pub total_list_count: i32,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct CBLBreadcrumb {
    pub name: String,
    pub path: String,
}

/// FastAPI/Pydantic validation error item shape (422).
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct ValidationErrorItem {
    #[serde(rename = "type")]
    pub error_type: String,
    pub loc: Vec<String>,
    pub msg: String,
    pub input: serde_json::Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ctx: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct ValidationErrorResponse {
    pub detail: Vec<ValidationErrorItem>,
}

#[derive(Debug)]
pub(crate) enum CatalogError {
    InvalidFolder(String),
    Validation(String),
    Unavailable,
    Database(ApiError),
}

impl From<ApiError> for CatalogError {
    fn from(error: ApiError) -> Self {
        CatalogError::Database(error)
    }
}

impl From<tokio_postgres::Error> for CatalogError {
    fn from(error: tokio_postgres::Error) -> Self {
        tracing::warn!(
            error_kind = crate::error_kind(&error),
            "CBL catalog query failed"
        );
        CatalogError::Unavailable
    }
}

fn catalog_error(status: StatusCode, code: &str, message: String) -> Response {
    (
        status,
        Json(serde_json::json!({"detail": {"code": code, "message": message}})),
    )
        .into_response()
}
impl IntoResponse for CatalogError {
    fn into_response(self) -> Response {
        match self {
            CatalogError::InvalidFolder(message) => {
                catalog_error(StatusCode::BAD_REQUEST, "invalid_folder", message)
            }
            CatalogError::Validation(message) => (
                StatusCode::UNPROCESSABLE_ENTITY,
                Json(serde_json::json!({"detail": message})),
            )
                .into_response(),
            CatalogError::Unavailable => catalog_error(
                StatusCode::SERVICE_UNAVAILABLE,
                CATALOG_UNAVAILABLE_CODE,
                CATALOG_UNAVAILABLE_MESSAGE.to_string(),
            ),
            CatalogError::Database(error) => error.into_response(),
        }
    }
}

/// Return True when the stored value looks like a local filesystem location.
///
/// Mirrors `app.services.cbl_source_public._is_filesystem_location`.
fn is_filesystem_location(value: &str) -> bool {
    value.starts_with('/') || value.starts_with("file:") || value.starts_with("mnt/")
}

/// Return a non-filesystem repository identity for public responses.
///
/// Mirrors `app.services.cbl_source_public.public_cbl_repository`.
pub(crate) fn public_cbl_repository(repository: &str) -> String {
    let normalized = repository.trim().replace('\\', "/");
    if !is_filesystem_location(&normalized) {
        return repository.to_string();
    }
    if normalized.trim_end_matches('/').ends_with(MIRROR_NAME)
        || normalized.contains(MIRROR_PATH_MARKER)
    {
        return PUBLIC_REPOSITORY.to_string();
    }
    PUBLIC_REPOSITORY_FALLBACK.to_string()
}

/// Validate and normalize a source-relative folder path.
///
/// Mirrors `normalize_cbl_folder_path`.
pub(crate) fn normalize_folder(raw: Option<&str>) -> Result<String, CatalogError> {
    let Some(folder) = raw else {
        return Ok(String::new());
    };
    if folder.trim().is_empty() {
        return Ok(String::new());
    }

    // Python `Query(max_length=1000)` rejects this before the handler with a 422.
    if folder.chars().count() > MAX_FOLDER_LENGTH {
        return Err(CatalogError::Validation(format!(
            "folder must be at most {MAX_FOLDER_LENGTH} characters"
        )));
    }
    if folder.contains('\\') {
        return Err(CatalogError::InvalidFolder(
            "folder must use '/' separators, not backslashes".to_string(),
        ));
    }
    if folder.chars().any(|c| (c as u32) < 32) {
        return Err(CatalogError::InvalidFolder(
            "folder must not contain control characters".to_string(),
        ));
    }
    for segment in folder.split('/') {
        if segment.is_empty() || segment == "." || segment == ".." {
            return Err(CatalogError::InvalidFolder(
                "folder must not contain empty, '.' or '..' path segments".to_string(),
            ));
        }
    }
    Ok(folder.to_string())
}

/// Zero-based prefix length used with SQL `substr`, counted in characters like Python `len()`.
fn folder_prefix_len(folder: &str) -> i32 {
    folder.chars().count() as i32 + 1
}

/// Build root-through-folder breadcrumbs for a normalized folder path.
pub(crate) fn breadcrumbs(folder: &str) -> Vec<CBLBreadcrumb> {
    let mut out = vec![CBLBreadcrumb {
        name: ROOT_BREADCRUMB_NAME.to_string(),
        path: String::new(),
    }];
    if folder.is_empty() {
        return out;
    }
    let mut cumulative = Vec::new();
    for segment in folder.split('/') {
        if segment.is_empty() {
            continue;
        }
        cumulative.push(segment.to_string());
        out.push(CBLBreadcrumb {
            name: segment.to_string(),
            path: cumulative.join("/"),
        });
    }
    out
}

/// Escape SQL `LIKE` metacharacters in a literal folder or search term.
pub(crate) fn escape_like(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}

#[derive(Debug, Clone)]
pub(crate) struct FolderSummary {
    pub(crate) folders: Vec<CBLSourceFolder>,
    pub(crate) direct_list_count: i32,
}

pub(crate) async fn read_folder(
    conn: &deadpool_postgres::Object,
    folder: &str,
) -> Result<FolderSummary, tokio_postgres::Error> {
    let (folder_like, prefix_len): (Option<String>, i32) = if folder.is_empty() {
        (None, 0)
    } else {
        (
            Some(format!("{}/%", escape_like(folder))),
            folder_prefix_len(folder),
        )
    };
    let child_segment: i32 = if folder.is_empty() {
        1
    } else {
        folder.matches('/').count() as i32 + 2
    };

    let folder_rows = conn
        .query(
            "SELECT
            split_part(l.source_path, '/', $2::int) AS name,
            COUNT(*) FILTER (WHERE array_length(string_to_array(l.source_path, '/'), 1) = $2::int + 1)::int AS direct_list_count,
            COUNT(*)::int AS total_list_count
         FROM cbl_source_lists l
         WHERE l.active IS TRUE
           AND ($1::text IS NULL OR l.source_path LIKE $1 ESCAPE '\\')
           AND strpos(substr(l.source_path, $3::int + 1), '/') > 0
         GROUP BY split_part(l.source_path, '/', $2::int)
         ORDER BY lower(split_part(l.source_path, '/', $2::int)) ASC, split_part(l.source_path, '/', $2::int) ASC",
            &[&folder_like, &child_segment, &prefix_len],
        )
        .await?;

    let mut folders = Vec::with_capacity(folder_rows.len());
    for row in &folder_rows {
        let name: String = row.get(0);
        let direct: i32 = row.get(1);
        let total: i32 = row.get(2);
        let path = if folder.is_empty() {
            name.clone()
        } else {
            format!("{folder}/{name}")
        };
        folders.push(CBLSourceFolder {
            name,
            path,
            direct_list_count: direct,
            total_list_count: total,
        });
    }

    let direct_row = conn
        .query_one(
            "SELECT COUNT(*)::int
         FROM cbl_source_lists l
         WHERE l.active IS TRUE
           AND ($1::text IS NULL OR l.source_path LIKE $1 ESCAPE '\\')
           AND strpos(substr(l.source_path, $2::int + 1), '/') = 0",
            &[&folder_like, &prefix_len],
        )
        .await?;
    let direct_list_count: i32 = direct_row.get(0);

    Ok(FolderSummary {
        folders,
        direct_list_count,
    })
}

