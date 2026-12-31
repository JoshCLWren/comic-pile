//! Bounded input normalization for the library search resource.
//!
//! Every request is validated and clamped here before a connection is checked
//! out, so an over-long query, an oversized page or a malformed facet identity
//! can never reach PostgreSQL.

use crate::ApiError;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use serde_json::Value;

use super::{FacetsQuery, SearchQuery};

pub(super) const DEFAULT_FACET_LIMIT: i64 = 10;
pub(super) const MAX_FACET_LIMIT: i64 = 50;
pub(super) const DEFAULT_SEARCH_LIMIT: i64 = 25;
pub(super) const MAX_SEARCH_LIMIT: i64 = 100;
const MAX_QUERY_LENGTH: usize = 100;
const MAX_FILTER_VALUES: usize = 20;

/// Normalized, bounded filter set shared by both handlers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Filters {
    /// `ILIKE` pattern including both wildcards and literal escaping.
    pub(super) pattern: Option<String>,
    pub(super) trimmed_query: Option<String>,
    /// Query normalized for punctuation-insensitive title matching.
    pub(super) normalized_query: Option<String>,
    pub(super) scope: String,
    pub(super) tags: Vec<i32>,
    pub(super) kinds: Vec<String>,
    pub(super) values: Vec<String>,
    pub(super) limit: i64,
    pub(super) after_id: i64,
}

/// Reject over-long input and build a literal `ILIKE` pattern with an explicit
/// escape character so `%`, `_` and `\` in a reader query stay literal.
pub(super) fn like_filter(raw: Option<&str>) -> Result<(Option<String>, Option<String>), ApiError> {
    let Some(trimmed) = raw.map(str::trim).filter(|value| !value.is_empty()) else {
        return Ok((None, None));
    };
    if trimmed.chars().count() > MAX_QUERY_LENGTH {
        return Err(ApiError::BadRequest(format!(
            "q must be at most {MAX_QUERY_LENGTH} characters"
        )));
    }
    let escaped = trimmed
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_");
    Ok((Some(format!("%{escaped}%")), Some(trimmed.to_owned())))
}

/// Split a bounded comma-separated filter list. Several values in one facet
/// group are OR-ed; a duplicate value is harmless because matching is set-based.
fn split_filter_values(raw: Option<&str>) -> Vec<&str> {
    raw.unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .collect()
}

fn bound_limit(raw: Option<i64>, default: i64, maximum: i64) -> i64 {
    raw.unwrap_or(default).clamp(1, maximum)
}

pub(super) fn normalize_facets(query: &FacetsQuery) -> Result<Filters, ApiError> {
    let (pattern, trimmed_query) = like_filter(query.q.as_deref())?;
    let normalized_query = trimmed_query
        .as_deref()
        .map(crate::search_normalize::normalize_search_text);
    Ok(Filters {
        pattern,
        trimmed_query,
        normalized_query,
        scope: "library".to_owned(),
        tags: Vec::new(),
        kinds: Vec::new(),
        values: Vec::new(),
        limit: bound_limit(query.limit, DEFAULT_FACET_LIMIT, MAX_FACET_LIMIT),
        after_id: 0,
    })
}

pub(super) fn normalize_search(query: &SearchQuery) -> Result<Filters, ApiError> {
    let (pattern, trimmed_query) = like_filter(query.q.as_deref())?;
    let normalized_query = trimmed_query
        .as_deref()
        .map(crate::search_normalize::normalize_search_text);
    let scope = match query.scope.as_deref().map(str::trim) {
        None | Some("") => "library".to_owned(),
        Some("library") => "library".to_owned(),
        Some("queue") => "queue".to_owned(),
        Some(other) => {
            return Err(ApiError::BadRequest(format!(
                "Unknown library search scope '{other}'"
            )))
        }
    };
    let mut tags = Vec::new();
    for raw in split_filter_values(query.tags.as_deref()) {
        let id: i32 = raw
            .parse()
            .map_err(|_| ApiError::BadRequest(format!("Invalid tag id '{raw}'")))?;
        if !tags.contains(&id) {
            tags.push(id);
        }
    }
    let mut kinds = Vec::new();
    let mut values = Vec::new();
    for (kind, refs) in [
        ("character", query.character.as_deref()),
        ("team", query.team.as_deref()),
        ("creator", query.creator.as_deref()),
        ("story_arc", query.story_arc.as_deref()),
    ] {
        for value in split_filter_values(refs) {
            if value.len() > 18 || !value.bytes().all(|byte| byte.is_ascii_digit()) {
                return Err(ApiError::BadRequest(format!(
                    "Invalid {kind} facet identity '{value}'"
                )));
            }
            if !kinds
                .iter()
                .zip(values.iter())
                .any(|(known_kind, known_value)| known_kind == kind && known_value == value)
            {
                kinds.push(kind.to_owned());
                values.push(value.to_owned());
            }
        }
    }
    if kinds.len() + tags.len() > MAX_FILTER_VALUES {
        return Err(ApiError::BadRequest(format!(
            "At most {MAX_FILTER_VALUES} facet and tag filters are allowed"
        )));
    }
    let after_id = match query.page_token.as_deref() {
        None => 0,
        Some(token) => decode_cursor(token)?,
    };
    Ok(Filters {
        pattern,
        trimmed_query,
        normalized_query,
        scope,
        tags,
        kinds,
        values,
        limit: bound_limit(query.limit, DEFAULT_SEARCH_LIMIT, MAX_SEARCH_LIMIT),
        after_id,
    })
}

