//! Bounded discovery query for shared CBL definitions (#6944).
//!
//! The list operation searches the definition name literally and
//! case-insensitively (`strpos(lower(name), lower(q))`), so `%` and `_` are
//! ordinary characters, never SQL wildcards. It excludes the caller's own or
//! followed Reading Lists unless `include_mine=true` is requested (#7355).
//! `page_token` is an opaque keyset cursor holding the last row's
//! `(lower(name), id)` sort key and bound to the canonical search term and
//! ownership filter: replaying a token under a different query or filter is
//! rejected instead of silently returning an unrelated window.

use crate::ApiError;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use serde::{Deserialize, Serialize};

pub(crate) const MAX_PAGE_SIZE: i32 = 50;
pub(crate) const DEFAULT_PAGE_SIZE: i32 = 20;
/// Matches the shared catalog's search bound.
pub(crate) const MAX_SEARCH_LENGTH: usize = 200;

fn bad_page_token() -> ApiError {
    ApiError::BadRequest("Invalid page_token".to_string())
}

/// One validated page request: bounded size, bound search, replay-checked
/// keyset position.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DefinitionPageRequest {
    pub page_size: i32,
    /// Last row already served, as `(lower(name), id)`. `None` starts at the
    /// first row.
    pub after: Option<(String, i32)>,
    /// Trimmed literal search term; `None` browses the whole catalog.
    pub search: Option<String>,
    /// When false (the default), hide lists the caller follows or authored.
    pub include_mine: bool,
}

/// Opaque cursor payload. Field names stay short because the token is sent on
/// every continuation request; the shape is private to this module.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct DefinitionPageCursor {
    /// Name of the last served row (compared through the database's `lower`
    /// so the cursor matches the ORDER BY expression exactly).
    n: String,
    /// Unique id tie-break of the last served row.
    i: i32,
    /// Canonical search term the token was issued under ("" browses).
    q: String,
    /// Ownership filter the token was issued under (default false for old tokens).
    #[serde(default)]
    m: bool,
}

fn canonical_query(search: Option<&str>) -> &str {
    search.unwrap_or("")
}

fn normalize_search(raw: Option<&str>) -> Result<Option<String>, ApiError> {
    let Some(value) = raw else {
        return Ok(None);
    };
    if value.chars().count() > MAX_SEARCH_LENGTH {
        return Err(ApiError::BadRequest(format!(
            "q must be at most {MAX_SEARCH_LENGTH} characters"
        )));
    }
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.contains('\0') {
        return Err(ApiError::BadRequest(
            "q must not contain NUL characters".to_string(),
        ));
    }
    Ok(Some(trimmed.to_string()))
}

fn decode_cursor(token: &str) -> Result<DefinitionPageCursor, ApiError> {
    let bytes = URL_SAFE_NO_PAD
        .decode(token)
        .map_err(|_| bad_page_token())?;
    serde_json::from_slice(&bytes).map_err(|_| bad_page_token())
}

/// Encode the continuation cursor for the next page. The search term is part
/// of the payload so it can be checked against the next request.
pub(crate) fn encode_cursor(
    last_name: &str,
    last_id: i32,
    search: Option<&str>,
    include_mine: bool,
) -> String {
    let cursor = DefinitionPageCursor {
        n: last_name.to_string(),
        i: last_id,
        q: canonical_query(search).to_string(),
        m: include_mine,
    };
    #[allow(clippy::expect_used)]
    // A struct of a String and two scalars always serializes.
    let bytes = serde_json::to_vec(&cursor).expect("page cursor is serializable");
    URL_SAFE_NO_PAD.encode(bytes)
}

