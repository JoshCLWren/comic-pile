//! Cheap authenticated library validators for Queue and graph reads (#7634).
//!
//! Read the version BEFORE the representation. A concurrent writer may cause a
//! conservative extra 200, but can never label an old body with a newer version.
use crate::{auth::VerifiedAccessClaims, roll_resources::pool_version, ApiError, AppState};
use axum::{
    extract::{FromRequestParts, Request},
    http::{header, HeaderMap, HeaderValue, Method, StatusCode},
    response::{IntoResponse, Response},
};
use sha2::{Digest, Sha256};
use std::{collections::HashSet, sync::Arc};

pub(super) async fn prepare(
    state: Arc<AppState>,
    request: Request,
) -> Result<(Request, Option<String>), ApiError> {
    if request.method() != Method::GET {
        return Ok((request, None));
    }
    let stale_days = match request.uri().path() {
        "/api/v2/threads" => match crate::threads::revalidation::validate(request.uri()) {
            Ok(days) => days,
            // Let the normal extractors/handler preserve their exact error
            // contract (including malformed query deserialization).
            Err(_) => return Ok((request, None)),
        },
        "/api/v2/reading-graph" => None,
        _ => return Ok((request, None)),
    };
    let (mut parts, body) = request.into_parts();
    let claims = VerifiedAccessClaims::from_request_parts(&mut parts, &state).await?;
    let (user_id, version, day, stale_boundary) =
        pool_version::library_current(&state, &claims, stale_days).await?;
    // The shared validator also binds the deploy and the Chicago release day.
    let pool = pool_version::etag(version, &day, &HashSet::new());
    let key = serde_json::to_vec(&(
        "library-v1",
        claims.username(),
        user_id,
        parts.uri.path(),
        parts.uri.query().unwrap_or(""),
        pool,
        stale_boundary,
    ))
    .map_err(|_| ApiError::Internal("Invalid library validator".into()))?;
    let digest = Sha256::digest(key);
    let hex: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
    Ok((
        Request::from_parts(parts, body),
        Some(format!("W/\"{hex}\"")),
    ))
}

pub(super) fn set_validator(headers: &mut HeaderMap, validator: &str) {
    if let Ok(value) = HeaderValue::from_str(validator) {
        headers.insert(header::ETAG, value);
    }
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-cache"),
    );
    headers.append(
        header::VARY,
        HeaderValue::from_static("Authorization, Cookie"),
    );
}

pub(super) fn not_modified(validator: &str) -> Response {
    let mut response = StatusCode::NOT_MODIFIED.into_response();
    set_validator(response.headers_mut(), validator);
    response
}
