//! Private, representation-specific validator for the full showcase read.
use super::order::Cursor;
use crate::ApiError;
use axum::http::{header, HeaderMap, HeaderValue};
use sha2::{Digest, Sha256};

#[cfg(test)]
thread_local! {
    pub(super) static FULL_LOADS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

pub(super) fn validator(
    reader: i32,
    zone: &str,
    day: &str,
    cursor: Cursor,
    version: i64,
) -> String {
    let build =
        std::env::var("VERCEL_GIT_COMMIT_SHA").unwrap_or_else(|_| env!("CARGO_PKG_VERSION").into());
    let digest = Sha256::digest(format!(
        "showcase-v1|{build}|{reader}|{zone}|{day}|{}|{}|{version}",
        cursor.seed, cursor.offset
    ));
    let hex: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
    format!("W/\"{hex}\"")
}

pub(super) fn headers(etag: &str, seconds_to_midnight: i64) -> Result<HeaderMap, ApiError> {
    let mut headers = HeaderMap::new();
    headers.insert(
        header::ETAG,
        HeaderValue::from_str(etag)
            .map_err(|_| ApiError::Internal("invalid showcase validator".into()))?,
    );
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_str(&format!("private, max-age={seconds_to_midnight}"))
            .map_err(|_| ApiError::Internal("invalid cache-control value".into()))?,
    );
    headers.append(header::VARY, HeaderValue::from_static("X-Reader-Timezone"));
    headers.append(
        header::VARY,
        HeaderValue::from_static("Authorization, Cookie"),
    );
    Ok(headers)
}

#[cfg(test)]
mod tests;
