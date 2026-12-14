//! Bounded input normalization for the ambient cover pool.
//!
//! Every request is validated and clamped before a connection is checked out,
//! so an oversized page or a malformed cursor can never reach PostgreSQL.

use crate::ApiError;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use serde_json::Value;

use super::{CoverPoolQuery, DEFAULT_PAGE, MAX_PAGE};

pub(super) struct Filters {
    pub(super) limit: i64,
    pub(super) after_id: i64,
}

fn bound_limit(raw: Option<i64>, default: i64, maximum: i64) -> i64 {
    raw.unwrap_or(default).clamp(1, maximum)
}

pub(super) fn normalize(query: &CoverPoolQuery) -> Result<Filters, ApiError> {
    let after_id = match query.page_token.as_deref() {
        None => 0,
        Some(token) => decode_cursor(token)?,
    };
    Ok(Filters {
        limit: bound_limit(query.limit, DEFAULT_PAGE, MAX_PAGE),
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
        .map_err(|_| ApiError::BadRequest("Invalid cover pool page token".to_owned()))?;
    let value: Value = serde_json::from_slice(&bytes)
        .map_err(|_| ApiError::BadRequest("Invalid cover pool page token".to_owned()))?;
    value
        .get("issue_id")
        .and_then(Value::as_i64)
        .filter(|id| *id > 0)
        .ok_or_else(|| ApiError::BadRequest("Invalid cover pool page token".to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cursor_round_trips_and_rejects_malformed_tokens() {
        let token = encode_cursor(42);
        assert_eq!(decode_cursor(&token).unwrap(), 42);
        assert!(decode_cursor("not-a-token").is_err());
        assert!(decode_cursor(&URL_SAFE_NO_PAD.encode("{}")).is_err());
        assert!(decode_cursor(&URL_SAFE_NO_PAD.encode(r#"{"issue_id":0}"#)).is_err());
        assert!(decode_cursor(&URL_SAFE_NO_PAD.encode(r#"{"issue_id":"bad"}"#)).is_err());
    }
}
