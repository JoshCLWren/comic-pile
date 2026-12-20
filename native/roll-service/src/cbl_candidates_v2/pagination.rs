//! Cursor and bounded pagination helpers for the CBL candidates collection.

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use serde::{Deserialize, Serialize};

use crate::{issue_identity, ApiError};

/// Opaque cursor for CBL candidates pagination.
///
/// `k` is the total-ordered key of the last served candidate:
/// `(score desc, matched_input_count desc, source_coverage_percentage desc,
/// list_name asc, list_id asc)`. The unique `list_id` tie-break makes the
/// order total, so a row inserted between requests can never shift a row
/// across the cursor. `d` requests the page before `k`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct CblCandidatesPageCursor {
    pub(super) p: i64,
    pub(super) s: i64,
    pub(super) k: Vec<String>,
    #[serde(default)]
    pub(super) d: bool,
}

/// The exact order `compute_source_comparison` sorts candidates by, with the
/// descending fields negated so ordinary ascending `Ord` matches the response.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct CandidateOrderKey {
    neg_score: i32,
    neg_matched_input_count: i32,
    neg_source_coverage_percentage: i32,
    list_name: String,
    list_id: i32,
}

impl CandidateOrderKey {
    pub(super) fn of(candidate: &issue_identity::CblSourceComparisonMatch) -> Self {
        Self {
            neg_score: -candidate.score,
            neg_matched_input_count: -candidate.matched_input_count,
            neg_source_coverage_percentage: -candidate.source_coverage_percentage,
            list_name: candidate.list_name.clone(),
            list_id: candidate.list_id,
        }
    }

    pub(super) fn values(&self) -> Vec<String> {
        vec![
            (-self.neg_score).to_string(),
            (-self.neg_matched_input_count).to_string(),
            (-self.neg_source_coverage_percentage).to_string(),
            self.list_name.clone(),
            self.list_id.to_string(),
        ]
    }

    pub(super) fn parse(values: &[String]) -> Result<Self, ApiError> {
        let invalid = || ApiError::BadRequest("Invalid CBL candidates page token".to_string());
        if values.len() != 5 {
            return Err(invalid());
        }
        let parse = |raw: &String| raw.parse::<i32>().map_err(|_| invalid());
        Ok(Self {
            neg_score: parse(&values[0])?
                .checked_neg()
                .ok_or_else(|| invalid())?,
            neg_matched_input_count: parse(&values[1])?
                .checked_neg()
                .ok_or_else(|| invalid())?,
            neg_source_coverage_percentage: parse(&values[2])?
                .checked_neg()
                .ok_or_else(|| invalid())?,
            list_name: values[3].clone(),
            list_id: parse(&values[4])?,
        })
    }
}

/// Pagination constants for CBL candidates.
const CBL_CANDIDATES_DEFAULT_PAGE_SIZE: i64 = 50;
const CBL_CANDIDATES_MAX_PAGE_SIZE: i64 = 100;

/// Parse and validate the `page_size` parameter.
pub(super) fn parse_bounded_page_size(raw: Option<&str>) -> Result<i64, ApiError> {
    let Some(value) = raw else {
        return Ok(CBL_CANDIDATES_DEFAULT_PAGE_SIZE);
    };
    let parsed = value
        .parse::<i64>()
        .map_err(|_| ApiError::BadRequest("page_size must be an integer".to_string()))?;
    if !(1..=CBL_CANDIDATES_MAX_PAGE_SIZE).contains(&parsed) {
        return Err(ApiError::BadRequest(format!(
            "page_size must be between 1 and {CBL_CANDIDATES_MAX_PAGE_SIZE}"
        )));
    }
    Ok(parsed)
}

/// Parse and validate an opaque page cursor.
pub(super) fn parse_cbl_candidates_cursor(
    token: Option<&str>,
    page_size: i64,
) -> Result<Option<CblCandidatesPageCursor>, ApiError> {
    let Some(token) = token.filter(|value| !value.is_empty()) else {
        return Ok(None);
    };
    let cursor: CblCandidatesPageCursor = decode_cbl_candidates_cursor(token)?;
    if cursor.s != page_size || cursor.p < 1 {
        return Err(ApiError::BadRequest(
            "Invalid CBL candidates page token".to_string(),
        ));
    }
    CandidateOrderKey::parse(&cursor.k)?;
    Ok(Some(cursor))
}

/// Encode a CBL candidates page cursor as an opaque base64url string.
pub(super) fn encode_cbl_candidates_cursor(cursor: &CblCandidatesPageCursor) -> String {
    let bytes = serde_json::to_vec(cursor).unwrap_or_else(|_| Vec::new());
    URL_SAFE_NO_PAD.encode(bytes)
}

/// Decode a CBL candidates page cursor from an opaque base64url string.
fn decode_cbl_candidates_cursor(token: &str) -> Result<CblCandidatesPageCursor, ApiError> {
    let bytes = URL_SAFE_NO_PAD
        .decode(token)
        .map_err(|_| ApiError::BadRequest("Invalid CBL candidates page token".to_string()))?;
    serde_json::from_slice(&bytes)
        .map_err(|_| ApiError::BadRequest("Invalid CBL candidates page token".to_string()))
}

