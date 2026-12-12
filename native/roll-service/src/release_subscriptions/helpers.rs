use serde_json::Value;

pub(super) fn display_value(metadata: Option<&Value>) -> Value {
    let Some(metadata) = metadata else {
        return serde_json::json!({});
    };
    let mut out = serde_json::Map::new();
    let name = metadata
        .get("name")
        .and_then(Value::as_str)
        .or_else(|| metadata.get("title").and_then(Value::as_str));
    if let Some(name) = name {
        out.insert("name".to_string(), Value::String(name.to_string()));
    }
    let publisher = metadata
        .get("publisher")
        .and_then(|v| v.get("name").and_then(Value::as_str).or_else(|| v.as_str()));
    if let Some(publisher) = publisher {
        out.insert(
            "publisher".to_string(),
            serde_json::json!({ "name": publisher }),
        );
    }
    let start_year = metadata
        .get("start_year")
        .and_then(Value::as_i64)
        .or_else(|| {
            metadata
                .get("start_year")
                .and_then(Value::as_str)
                .and_then(|s| s.parse::<i64>().ok())
        });
    if let Some(start_year) = start_year {
        out.insert("start_year".to_string(), serde_json::json!(start_year));
    }
    let issue_count = metadata
        .get("count_of_issues")
        .and_then(Value::as_i64)
        .or_else(|| metadata.get("issue_count").and_then(Value::as_i64))
        .or_else(|| {
            metadata
                .get("count_of_issues")
                .and_then(Value::as_str)
                .and_then(|s| s.parse::<i64>().ok())
        });
    if let Some(issue_count) = issue_count {
        out.insert(
            "count_of_issues".to_string(),
            serde_json::json!(issue_count),
        );
    }
    Value::Object(out)
}

pub(super) fn provider_fields(
    metadata: Option<&Value>,
) -> (Option<String>, Option<String>, Option<i32>, Option<i32>) {
    let display = display_value(metadata);
    let title = display
        .get("name")
        .and_then(Value::as_str)
        .map(str::to_owned);
    let publisher = display
        .get("publisher")
        .and_then(|v| v.get("name"))
        .and_then(Value::as_str)
        .map(str::to_owned);
    let start_year = display
        .get("start_year")
        .and_then(Value::as_i64)
        .and_then(|v| i32::try_from(v).ok());
    let issue_count = display
        .get("count_of_issues")
        .and_then(Value::as_i64)
        .and_then(|v| i32::try_from(v).ok());
    (title, publisher, start_year, issue_count)
}
