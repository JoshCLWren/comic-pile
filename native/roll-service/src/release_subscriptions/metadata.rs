//! Compact display projection of ComicVine series metadata for release
//! subscriptions.
//!
//! The stored provider metadata is a free-form JSON blob. These helpers pick
//! the fields the Reading List release-subscription responses expose and keep
//! the parsing rules in one place.

fn display_value(metadata: Option<&serde_json::Value>) -> serde_json::Value {
    let mut display = serde_json::Map::new();
    let Some(metadata) = metadata else {
        return serde_json::Value::Object(display);
    };
    for (target, keys) in [
        ("title", &["name", "title"][..]),
        ("publisher", &["publisher"][..]),
    ] {
        for key in keys {
            match metadata.get(*key) {
                Some(serde_json::Value::String(value)) if !value.trim().is_empty() => {
                    display.insert(
                        target.to_string(),
                        serde_json::Value::String(value.trim().to_string()),
                    );
                    break;
                }
                Some(serde_json::Value::Object(object)) if *key == "publisher" => {
                    if let Some(name) = object
                        .get("name")
                        .and_then(serde_json::Value::as_str)
                        .filter(|name| !name.trim().is_empty())
                    {
                        display.insert(
                            target.to_string(),
                            serde_json::Value::String(name.trim().to_string()),
                        );
                        break;
                    }
                }
                _ => {}
            }
        }
    }
    let start_year = metadata.get("start_year").and_then(|value| {
        value
            .as_i64()
            .or_else(|| value.as_str().and_then(|text| text.trim().parse().ok()))
    });
    if let Some(year) = start_year.and_then(|year| i32::try_from(year).ok()) {
        display.insert("start_year".to_string(), serde_json::json!(year));
    }
    let issue_count = ["count_of_issues", "issue_count"]
        .iter()
        .find_map(|key| metadata.get(*key))
        .and_then(|value| {
            value
                .as_i64()
                .or_else(|| value.as_str().and_then(|text| text.trim().parse().ok()))
        })
        .and_then(|count| i32::try_from(count).ok());
    if let Some(count) = issue_count {
        display.insert("issue_count".to_string(), serde_json::json!(count));
    }
    serde_json::Value::Object(display)
}

pub(super) fn provider_fields(
    metadata: Option<&serde_json::Value>,
) -> (Option<String>, Option<String>, Option<i32>, Option<i32>) {
    let display = display_value(metadata);
    (
        display
            .get("title")
            .and_then(serde_json::Value::as_str)
            .map(str::to_string),
        display
            .get("publisher")
            .and_then(serde_json::Value::as_str)
            .map(str::to_string),
        display
            .get("start_year")
            .and_then(serde_json::Value::as_i64)
            .and_then(|year| i32::try_from(year).ok()),
        display
            .get("issue_count")
            .and_then(serde_json::Value::as_i64)
            .and_then(|count| i32::try_from(count).ok()),
    )
}

#[cfg(test)]
mod tests {
    use super::provider_fields;

    #[test]
    fn provider_fields_reads_known_metadata_shapes() {
        let metadata = serde_json::json!({
            "name": "Saga",
            "publisher": { "name": "Image" },
            "start_year": "2012",
            "count_of_issues": 54
        });
        let (title, publisher, year, count) = provider_fields(Some(&metadata));
        assert_eq!(title.as_deref(), Some("Saga"));
        assert_eq!(publisher.as_deref(), Some("Image"));
        assert_eq!(year, Some(2012));
        assert_eq!(count, Some(54));
    }
}
