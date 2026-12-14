//! Bounded input normalization for the ambient cover pool.
//!
//! Every request is validated and clamped before a connection is checked out,
//! so an oversized page or a malformed cursor can never reach PostgreSQL.

use crate::ApiError;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use serde::Deserialize;

use super::{CoverPoolQuery, DEFAULT_PAGE, MAX_PAGE};

pub(super) struct Filters {
    pub(super) limit: i64,
    pub(super) after_id: i64,
    pub(super) seed: u64,
}

fn bound_limit(raw: Option<i64>, default: i64, maximum: i64) -> i64 {
    raw.unwrap_or(default).clamp(1, maximum)
}

pub(super) fn normalize(query: &CoverPoolQuery) -> Result<Filters, ApiError> {
    let (seed, after_id) = match query.page_token.as_deref() {
        None => (query.seed.unwrap_or_default(), 0),
        Some(token) => {
            let cursor = decode_cursor(token)?;
            if query.seed.is_some_and(|seed| seed != cursor.seed) {
                return Err(ApiError::BadRequest(
                    "Seed differs from cover pool page token".to_owned(),
                ));
            }
            (cursor.seed, i64::from(cursor.issue_id))
        }
    };
    Ok(Filters {
        limit: bound_limit(query.limit, DEFAULT_PAGE, MAX_PAGE),
        after_id,
        seed,
    })
}

#[derive(Debug, Deserialize)]
struct Cursor {
    seed: u64,
    issue_id: i32,
}

/// The sort key is derived from this pair in SQL, not trusted from the client.
pub(super) fn encode_cursor(seed: u64, issue_id: i32) -> String {
    URL_SAFE_NO_PAD.encode(format!(r#"{{"seed":{seed},"issue_id":{issue_id}}}"#))
}

fn decode_cursor(token: &str) -> Result<Cursor, ApiError> {
    let invalid = || ApiError::BadRequest("Invalid cover pool page token".to_owned());
    let bytes = URL_SAFE_NO_PAD.decode(token).map_err(|_| invalid())?;
    let cursor: Cursor = serde_json::from_slice(&bytes).map_err(|_| invalid())?;
    if cursor.issue_id <= 0 {
        return Err(invalid());
    }
    Ok(cursor)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cursor_round_trips_and_rejects_malformed_tokens() {
        let token = encode_cursor(13, 42);
        let cursor = decode_cursor(&token).unwrap();
        assert_eq!((cursor.seed, cursor.issue_id), (13, 42));
        assert!(decode_cursor("not-a-token").is_err());
        assert!(decode_cursor(&URL_SAFE_NO_PAD.encode("{}")).is_err());
        assert!(decode_cursor(&URL_SAFE_NO_PAD.encode(r#"{"seed":13,"issue_id":0}"#)).is_err());
        assert!(decode_cursor(&URL_SAFE_NO_PAD.encode(r#"{"seed":13,"issue_id":"bad"}"#)).is_err());
    }
}