/// Validate page size, search term and cursor binding in one place.
pub(crate) fn parse_page_request(
    page_size: Option<i32>,
    page_token: Option<&str>,
    raw_search: Option<&str>,
    include_mine: Option<bool>,
) -> Result<DefinitionPageRequest, ApiError> {
    let page_size = page_size.unwrap_or(DEFAULT_PAGE_SIZE);
    if !(1..=MAX_PAGE_SIZE).contains(&page_size) {
        return Err(ApiError::BadRequest(format!(
            "page_size must be between 1 and {MAX_PAGE_SIZE}"
        )));
    }
    let search = normalize_search(raw_search)?;
    let include_mine = include_mine.unwrap_or(false);
    let after = match page_token.filter(|token| !token.is_empty()) {
        None => None,
        Some(token) => {
            let cursor = decode_cursor(token)?;
            if cursor.i < 0
                || cursor.q != canonical_query(search.as_deref())
                || cursor.m != include_mine
            {
                return Err(bad_page_token());
            }
            Some((cursor.n, cursor.i))
        }
    };
    Ok(DefinitionPageRequest {
        page_size,
        after,
        search,
        include_mine,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_and_blank_search_browse_the_same_cursor_space() {
        let browse = parse_page_request(None, None, None, None).unwrap();
        let blank = parse_page_request(None, None, Some("   "), None).unwrap();
        assert_eq!(browse, blank);
        assert_eq!(browse.search, None);
        assert!(!browse.include_mine);
        let token = encode_cursor("shared", 20, None, false);
        assert!(parse_page_request(None, Some(&token), Some(""), None).is_ok());
    }

    #[test]
    fn search_is_trimmed_and_bounded() {
        let request = parse_page_request(None, None, Some("  Event  "), None).unwrap();
        assert_eq!(request.search.as_deref(), Some("Event"));
        let too_long = "x".repeat(MAX_SEARCH_LENGTH + 1);
        assert!(parse_page_request(None, None, Some(&too_long), None).is_err());
        assert!(parse_page_request(None, None, Some("bad\0term"), None).is_err());
    }

    #[test]
    fn cursor_round_trips_and_rejects_a_different_query_or_filter() {
        let token = encode_cursor("Shared", 40, Some("Shared"), false);
        let request = parse_page_request(Some(10), Some(&token), Some("Shared"), None).unwrap();
        assert_eq!(request.after, Some(("Shared".to_string(), 40)));
        assert_eq!(request.page_size, 10);
        assert!(!request.include_mine);
        assert!(
            parse_page_request(Some(10), Some(&token), Some("Other"), None).is_err(),
            "a token must not be replayable under a different search"
        );
        assert!(
            parse_page_request(Some(10), Some(&token), Some("Shared"), Some(true)).is_err(),
            "a token must not be replayable under a different ownership filter"
        );
        assert!(
            parse_page_request(Some(10), Some(&token), None, None).is_err(),
            "a filtered token must not resume an unfiltered browse"
        );
        let mine_token = encode_cursor("Shared", 40, Some("Shared"), true);
        assert!(
            parse_page_request(Some(10), Some(&mine_token), Some("Shared"), Some(true)).is_ok(),
            "the same filter resumes its own token"
        );
    }

    #[test]
    fn malformed_and_negative_cursors_are_rejected() {
        assert!(parse_page_request(None, Some("not-base64"), None, None).is_err());
        let negative = URL_SAFE_NO_PAD.encode(r#"{"n":"x","i":-1,"q":""}"#);
        assert!(parse_page_request(None, Some(&negative), None, None).is_err());
    }

    #[test]
    fn page_size_is_bounded_before_any_query() {
        for invalid in [-1, 0, MAX_PAGE_SIZE + 1, i32::MAX] {
            assert!(
                parse_page_request(Some(invalid), None, None, None).is_err(),
                "page_size {invalid} must be rejected"
            );
        }
        for valid in [1, DEFAULT_PAGE_SIZE, MAX_PAGE_SIZE] {
            assert_eq!(
                parse_page_request(Some(valid), None, None, None)
                    .unwrap()
                    .page_size,
                valid
            );
        }
    }
}
