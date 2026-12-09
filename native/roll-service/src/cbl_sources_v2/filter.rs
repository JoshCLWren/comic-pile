//! Filter, ordering and opaque cursor parsing for the canonical CBL catalog (#5712).

use crate::{cbl_catalog, ApiError};
use cbl_catalog::CatalogError;

impl std::fmt::Display for CatalogError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidFolder(message) | Self::Validation(message) => {
                write!(formatter, "{message}")
            }
            Self::FolderNotFound(folder) => write!(formatter, "CBL folder not found: {folder}"),
            Self::ValidationItems(items) => write!(
                formatter,
                "{}",
                items
                    .first()
                    .map_or_else(|| "invalid query".to_string(), |item| item.msg.clone())
            ),
            Self::Unavailable => write!(
                formatter,
                "The shared CBL catalog is temporarily unavailable."
            ),
            Self::Database(error) => write!(formatter, "{error}"),
        }
    }
}

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use serde::{Deserialize, Serialize};

pub(crate) const DEFAULT_PAGE_SIZE: i64 = 50;
pub(crate) const MAX_PAGE_SIZE: i64 = 100;
pub(crate) const MAX_OCCURRENCE_PAGE_SIZE: i64 = 200;
pub(crate) const MAX_FILTER_LENGTH: usize = 1000;
pub(crate) const MAX_SEARCH_LENGTH: usize = 200;
pub(crate) const MAX_COMICVINE_ID_LENGTH: usize = 100;

pub(crate) fn bad_page_token() -> ApiError {
    ApiError::BadRequest("Invalid CBL page token".to_string())
}

pub(crate) fn bad_filter(detail: &str) -> ApiError {
    ApiError::BadRequest(format!("Invalid CBL filter: {detail}"))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SourceFilter {
    /// Whole shared catalog, used by discovery when no search term is supplied.
    All,
    Folder(String),
    Search(String),
}

impl SourceFilter {
    pub(crate) fn canonical(&self) -> String {
        match self {
            Self::All => "all".to_string(),
            Self::Folder(folder) => format!("folder:{folder}"),
            Self::Search(term) => format!("q:{term}"),
        }
    }
}

/// Parse the single `filter` parameter into a folder browse or catalog search.
/// The literal spellings are part of the HTTP contract; callers must not send
/// raw SQL or a private-list identifier.
pub(crate) fn parse_source_filter(raw: Option<&str>) -> Result<SourceFilter, ApiError> {
    let value = raw.unwrap_or("").trim();
    if value.is_empty() {
        return Ok(SourceFilter::Folder(String::new()));
    }
    if value.chars().count() > MAX_FILTER_LENGTH {
        return Err(bad_filter("filter must be at most 1000 characters"));
    }
    if value.eq_ignore_ascii_case("all") || value == "*" {
        return Ok(SourceFilter::All);
    }
    if let Some(rest) = value.strip_prefix("folder:") {
        let folder = cbl_catalog::normalize_folder(Some(rest.trim()))
            .map_err(|error| bad_filter(&error.to_string()))?;
        return Ok(SourceFilter::Folder(folder));
    }
    let term = value.strip_prefix("q:").unwrap_or(value).trim();
    if term.is_empty() {
        return Err(bad_filter("search term must not be empty"));
    }
    if term.chars().count() > MAX_SEARCH_LENGTH {
        return Err(bad_filter("search term must be at most 200 characters"));
    }
    Ok(SourceFilter::Search(term.to_string()))
}

/// Canonical, allowlisted ordering. Both spellings of the path order collapse
/// to one token value so a reordered token can never be replayed silently.
pub(crate) fn parse_order_by(raw: Option<&str>) -> Result<String, ApiError> {
    let value = raw.unwrap_or("name").trim();
    match value {
        "" | "name" => Ok("name".to_string()),
        "path" | "source_path" => Ok("path".to_string()),
        _ => Err(ApiError::BadRequest(
            "order_by must be one of: name, path".to_string(),
        )),
    }
}

pub(crate) fn order_by_sql(order_by: &str) -> &'static str {
    match order_by {
        "path" => "l.source_path ASC, l.name ASC, l.id ASC",
        _ => "l.name ASC, l.source_path ASC, l.id ASC",
    }
}

/// Parse a bounded positive integer query parameter.
pub(crate) fn parse_bounded_int(
    field: &str,
    raw: Option<&str>,
    default: i64,
    max: i64,
) -> Result<i64, ApiError> {
    let Some(value) = raw else {
        return Ok(default);
    };
    let parsed = value
        .parse::<i64>()
        .map_err(|_| ApiError::BadRequest(format!("{field} must be an integer")))?;
    if !(1..=max).contains(&parsed) {
        return Err(ApiError::BadRequest(format!(
            "{field} must be between 1 and {max}"
        )));
    }
    Ok(parsed)
}

