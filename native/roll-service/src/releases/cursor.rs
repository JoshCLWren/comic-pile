//! Opaque keyset cursor for the public releases list.
//!
//! The cursor records the last returned row's total sort key so the next page
//! starts strictly after it. No row is re-read or skipped when the ledger
//! changes between pages.

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use serde::{Deserialize, Serialize};

use crate::{db, ApiError};

/// Opaque keyset continuation for the public releases list.
///
/// Records the last returned row's total sort key so the next page starts
/// strictly after it. No row is re-read or skipped when the ledger changes
/// between pages.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct ReleaseCursor {
    pub(super) released_at: String,
    pub(super) sort_order: i32,
    pub(super) id: i32,
}

pub(super) fn encode_release_cursor(cursor: &ReleaseCursor) -> Result<String, ApiError> {
    let bytes = serde_json::to_vec(cursor)
        .map_err(|_| ApiError::Internal("Internal Server Error".to_string()))?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

pub(super) fn decode_release_cursor(token: &str) -> Result<ReleaseCursor, ApiError> {
    let invalid = || ApiError::BadRequest("Invalid release cursor".to_string());
    let raw = URL_SAFE_NO_PAD
        .decode(token.trim_end_matches('='))
        .map_err(|_| invalid())?;
    let cursor: ReleaseCursor = serde_json::from_slice(&raw).map_err(|_| invalid())?;
    if cursor.id < 1 || cursor.released_at.is_empty() || cursor.released_at.len() > 64 {
        return Err(invalid());
    }
    Ok(cursor)
}

/// A tampered cursor timestamp reaches PostgreSQL as a cast error; report it
/// as the same 400 as any other invalid cursor instead of a database 500.
pub(super) fn cursor_query_error(error: tokio_postgres::Error) -> ApiError {
    let invalid_timestamp = error
        .as_db_error()
        .is_some_and(|db| matches!(db.code().code(), "22007" | "22008"));
    if invalid_timestamp {
        ApiError::BadRequest("Invalid release cursor".to_string())
    } else {
        db::query_error(error)
    }
}
