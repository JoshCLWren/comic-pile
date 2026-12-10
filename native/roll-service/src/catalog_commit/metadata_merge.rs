//! Merge provider metadata without erasing already-populated fields.
//!
//! Split out of the commit handler so the commit module stays within its
//! file-size ratchet while the merge contract keeps its focused test.

use serde_json::Value;

/// Keep existing non-empty values, fill absent ones from the incoming roster
/// metadata, and reconcile nested provider references by id.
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metadata_merge_preserves_populated_and_fills_nested_references() {
        let old = serde_json::json!({"name":"Trusted","volume":{"id":10,"name":""},
            "credits":["deep"]});
        let new = serde_json::json!({"name":"New","issue_number":"1",
            "volume":{"id":10,"name":"Volume"}, "credits":["shallow"]});
        let merged = fill_missing_metadata(Some(&old), Some(&new));
        assert_eq!(merged["name"], "Trusted");
        assert_eq!(merged["issue_number"], "1");
        assert_eq!(merged["volume"]["name"], "Volume");
        assert_eq!(merged["credits"], serde_json::json!(["deep"]));
    }
}