pub(crate) fn parse_nonnegative_int(
    field: &str,
    raw: Option<&str>,
    default: i64,
) -> Result<i64, ApiError> {
    let Some(value) = raw else {
        return Ok(default);
    };
    let parsed = value
        .parse::<i64>()
        .map_err(|_| ApiError::BadRequest(format!("{field} must be an integer")))?;
    if parsed < 0 {
        return Err(ApiError::BadRequest(format!("{field} must be at least 0")));
    }
    Ok(parsed)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct SourcePageCursor {
    pub(crate) p: i64,
    pub(crate) f: String,
    pub(crate) o: String,
    pub(crate) s: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct OccurrencePageCursor {
    pub(crate) o: i64,
    pub(crate) s: i64,
    /// The effective page limit: binding it prevents a replay with a different
    /// `limit` from silently changing the continuation stride.
    pub(crate) l: i64,
    pub(crate) f: String,
}

/// Opaque cursor for reading-list CBL candidate pages: binds offset, page size
/// and list id so a replayed token with different bounds is rejected (AIP-132).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct CandidatesPageCursor {
    pub(crate) o: i64,
    pub(crate) s: i64,
    pub(crate) l: i64,
    pub(crate) f: String,
}

/// Decode and validate a reading-list candidates page cursor. Returns the
/// offset to resume from, or an error when the token is invalid or bound to a
/// different list/page size.
pub(crate) fn candidates_cursor(
    token: Option<&str>,
    list_id: &str,
    page_size: i64,
) -> Result<i64, ApiError> {
    let Some(token) = token.filter(|value| !value.is_empty()) else {
        return Ok(0);
    };
    let cursor: CandidatesPageCursor = decode_cursor(token)?;
    if cursor.s != page_size || cursor.l != page_size || cursor.f != list_id {
        return Err(bad_page_token());
    }
    Ok(cursor.o)
}

pub(crate) fn encode_cursor<T: Serialize>(cursor: &T) -> String {
    #[allow(clippy::expect_used)]
    let bytes = serde_json::to_vec(cursor).expect("page cursor is serializable");
    URL_SAFE_NO_PAD.encode(bytes)
}

pub(crate) fn decode_cursor<T: serde::de::DeserializeOwned>(token: &str) -> Result<T, ApiError> {
    let bytes = URL_SAFE_NO_PAD
        .decode(token)
        .map_err(|_| bad_page_token())?;
    serde_json::from_slice(&bytes).map_err(|_| bad_page_token())
}

pub(crate) fn source_cursor(
    token: Option<&str>,
    filter: &SourceFilter,
    order_by: &str,
    page_size: i64,
) -> Result<Option<SourcePageCursor>, ApiError> {
    let Some(token) = token.filter(|value| !value.is_empty()) else {
        return Ok(None);
    };
    let cursor: SourcePageCursor = decode_cursor(token)?;
    if cursor.f != filter.canonical()
        || cursor.o != order_by
        || cursor.s != page_size
        || cursor.p < 1
    {
        return Err(bad_page_token());
    }
    Ok(Some(cursor))
}

pub(crate) fn occurrence_cursor(
    token: Option<&str>,
    issue_id: &str,
    page_size: i64,
    limit: i64,
) -> Result<Option<OccurrencePageCursor>, ApiError> {
    let Some(token) = token.filter(|value| !value.is_empty()) else {
        return Ok(None);
    };
    let cursor: OccurrencePageCursor = decode_cursor(token)?;
    if cursor.f != issue_id || cursor.s != page_size || cursor.l != limit || cursor.o < 0 {
        return Err(bad_page_token());
    }
    Ok(Some(cursor))
}

pub(crate) fn page_offset(page: i64, page_size: i64) -> Result<i64, ApiError> {
    page.checked_sub(1)
        .and_then(|value| value.checked_mul(page_size))
        .ok_or_else(bad_page_token)
}

/// Parse one exact Comic Vine issue id out of the occurrence filter.
pub(crate) fn parse_occurrence_filter(raw: Option<&str>) -> Result<String, ApiError> {
    let value = raw.unwrap_or("").trim();
    let issue_id = value
        .strip_prefix("comicvine_issue_id:")
        .unwrap_or(value)
        .trim();
    if issue_id.is_empty() {
        return Err(ApiError::Unprocessable(
            "cblOccurrences filter requires a Comic Vine issue id".to_string(),
        ));
    }
    if issue_id.chars().count() > MAX_COMICVINE_ID_LENGTH {
        return Err(bad_filter(
            "comicvine_issue_id must be at most 100 characters",
        ));
    }
    Ok(issue_id.to_string())
}
