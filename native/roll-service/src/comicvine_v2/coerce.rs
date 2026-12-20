//! Request validation helpers and provider payload mapping. Split from `comicvine_v2.rs` (#7428).

use super::*;

// ---------------------------------------------------------------------------
// Request validation helpers.
// ---------------------------------------------------------------------------

/// Production `RequestValidationError` body (`app/exception_handlers.py`):
/// every 422 is the generic `{"detail": "Validation failed"}`; the specific
/// reason is only logged.
pub(super) fn unprocessable(reason: &'static str) -> ApiError {
    tracing::debug!(reason, "comicvine request validation failed");
    ApiError::Unprocessable("Validation failed".to_owned())
}

pub(super) fn validation_failed() -> ApiError {
    unprocessable("extractor rejection")
}

pub(super) fn not_found(detail: impl Into<String>) -> ApiError {
    ApiError::NotFound(detail.into())
}

/// Python `ExternalIdentityMappingError` -> `400 {"detail": <message>}`.
pub(super) fn bad_request(detail: impl Into<String>) -> ApiError {
    ApiError::BadRequest(detail.into())
}

/// Python Pydantic `max_length=500` on the optional `reason` fields.
pub(super) fn reason_too_long(reason: Option<&str>) -> bool {
    reason.is_some_and(|reason| reason.chars().count() > 500)
}

/// Pydantic v2 lax `int` coercion for query and path values (integer strings
/// such as `"5"`/`"5.0"`). Values outside `i32` are rejected.
pub(super) fn lax_i32(value: &Value) -> Option<i32> {
    crate::bug_reports::pydantic_lax_int(value).and_then(|n| i32::try_from(n).ok())
}

pub(super) fn de_lax_i32<'de, D>(deserializer: D) -> Result<i32, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = Value::deserialize(deserializer)?;
    lax_i32(&value).ok_or_else(|| serde::de::Error::custom("invalid integer"))
}

pub(super) fn de_lax_opt_i32<'de, D>(deserializer: D) -> Result<Option<i32>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    match Value::deserialize(deserializer)? {
        Value::Null => Ok(None),
        value => lax_i32(&value)
            .map(Some)
            .ok_or_else(|| serde::de::Error::custom("invalid integer")),
    }
}

/// FastAPI `int` path parameter: lax string coercion, otherwise 422.
pub(super) fn path_int(raw: Result<Path<String>, PathRejection>) -> Result<i32, ApiError> {
    let Path(raw) = raw.map_err(|_| validation_failed())?;
    lax_i32(&Value::String(raw)).ok_or_else(validation_failed)
}

// ---------------------------------------------------------------------------
// Provider payload mapping (Python `isinstance` checks, value for value).
// ---------------------------------------------------------------------------

/// Python `isinstance(value, int)`: JSON integers and booleans (a Python
/// `bool` is an `int`); never floats or numeric strings.
pub(super) fn python_int(value: Option<&Value>) -> Option<i32> {
    match value? {
        Value::Number(n) => n.as_i64().and_then(|n| i32::try_from(n).ok()),
        Value::Bool(flag) => Some(i32::from(*flag)),
        _ => None,
    }
}

/// Python `_coerce_provider_int`: integers and integral floats, or strings
/// whose stripped text is all digits; never booleans. Wide (`i64`) so a
/// provider total past `i32` still pages correctly (#4636390843).
pub(super) fn coerce_provider_i64(value: Option<&Value>) -> Option<i64> {
    match value? {
        Value::Number(n) => match n.as_i64() {
            Some(n) => Some(n),
            None => n
                .as_f64()
                .filter(|f| f.fract() == 0.0 && f.abs() < 9.0e15)
                .map(|f| f as i64),
        },
        Value::String(s) => {
            let digits = s.trim();
            if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) {
                digits.parse::<i64>().ok()
            } else {
                None
            }
        }
        _ => None,
    }
}

