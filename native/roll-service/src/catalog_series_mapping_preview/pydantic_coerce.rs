//! Pydantic-coercion helpers for the preview response models.
//!
//! Reproduce the Python preview implementation's lax scalar coercions so the
//! Rust preview stays wire-compatible with the Python response models.

use serde_json::Value;

/// Reproduce Pydantic's `str | None = None` coercion: null/missing stays null,
/// strings pass through, and scalars are stringified.
pub(crate) fn pydantic_str(value: Option<&Value>) -> Option<String> {
    match value {
        None | Some(Value::Null) => None,
        Some(Value::String(text)) => Some(text.clone()),
        Some(Value::Bool(flag)) => Some(flag.to_string()),
        Some(Value::Number(number)) => Some(number.to_string()),
        Some(_) => None,
    }
}

/// Reproduce Pydantic's `int | None = None` coercion, notably accepting numeric
/// strings such as ComicVine's `"1980"` and `"700"`.
pub(crate) fn pydantic_int(value: Option<&Value>) -> Option<i32> {
    let raw = match value {
        None | Some(Value::Null) => return None,
        Some(Value::String(text)) => text.trim().parse::<i64>().ok()?,
        Some(Value::Number(number)) => number.as_i64().or_else(|| {
            number.as_f64().and_then(|value| {
                if value.is_finite() && value >= f64::from(i32::MIN) && value <= f64::from(i32::MAX)
                {
                    Some(value as i64)
                } else {
                    None
                }
            })
        })?,
        Some(Value::Bool(flag)) => i64::from(*flag),
        Some(_) => return None,
    };
    i32::try_from(raw).ok()
}

/// Reproduce Pydantic's `bool` coercion with a falsy default.
pub(crate) fn pydantic_bool(value: Option<&Value>) -> bool {
    value.and_then(Value::as_bool).unwrap_or(false)
}