/// Encode a keyset cursor as opaque base64url JSON.
pub(super) fn encode_cursor(issue_id: i32) -> String {
    URL_SAFE_NO_PAD.encode(format!("{{\"issue_id\":{issue_id}}}"))
}

fn decode_cursor(token: &str) -> Result<i64, ApiError> {
    let bytes = URL_SAFE_NO_PAD
        .decode(token)
        .map_err(|_| ApiError::BadRequest("Invalid library search page token".to_owned()))?;
    let value: Value = serde_json::from_slice(&bytes)
        .map_err(|_| ApiError::BadRequest("Invalid library search page token".to_owned()))?;
    value
        .get("issue_id")
        .and_then(Value::as_i64)
        .filter(|id| *id > 0)
        .ok_or_else(|| ApiError::BadRequest("Invalid library search page token".to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_query_rejects_oversized_and_non_numeric_facet_identities() {
        let query = SearchQuery {
            character: Some("abc".to_owned()),
            ..SearchQuery::default()
        };
        assert!(matches!(
            normalize_search(&query),
            Err(ApiError::BadRequest(_))
        ));
        let query = SearchQuery {
            team: Some("1".repeat(19)),
            ..SearchQuery::default()
        };
        assert!(matches!(
            normalize_search(&query),
            Err(ApiError::BadRequest(_))
        ));
    }

    #[test]
    fn searches_are_bounded_before_any_database_work() {
        let query = SearchQuery {
            limit: Some(i64::MAX),
            ..SearchQuery::default()
        };
        assert_eq!(normalize_search(&query).unwrap().limit, MAX_SEARCH_LIMIT);
        let query = SearchQuery {
            limit: Some(-5),
            ..SearchQuery::default()
        };
        assert_eq!(normalize_search(&query).unwrap().limit, 1);
        let facets = FacetsQuery {
            limit: Some(i64::MAX),
            ..FacetsQuery::default()
        };
        assert_eq!(normalize_facets(&facets).unwrap().limit, MAX_FACET_LIMIT);
    }

    #[test]
    fn query_is_literal_and_cursor_round_trips() {
        let (pattern, trimmed) = like_filter(Some("  a%b_c\\d  ")).unwrap();
        assert_eq!(trimmed.as_deref(), Some("a%b_c\\d"));
        assert_eq!(pattern.as_deref(), Some("%a\\%b\\_c\\\\d%"));
        let token = encode_cursor(42);
        assert_eq!(decode_cursor(&token).unwrap(), 42);
        assert!(decode_cursor("not-a-token").is_err());
        assert!(decode_cursor(&URL_SAFE_NO_PAD.encode("{}")).is_err());
    }

    #[test]
    fn unknown_scope_and_too_many_filters_are_rejected() {
        let query = SearchQuery {
            scope: Some("secret".to_owned()),
            ..SearchQuery::default()
        };
        assert!(matches!(
            normalize_search(&query),
            Err(ApiError::BadRequest(_))
        ));
        let query = SearchQuery {
            tags: Some(
                (1..=21)
                    .map(|id| id.to_string())
                    .collect::<Vec<_>>()
                    .join(","),
            ),
            ..SearchQuery::default()
        };
        assert!(matches!(
            normalize_search(&query),
            Err(ApiError::BadRequest(_))
        ));
    }
}