/// [`coerce_provider_i64`] for the `i32` wire fields (`start_year`,
/// `issue_count`); values outside `i32` are dropped.
pub(super) fn coerce_provider_int(value: Option<&Value>) -> Option<i32> {
    coerce_provider_i64(value).and_then(|n| i32::try_from(n).ok())
}

/// Python `value if isinstance(value, str) else None` (empty strings kept).
pub(super) fn python_str(value: Option<&Value>) -> Option<String> {
    value.and_then(Value::as_str).map(str::to_owned)
}

/// Python `_provider_string`: a non-empty string, otherwise `None`.
pub(super) fn provider_string(value: Option<&Value>) -> Option<String> {
    value
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

/// Python `str(value) if value is not None else None` for a provider
/// `issue_number`: JSON `null` (or a missing key) is `None`, never the text
/// `"null"`, and an empty string stays `""` (#4635845117).
pub(super) fn python_str_or_none(value: Option<&Value>) -> Option<String> {
    match value? {
        Value::Null => None,
        Value::String(text) => Some(text.clone()),
        Value::Bool(true) => Some("True".to_owned()),
        Value::Bool(false) => Some("False".to_owned()),
        other => Some(other.to_string()),
    }
}

/// Python `a or b` over two string fields of a provider object.
pub(super) fn first_truthy(
    object: &serde_json::Map<String, Value>,
    first: &str,
    second: &str,
) -> Option<String> {
    match object.get(first).and_then(Value::as_str) {
        Some(text) if !text.is_empty() => Some(text.to_owned()),
        _ => python_str(object.get(second)),
    }
}

/// Python `_provider_image_url`: best non-empty image URL in priority order.
pub(super) fn provider_image_url(value: Option<&Value>) -> Option<String> {
    let object = value?.as_object()?;
    ["medium_url", "small_url", "super_url", "thumb_url"]
        .into_iter()
        .find_map(|key| provider_string(object.get(key)))
}

pub(super) fn publisher_name(value: Option<&Value>) -> Option<String> {
    match value? {
        Value::Object(map) => python_str(map.get("name")),
        Value::String(text) => Some(text.clone()),
        _ => None,
    }
}

/// One search row (Python `search_comicvine_series` loop body).
pub(super) fn search_result(value: &Value) -> Option<ComicVineSeriesResult> {
    let object = value.as_object()?;
    let id = python_int(object.get("id"))?;
    let name = python_str(object.get("name"))?;
    Some(ComicVineSeriesResult {
        comicvine_volume_id: id,
        name,
        publisher: publisher_name(object.get("publisher")),
        start_year: coerce_provider_int(object.get("start_year")),
        issue_count: coerce_provider_int(object.get("count_of_issues")),
        site_detail_url: python_str(object.get("site_detail_url")),
        image_url: object
            .get("image")
            .and_then(Value::as_object)
            .and_then(|image| first_truthy(image, "medium_url", "small_url")),
        match_score: None,
        evidence: Vec::new(),
        rank: None,
    })
}

/// A volume resolved from a pasted URL (Python `_resolve_comicvine_volume`):
/// the result must be an object with a non-blank name.
pub(super) fn resolved_volume(result: &Value, volume_id: i32) -> Option<ComicVineSeriesResult> {
    let object = result.as_object()?;
    let name = python_str(object.get("name")).filter(|name| !name.trim().is_empty())?;
    Some(ComicVineSeriesResult {
        comicvine_volume_id: volume_id,
        name,
        publisher: publisher_name(object.get("publisher")),
        start_year: coerce_provider_int(object.get("start_year")),
        issue_count: coerce_provider_int(object.get("count_of_issues")),
        site_detail_url: provider_string(object.get("site_detail_url")),
        image_url: provider_image_url(object.get("image")),
        match_score: None,
        evidence: Vec::new(),
        rank: None,
    })
}

/// An issue resolved from a pasted URL (Python `_resolve_comicvine_issue`):
/// the result must be an object.
pub(super) fn resolved_issue(result: &Value, issue_id: i32) -> Option<ComicVineResolvedIssue> {
    let object = result.as_object()?;
    let volume = object.get("volume").and_then(Value::as_object);
    Some(ComicVineResolvedIssue {
        comicvine_issue_id: issue_id,
        series_name: volume.and_then(|v| python_str(v.get("name"))),
        volume_id: volume.and_then(|v| python_int(v.get("id"))),
        issue_number: python_str_or_none(object.get("issue_number")),
        name: provider_string(object.get("name")),
        cover_date: provider_string(object.get("cover_date")),
        store_date: provider_string(object.get("store_date")),
        image_url: provider_image_url(object.get("image")),
        site_detail_url: provider_string(object.get("site_detail_url")),
    })
}

/// One roster row (Python `get_comicvine_series_issues` loop body).
pub(super) fn issue_candidate(value: &Value) -> Option<ComicVineIssueCandidate> {
    let object = value.as_object()?;
    Some(ComicVineIssueCandidate {
        comicvine_issue_id: python_int(object.get("id"))?,
        issue_number: python_str_or_none(object.get("issue_number")),
        name: python_str(object.get("name")),
        cover_date: python_str(object.get("cover_date")),
        store_date: python_str(object.get("store_date")),
        image_url: object
            .get("image")
            .and_then(Value::as_object)
            .and_then(|image| first_truthy(image, "small_url", "thumb_url")),
        site_detail_url: python_str(object.get("site_detail_url")),
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ParsedResource {
    Issue(i32),
    Volume(i32),
}

impl ParsedResource {
    pub(super) fn kind(self) -> &'static str {
        match self {
            ParsedResource::Issue(_) => "issue",
            ParsedResource::Volume(_) => "volume",
        }
    }
}

/// Python `parse_comicvine_url`: only `http`/`https`, the canonical host and a
/// final `4000-<id>` (issue) / `4050-<id>` (volume) path segment are accepted.
/// Query strings, fragments, ports, user info and trailing slashes are
/// tolerated.
pub(crate) fn parse_comicvine_url(raw: &str) -> Option<ParsedResource> {
    let value = raw.trim();
    if value.is_empty() {
        return None;
    }
    let with_scheme = if value.contains("://") {
        value.to_owned()
    } else {
        format!("https://{value}")
    };
    let (scheme, after_scheme) = with_scheme.split_once("://")?;
    if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
        return None;
    }
    let authority_end = after_scheme
        .find(['/', '?', '#'])
        .unwrap_or(after_scheme.len());
    let (authority, rest) = after_scheme.split_at(authority_end);
    let host = authority
        .rsplit('@')
        .next()?
        .split(':')
        .next()?
        .to_ascii_lowercase();
    if host != "comicvine.gamespot.com" && host != "www.comicvine.gamespot.com" {
        return None;
    }
    let path = rest.split(['?', '#']).next()?;
    let segment = path.split('/').rfind(|part| !part.is_empty())?;
    let (prefix, digits) = segment.split_once('-')?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let id = digits.parse::<i32>().ok()?;
    match prefix {
        "4000" => Some(ParsedResource::Issue(id)),
        "4050" => Some(ParsedResource::Volume(id)),
        _ => None,
    }
}

/// Python `looks_like_url`.
pub(super) fn looks_like_url(raw: &str) -> bool {
    let value = raw.trim();
    !value.is_empty() && (value.contains("://") || value.to_ascii_lowercase().starts_with("http"))
}

/// Percent-encode a provider search query (form encoding: space is `+`).
pub(super) fn encode_query(value: &str) -> String {
    let mut encoded = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                encoded.push(byte as char)
            }
            b' ' => encoded.push('+'),
            _ => encoded.push_str(&format!("%{byte:02X}")),
        }
    }
    encoded
}

/// Delegates to the one credential boundary in [`crate::comicvine_provider`].
pub(super) fn provider_key() -> Option<String> {
    crate::comicvine_provider::provider_api_key()
}
