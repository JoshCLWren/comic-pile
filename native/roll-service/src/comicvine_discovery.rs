//! Provider-to-matching conversions for explainable candidate discovery
//! (#6348).
//!
//! The matching module reasons over [`crate::comicvine_matching::ProviderIssue`]
//! rows. These helpers normalize raw ComicVine search and roster payloads into
//! that shape, keeping volume aliases, publisher, start year and issue labels so
//! every candidate can carry human-readable evidence. They live beside the
//! provider module rather than inside it to keep each file reviewable.

use serde_json::Value;

/// Normalize a provider volume into the internal series-info object shared by
/// the roster read and the discovery conversions.
pub(crate) fn series_info_from_volume(volume_info: &Value) -> Value {
    serde_json::json!({
        "id": volume_info.get("id").map(ToString::to_string).map(|v| v.trim_matches('"').to_string()),
        "name": volume_info.get("name"),
        "publisher": volume_info.get("publisher").and_then(|p| p.get("name")),
        "start_year": volume_info.get("start_year"),
        "count_of_issues": volume_info.get("count_of_issues"),
        "site_detail_url": volume_info.get("site_detail_url"),
        "image": volume_info.get("image"),
        // Discovery scores alternate names; the preview wire ignores this field.
        "aliases": volume_info.get("aliases"),
    })
}

/// Provider aliases are either a newline-separated string or an array of names.
pub(crate) fn provider_alias_list(value: Option<&Value>) -> Vec<String> {
    match value {
        Some(Value::String(text)) => text
            .lines()
            .map(str::trim)
            .filter(|alias| !alias.is_empty())
            .map(str::to_owned)
            .collect(),
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(Value::as_str)
            .map(str::trim)
            .filter(|alias| !alias.is_empty())
            .map(str::to_owned)
            .collect(),
        _ => Vec::new(),
    }
}

fn discovery_int(value: Option<&Value>) -> Option<i32> {
    match value? {
        Value::Number(number) => {
            number
                .as_i64()
                .and_then(|n| i32::try_from(n).ok())
                .or_else(|| {
                    number.as_f64().filter(|n| n.fract() == 0.0).and_then(|n| {
                        if n >= f64::from(i32::MIN) && n <= f64::from(i32::MAX) {
                            Some(n as i32)
                        } else {
                            None
                        }
                    })
                })
        }
        Value::String(text) => text.trim().parse::<i32>().ok(),
        _ => None,
    }
}

fn discovery_str(value: Option<&Value>) -> Option<String> {
    value
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
}

/// Convert one provider volume search row into the matching module's
/// volume-level evidence. No roster is available yet, so issue labels stay
/// unset and the row contributes title, alias, publisher and year evidence.
pub(crate) fn discovery_issues_from_search_row(
    row: &Value,
) -> Vec<crate::comicvine_matching::ProviderIssue> {
    let Some(object) = row.as_object() else {
        return Vec::new();
    };
    let Some(volume_id) = discovery_int(object.get("id")) else {
        return Vec::new();
    };
    let Some(name) = discovery_str(object.get("name")) else {
        return Vec::new();
    };
    vec![crate::comicvine_matching::ProviderIssue {
        comicvine_issue_id: 0,
        comicvine_volume_id: volume_id,
        volume_name: name,
        publisher: object
            .get("publisher")
            .and_then(|publisher| publisher.get("name"))
            .and_then(Value::as_str)
            .map(str::to_owned),
        start_year: discovery_int(object.get("start_year")),
        issue_number: None,
        issue_name: None,
        aliases: provider_alias_list(object.get("aliases")),
    }]
}

/// Convert a verified provider volume and roster into the matching module's
/// issue rows, so a confirmed sibling volume can contribute issue-presence
/// evidence even when its title does not resemble the local series name.
pub(crate) fn discovery_issues_from_roster(
    series_info: &Value,
    roster: &[Value],
    volume_id: i32,
) -> Vec<crate::comicvine_matching::ProviderIssue> {
    let volume_name = series_info
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let publisher = series_info
        .get("publisher")
        .and_then(Value::as_str)
        .map(str::to_owned);
    let start_year = discovery_int(series_info.get("start_year"));
    let aliases = provider_alias_list(series_info.get("aliases"));
    roster
        .iter()
        .filter_map(|row| {
            let number = row.get("issue_number").and_then(|value| match value {
                Value::String(text) if !text.trim().is_empty() => Some(text.clone()),
                Value::Number(number) => Some(number.to_string()),
                _ => None,
            })?;
            let issue_id = discovery_int(row.get("issue_id")).unwrap_or(0);
            Some(crate::comicvine_matching::ProviderIssue {
                comicvine_issue_id: issue_id,
                comicvine_volume_id: volume_id,
                volume_name: volume_name.clone(),
                publisher: publisher.clone(),
                start_year,
                issue_number: Some(number),
                issue_name: row
                    .get("title")
                    .and_then(Value::as_str)
                    .filter(|title| !title.is_empty())
                    .map(str::to_owned),
                aliases: aliases.clone(),
            })
        })
        .collect()
}
