use super::*;

#[derive(Debug, Serialize)]
pub struct ValidationErrorItem {
    #[serde(rename = "type")]
    pub(super) error_type: String,
    pub(super) loc: Vec<String>,
    pub(super) msg: String,
    pub(super) input: serde_json::Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) ctx: Option<serde_json::Value>,
}

#[derive(Debug, Serialize)]
pub(super) struct ValidationErrorResponse {
    pub(super) detail: Vec<ValidationErrorItem>,
}

#[derive(Debug)]
pub enum IdentityError {
    Api(ApiError),
    Validation(Vec<ValidationErrorItem>),
}

impl From<ApiError> for IdentityError {
    fn from(error: ApiError) -> Self {
        IdentityError::Api(error)
    }
}

impl IntoResponse for IdentityError {
    fn into_response(self) -> Response {
        match self {
            IdentityError::Api(error) => error.into_response(),
            IdentityError::Validation(items) => (
                StatusCode::UNPROCESSABLE_ENTITY,
                Json(ValidationErrorResponse { detail: items }),
            )
                .into_response(),
        }
    }
}

pub(super) fn int_parsing(field: &str, input: &str) -> ValidationErrorItem {
    ValidationErrorItem {
        error_type: "int_parsing".to_string(),
        loc: vec!["query".to_string(), field.to_string()],
        msg: "Input should be a valid integer, unable to parse string as an integer".to_string(),
        input: serde_json::Value::String(input.to_string()),
        ctx: None,
    }
}

pub(super) fn int_bound(field: &str, input: &str, kind: &str, bound: i64) -> ValidationErrorItem {
    let (error_type, msg, ctx) = if kind == "ge" {
        (
            "greater_than_equal",
            format!("Input should be greater than or equal to {bound}"),
            serde_json::json!({"ge": bound}),
        )
    } else {
        (
            "less_than_equal",
            format!("Input should be less than or equal to {bound}"),
            serde_json::json!({"le": bound}),
        )
    };
    ValidationErrorItem {
        error_type: error_type.to_string(),
        loc: vec!["query".to_string(), field.to_string()],
        msg,
        input: serde_json::Value::String(input.to_string()),
        ctx: Some(ctx),
    }
}

pub(super) fn too_long(field: &str, input: &str, max: usize, loc_kind: &str) -> ValidationErrorItem {
    ValidationErrorItem {
        error_type: "string_too_long".to_string(),
        loc: vec![loc_kind.to_string(), field.to_string()],
        msg: format!("String should have at most {max} characters"),
        input: serde_json::Value::String(input.to_string()),
        ctx: Some(serde_json::json!({"max_length": max})),
    }
}

/// Parse an optional integer query parameter with Python `Query(ge=…, le=…)`
/// semantics, returning a FastAPI-style validation item on any failure.
pub(super) fn parse_int(
    field: &str,
    raw: Option<&str>,
    default: i64,
    ge: i64,
    le: i64,
) -> Result<i64, Vec<ValidationErrorItem>> {
    let Some(raw) = raw else {
        return Ok(default);
    };
    let parsed = match raw.parse::<i64>() {
        Ok(parsed) => parsed,
        Err(_) => {
            if !raw.is_empty() && raw.chars().all(|c| c.is_ascii_digit() || c == '-') {
                // An all-numeric value above i64 is a Python `le` failure.
                return Err(vec![int_bound(field, raw, "le", le)]);
            }
            return Err(vec![int_parsing(field, raw)]);
        }
    };
    if parsed < ge {
        return Err(vec![int_bound(field, raw, "ge", ge)]);
    }
    if parsed > le {
        return Err(vec![int_bound(field, raw, "le", le)]);
    }
    Ok(parsed)
}
