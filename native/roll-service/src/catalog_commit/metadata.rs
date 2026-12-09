//! Provider-identity metadata merging for the series-mapping commit.
//!
//! `fill_missing_metadata` keeps already-populated fields and only fills gaps
//! from an incoming payload, so a later commit cannot erase metadata an
//! earlier commit already persisted (#5851-style concurrency safety).

use serde_json::Value;

/// Merge `incoming` over `existing`, preserving populated fields and nested
/// references (`volume`, `publisher`, `image`) unless both sides supply a new
/// identity for the same nested object.
pub(crate) fn fill_missing_metadata(existing: Option<&Value>, incoming: Option<&Value>) -> Value {
    let Some(incoming) = incoming.and_then(Value::as_object) else {
        return existing.cloned().unwrap_or_else(|| serde_json::json!({}));
    };
    let mut merged = incoming.clone();
    if let Some(previous) = existing.and_then(Value::as_object) {
        for (key, value) in previous {
            if !value.is_null() && value != "" {
                merged.insert(key.clone(), value.clone());
            }
        }
        for key in ["volume", "publisher", "image"] {
            if let (Some(Value::Object(old)), Some(Value::Object(new))) =
                (previous.get(key), incoming.get(key))
            {
                if old.get("id").is_some_and(|id| !id.is_null())
                    && new.get("id").is_some_and(|id| !id.is_null())
                    && old.get("id") != new.get("id")
                {
                    merged.insert(key.to_owned(), Value::Object(new.clone()));
                } else {
                    let mut reference = new.clone();
                    for (field, value) in old {
                        if !value.is_null() && value != "" {
                            reference.insert(field.clone(), value.clone());
                        }
                    }
                    merged.insert(key.to_owned(), Value::Object(reference));
                }
            }
        }
    }
    Value::Object(merged)
}
