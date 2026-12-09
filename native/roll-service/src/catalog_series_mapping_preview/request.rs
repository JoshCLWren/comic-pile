//! Request contract for `app/schemas/catalog.py::SeriesMappingPreviewRequest`.

use crate::{
    preview_validation::{parse_body_object, required_int, required_str, validation_failed},
    ApiError,
};
use serde::Deserialize;
use serde_json::Value;
use utoipa::ToSchema;

/// Scope mode used when the caller does not pin one.
pub const SCOPE_MODE_CONFIRMED_ORIGIN: &str = "confirmed_origin";

/// Default scope mode, matching the Python default.
pub fn default_scope_mode() -> String {
    SCOPE_MODE_CONFIRMED_ORIGIN.to_string()
}

/// Request contract for `app/schemas/catalog.py::SeriesMappingPreviewRequest`.
#[derive(Debug, Deserialize, ToSchema)]
pub struct SeriesMappingPreviewRequest {
    pub origin_issue_id: i32,
    pub provider: String,
    pub provider_series_external_id: String,
    #[serde(default = "default_scope_mode")]
    pub scope_mode: String,
}

pub fn parse_request(body: &[u8]) -> Result<SeriesMappingPreviewRequest, ApiError> {
    let map = parse_body_object(body)?;
    let origin_issue_id = i32::try_from(required_int(&map, "origin_issue_id")?)
        .ok()
        .filter(|id| *id >= 1)
        .ok_or_else(validation_failed)?;
    let provider = required_str(&map, "provider")?.to_string();
    if provider != "comicvine" {
        return Err(validation_failed());
    }
    let provider_series_external_id =
        required_str(&map, "provider_series_external_id")?.to_string();
    if provider_series_external_id.is_empty() {
        return Err(validation_failed());
    }
    let scope_mode = match map.get("scope_mode") {
        None => default_scope_mode(),
        Some(Value::String(mode)) => mode.clone(),
        Some(_) => return Err(validation_failed()),
    };
    if !matches!(
        scope_mode.as_str(),
        SCOPE_MODE_CONFIRMED_ORIGIN | "queue_thread_bootstrap"
    ) {
        return Err(validation_failed());
    }
    Ok(SeriesMappingPreviewRequest {
        origin_issue_id,
        provider,
        provider_series_external_id,
        scope_mode,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_scope_mode_matches_python_default() {
        let request = parse_request(
            br#"{"origin_issue_id": 42, "provider": "comicvine", "provider_series_external_id": "4050-1"}"#,
        )
        .expect("valid body");
        assert_eq!(request.scope_mode, SCOPE_MODE_CONFIRMED_ORIGIN);
    }

    #[test]
    fn every_invalid_body_is_the_production_validation_failed_422() {
        for body in [
            &br#"{"origin_issue_id": 0, "provider": "comicvine", "provider_series_external_id": "x"}"#[..],
            br#"{"origin_issue_id": 1, "provider": "other", "provider_series_external_id": "x"}"#,
            br#"{"origin_issue_id": 1, "provider": "", "provider_series_external_id": "x"}"#,
            br#"{"origin_issue_id": 1, "provider": "comicvine", "provider_series_external_id": ""}"#,
            br#"{"origin_issue_id": 1, "provider": "comicvine", "provider_series_external_id": "x", "scope_mode": "nonsense"}"#,
            br#"{"origin_issue_id": 1, "provider": "comicvine", "provider_series_external_id": "x", "scope_mode": 3}"#,
            br#"{"provider": "comicvine", "provider_series_external_id": "x"}"#,
            b"not json",
        ] {
            let error = parse_request(body).expect_err("invalid body must be rejected");
            assert_eq!(error.detail(), "Validation failed");
        }
    }
}
